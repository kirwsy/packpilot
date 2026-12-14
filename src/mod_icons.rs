//! Extracts display names, versions, and icons for installed mods (and resource packs),
//! reading embedded metadata/icons from each `.jar` / `.zip`, CurseForge instance metadata,
//! and falling back to Modrinth bulk hash lookups with local disk caching.

use crate::http::{self, url_encode};
use crate::minecraft::FileEntry;
use crate::storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1_smol::Sha1;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

const ICON_MAX_PX: u32 = 64;
const MAX_ICON_FILE_BYTES: u64 = 2 * 1024 * 1024;
const BATCH_SIZE: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct ModVisualMeta {
    pub file: String,
    pub display_name: Option<String>,
    pub version: Option<String>,
    pub icon_rgba: Option<(usize, usize, Vec<u8>)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct CachedMeta {
    display_name: Option<String>,
    version: Option<String>,
    checked_remote: bool,
}

#[derive(Clone, Debug)]
struct RemoteTodo {
    file: String,
    base_name: String,
    size: u64,
    cache_key: String,
    display_name: Option<String>,
    version: Option<String>,
    cf_thumbnail: Option<String>,
}

fn cache_dir() -> PathBuf {
    storage::data_dir().join("mod_icons_cache")
}

/// Strip `.disabled` so toggling a mod preserves its cached icon and metadata.
pub fn canonical_filename(name: &str) -> &str {
    if name.len() > ".disabled".len() && name[name.len() - ".disabled".len()..].eq_ignore_ascii_case(".disabled") {
        &name[..name.len() - ".disabled".len()]
    } else {
        name
    }
}

fn cache_key_for(base_name: &str, size: u64) -> String {
    let mut hasher = Sha1::new();
    hasher.update(base_name.as_bytes());
    let h = hasher.digest().to_string();
    format!("{}_{}", &h[..16], size)
}

fn load_cached(cache_root: &Path, key: &str) -> Option<(CachedMeta, Option<(usize, usize, Vec<u8>)>)> {
    let meta_path = cache_root.join(format!("{key}.json"));
    let meta_str = std::fs::read_to_string(&meta_path).ok()?;
    let meta: CachedMeta = serde_json::from_str(&meta_str).ok()?;
    let png_path = cache_root.join(format!("{key}.png"));
    let icon = if png_path.is_file() {
        std::fs::read(&png_path).ok().and_then(|b| decode_icon_bytes(&b))
    } else {
        None
    };
    Some((meta, icon))
}

fn save_cached(cache_root: &Path, key: &str, meta: &CachedMeta, rgba: Option<&(usize, usize, Vec<u8>)>) {
    if std::fs::create_dir_all(cache_root).is_err() {
        return;
    }
    if let Ok(json_str) = serde_json::to_string(meta) {
        let _ = std::fs::write(cache_root.join(format!("{key}.json")), json_str);
    }
    if let Some((w, h, px)) = rgba {
        let _ = image::save_buffer(
            cache_root.join(format!("{key}.png")),
            px,
            *w as u32,
            *h as u32,
            image::ColorType::Rgba8,
        );
    }
}

fn decode_icon_bytes(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.thumbnail(ICON_MAX_PX, ICON_MAX_PX).to_rgba8();
    Some((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()))
}

/// Mask a rectangular RGBA buffer into a smooth anti-aliased circle for graph nodes.
pub fn circle_masked_rgba(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    if w == 0 || h == 0 || out.len() < w * h * 4 {
        return out;
    }
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let r = (w.min(h) as f32) * 0.5 - 0.5;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            let idx = (y * w + x) * 4 + 3;
            if d >= r + 0.75 {
                out[idx] = 0;
            } else if d > r - 0.75 {
                let cov = ((r + 0.75 - d) / 1.5).clamp(0.0, 1.0);
                out[idx] = (out[idx] as f32 * cov).round() as u8;
            }
        }
    }
    out
}

fn clean_meta_str(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() || s.contains("${") {
        None
    } else {
        Some(s.to_string())
    }
}

/// Read CurseForge `minecraftinstance.json` (if present in the profile folder) for mod names and thumbnails.
fn read_curseforge_addons(dir: &Path) -> HashMap<String, (Option<String>, Option<String>)> {
    let mut map = HashMap::new();
    let Some(parent) = dir.parent() else { return map };
    let inst_path = parent.join("minecraftinstance.json");
    let Ok(text) = std::fs::read_to_string(&inst_path) else { return map };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return map };
    let Some(addons) = v["installedAddons"].as_array() else { return map };
    for a in addons {
        let name = clean_meta_str(a["name"].as_str());
        let thumb = clean_meta_str(a["thumbnailUrl"].as_str())
            .or_else(|| clean_meta_str(a["cachedImage"].as_str()));
        for key_field in ["fileNameOnDisk", "fileName"] {
            if let Some(fname) = a["installedFile"][key_field].as_str().filter(|s| !s.trim().is_empty()) {
                map.insert(fname.trim().to_ascii_lowercase(), (name.clone(), thumb.clone()));
            }
        }
    }
    map
}

fn read_zip_entry_bytes(archive: &mut zip::ZipArchive<File>, target: &str, max_bytes: u64) -> Option<Vec<u8>> {
    let norm = target.trim().trim_start_matches("./").trim_start_matches('/').replace('\\', "/");
    if norm.is_empty() {
        return None;
    }
    if let Ok(entry) = archive.by_name(&norm) {
        if entry.size() <= max_bytes {
            let mut buf = Vec::new();
            if entry.take(max_bytes).read_to_end(&mut buf).is_ok() {
                return Some(buf);
            }
        }
    }
    // Case-insensitive fallback if exact path casing differs.
    let mut found_name: Option<String> = None;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if entry.name().eq_ignore_ascii_case(&norm) && entry.size() <= max_bytes {
                found_name = Some(entry.name().to_string());
                break;
            }
        }
    }
    if let Some(actual) = found_name {
        if let Ok(entry) = archive.by_name(&actual) {
            let mut buf = Vec::new();
            if entry.take(max_bytes).read_to_end(&mut buf).is_ok() {
                return Some(buf);
            }
        }
    }
    None
}

fn read_zip_text(archive: &mut zip::ZipArchive<File>, path: &str) -> Option<String> {
    let bytes = read_zip_entry_bytes(archive, path, 512 * 1024)?;
    String::from_utf8(bytes).ok()
}

fn push_icon_field(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::String(s) if !s.trim().is_empty() => out.push(s.trim().to_string()),
        Value::Object(map) => {
            let mut entries: Vec<(u32, String)> = map
                .iter()
                .filter_map(|(k, v)| {
                    let s = v.as_str()?.trim().to_string();
                    if s.is_empty() {
                        return None;
                    }
                    Some((k.parse::<u32>().unwrap_or(0), s))
                })
                .collect();
            entries.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, s) in entries {
                out.push(s);
            }
        }
        _ => {}
    }
}

fn parse_toml_mods_section(text: &str) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let mut in_mods = false;
    let mut mod_id = None;
    let mut display_name = None;
    let mut version = None;
    let mut logo_file = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") || line.starts_with('[') {
            if in_mods {
                break;
            }
            if line.starts_with("[[mods]]") {
                in_mods = true;
            }
            continue;
        }
        if !in_mods {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            match key {
                "modId" if mod_id.is_none() => mod_id = clean_meta_str(Some(val)),
                "displayName" if display_name.is_none() => display_name = clean_meta_str(Some(val)),
                "version" if version.is_none() => version = clean_meta_str(Some(val)),
                "logoFile" if logo_file.is_none() => logo_file = clean_meta_str(Some(val)),
                _ => {}
            }
        }
    }
    (mod_id, display_name, version, logo_file)
}

fn is_image_ext(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".webp")
}

fn extract_jar_local(
    path: &Path,
    cf_name: Option<&str>,
) -> (Option<String>, Option<String>, Option<(usize, usize, Vec<u8>)>) {
    let Ok(file) = File::open(path) else {
        return (cf_name.map(|s| s.to_string()), None, None);
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return (cf_name.map(|s| s.to_string()), None, None);
    };

    let mut display_name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut mod_id: Option<String> = None;
    let mut icon_candidates: Vec<String> = Vec::new();

    if let Some(text) = read_zip_text(&mut archive, "fabric.mod.json") {
        if let Some(v) = crate::health::lenient_json(&text) {
            mod_id = clean_meta_str(v["id"].as_str());
            display_name = clean_meta_str(v["name"].as_str());
            version = clean_meta_str(v["version"].as_str());
            push_icon_field(&v["icon"], &mut icon_candidates);
        }
    } else if let Some(text) = read_zip_text(&mut archive, "quilt.mod.json") {
        if let Some(v) = crate::health::lenient_json(&text) {
            let ql = &v["quilt_loader"];
            mod_id = clean_meta_str(ql["id"].as_str());
            version = clean_meta_str(ql["version"].as_str());
            display_name = clean_meta_str(ql["metadata"]["name"].as_str());
            push_icon_field(&ql["metadata"]["icon"], &mut icon_candidates);
        }
    } else if let Some(text) = read_zip_text(&mut archive, "META-INF/neoforge.mods.toml")
        .or_else(|| read_zip_text(&mut archive, "META-INF/mods.toml"))
    {
        let (id, name, ver, logo) = parse_toml_mods_section(&text);
        mod_id = id;
        display_name = name;
        version = ver;
        if let Some(l) = logo {
            icon_candidates.push(l);
        }
    }

    if display_name.is_none() {
        display_name = cf_name.map(|s| s.to_string());
    }

    if let Some(id) = &mod_id {
        let lower_id = id.to_ascii_lowercase();
        let underscored = lower_id.replace('-', "_");
        for p in [
            format!("assets/{lower_id}/icon.png"),
            format!("assets/{lower_id}/logo.png"),
            format!("assets/{underscored}/icon.png"),
            format!("assets/{underscored}/logo.png"),
        ] {
            if !icon_candidates.contains(&p) {
                icon_candidates.push(p);
            }
        }
    }
    for fallback in ["icon.png", "logo.png", "pack.png"] {
        if !icon_candidates.iter().any(|c| c.eq_ignore_ascii_case(fallback)) {
            icon_candidates.push(fallback.into());
        }
    }

    let mut icon_rgba = None;
    for cand in &icon_candidates {
        if let Some(bytes) = read_zip_entry_bytes(&mut archive, cand, MAX_ICON_FILE_BYTES) {
            if let Some(decoded) = decode_icon_bytes(&bytes) {
                icon_rgba = Some(decoded);
                break;
            }
        }
    }

    // Last-resort local scan for top-level `assets/<mod>/icon.png` or `logo.png` inside the jar.
    if icon_rgba.is_none() {
        let mut discovered: Option<String> = None;
        let scan_limit = archive.len().min(3000);
        for i in 0..scan_limit {
            if let Ok(entry) = archive.by_index(i) {
                let name = entry.name();
                if entry.size() <= MAX_ICON_FILE_BYTES && is_image_ext(name) {
                    let parts: Vec<&str> = name.split('/').collect();
                    if parts.len() == 3 && parts[0] == "assets" && (parts[2].eq_ignore_ascii_case("icon.png") || parts[2].eq_ignore_ascii_case("logo.png")) {
                        discovered = Some(name.to_string());
                        break;
                    }
                }
            }
        }
        if let Some(found) = discovered {
            if let Some(bytes) = read_zip_entry_bytes(&mut archive, &found, MAX_ICON_FILE_BYTES) {
                icon_rgba = decode_icon_bytes(&bytes);
            }
        }
    }

    (display_name, version, icon_rgba)
}

fn extract_zip_pack_icon(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for cand in ["pack.png", "icon.png", "logo.png"] {
        if let Some(bytes) = read_zip_entry_bytes(&mut archive, cand, MAX_ICON_FILE_BYTES) {
            if let Some(decoded) = decode_icon_bytes(&bytes) {
                return Some(decoded);
            }
        }
    }
    None
}

fn fetch_remote_icon(url: &str) -> Option<(usize, usize, Vec<u8>)> {
    let u = url.trim();
    if u.is_empty() {
        return None;
    }
    let resp = http::agent(15).get(u).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(MAX_ICON_FILE_BYTES).read_to_end(&mut buf).ok()?;
    decode_icon_bytes(&buf)
}

fn sha1_file_hex(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.digest().to_string())
}

fn flush_batch(batch: &mut Vec<ModVisualMeta>, tx: &Sender<Vec<ModVisualMeta>>, ctx: &egui::Context) {
    if !batch.is_empty() {
        let _ = tx.send(std::mem::take(batch));
        ctx.request_repaint();
    }
}

/// Spawn a background worker that resolves mod/pack icons and display names in batches.
pub fn spawn_loader(
    dir: PathBuf,
    files: Vec<FileEntry>,
    is_mods: bool,
    allow_remote: bool,
    ctx: egui::Context,
) -> Receiver<Vec<ModVisualMeta>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let cache_root = cache_dir();
        let cf_addons = if is_mods { read_curseforge_addons(&dir) } else { HashMap::new() };
        let mut batch: Vec<ModVisualMeta> = Vec::with_capacity(BATCH_SIZE);
        let mut remote_todos: Vec<RemoteTodo> = Vec::new();

        for f in &files {
            let base = canonical_filename(&f.name).to_string();
            let key = cache_key_for(&base, f.size);
            let cf_entry = cf_addons.get(&base.to_ascii_lowercase());
            let cf_name = cf_entry.and_then(|(n, _)| n.as_deref());
            let cf_thumb = cf_entry.and_then(|(_, t)| t.clone());

            if let Some((cmeta, icon)) = load_cached(&cache_root, &key) {
                let dname = cmeta.display_name.clone().or_else(|| cf_name.map(|s| s.to_string()));
                batch.push(ModVisualMeta {
                    file: f.name.clone(),
                    display_name: dname.clone(),
                    version: cmeta.version.clone(),
                    icon_rgba: icon.clone(),
                });
                if batch.len() >= BATCH_SIZE {
                    flush_batch(&mut batch, &tx, &ctx);
                }
                if icon.is_none() && allow_remote && !cmeta.checked_remote {
                    remote_todos.push(RemoteTodo {
                        file: f.name.clone(),
                        base_name: base,
                        size: f.size,
                        cache_key: key,
                        display_name: dname,
                        version: cmeta.version,
                        cf_thumbnail: cf_thumb,
                    });
                }
                continue;
            }

            let full_path = dir.join(&f.name);
            let (display_name, version, icon) = if is_mods {
                extract_jar_local(&full_path, cf_name)
            } else {
                (None, None, extract_zip_pack_icon(&full_path))
            };

            let has_icon = icon.is_some();
            save_cached(
                &cache_root,
                &key,
                &CachedMeta {
                    display_name: display_name.clone(),
                    version: version.clone(),
                    checked_remote: has_icon || !is_mods,
                },
                icon.as_ref(),
            );

            batch.push(ModVisualMeta {
                file: f.name.clone(),
                display_name: display_name.clone(),
                version: version.clone(),
                icon_rgba: icon,
            });
            if batch.len() >= BATCH_SIZE {
                flush_batch(&mut batch, &tx, &ctx);
            }

            if !has_icon && is_mods && allow_remote {
                remote_todos.push(RemoteTodo {
                    file: f.name.clone(),
                    base_name: base,
                    size: f.size,
                    cache_key: key,
                    display_name,
                    version,
                    cf_thumbnail: cf_thumb,
                });
            }
        }
        flush_batch(&mut batch, &tx, &ctx);

        if !allow_remote || remote_todos.is_empty() {
            return;
        }

        // Pass 2: CurseForge thumbnails first, then Modrinth bulk hash -> project icon_url lookup.
        let mut need_modrinth: Vec<(RemoteTodo, String)> = Vec::new();
        for todo in remote_todos {
            if let Some(url) = &todo.cf_thumbnail {
                if let Some(icon) = fetch_remote_icon(url) {
                    save_cached(
                        &cache_root,
                        &todo.cache_key,
                        &CachedMeta {
                            display_name: todo.display_name.clone(),
                            version: todo.version.clone(),
                            checked_remote: true,
                        },
                        Some(&icon),
                    );
                    batch.push(ModVisualMeta {
                        file: todo.file,
                        display_name: todo.display_name,
                        version: todo.version,
                        icon_rgba: Some(icon),
                    });
                    if batch.len() >= BATCH_SIZE {
                        flush_batch(&mut batch, &tx, &ctx);
                    }
                    continue;
                }
            }
            if let Some(sha1) = sha1_file_hex(&dir.join(&todo.file)) {
                need_modrinth.push((todo, sha1));
            }
        }
        flush_batch(&mut batch, &tx, &ctx);

        if need_modrinth.is_empty() {
            return;
        }

        let mut hash_to_proj: HashMap<String, String> = HashMap::new();
        let mut modrinth_reachable = false;
        for chunk in need_modrinth.chunks(100) {
            let hashes: Vec<&str> = chunk.iter().map(|(_, h)| h.as_str()).collect();
            let resp = http::agent(20)
                .post("https://api.modrinth.com/v2/version_files")
                .set("Content-Type", "application/json")
                .send_json(json!({"hashes": hashes, "algorithm": "sha1"}));
            if let Ok(r) = resp {
                if let Ok(Value::Object(map)) = r.into_json::<Value>() {
                    modrinth_reachable = true;
                    for (h, ver) in map {
                        if let Some(pid) = ver["project_id"].as_str() {
                            hash_to_proj.insert(h, pid.to_string());
                        }
                    }
                }
            }
        }

        let proj_ids: Vec<String> = hash_to_proj.values().cloned().collect::<HashSet<_>>().into_iter().collect();
        let mut proj_info: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
        for chunk in proj_ids.chunks(100) {
            let ids_json = serde_json::to_string(chunk).unwrap_or_else(|_| "[]".into());
            let url = format!("https://api.modrinth.com/v2/projects?ids={}", url_encode(&ids_json));
            if let Ok(Value::Array(arr)) = http::get_json(&url) {
                for p in arr {
                    if let Some(id) = p["id"].as_str() {
                        let title = clean_meta_str(p["title"].as_str());
                        let icon_url = clean_meta_str(p["icon_url"].as_str());
                        proj_info.insert(id.to_string(), (title, icon_url));
                    }
                }
            }
        }

        // Cache downloaded project icons in memory during this run so duplicate/shared project ids download once.
        let mut icon_by_url: HashMap<String, Option<(usize, usize, Vec<u8>)>> = HashMap::new();
        for (todo, sha1) in need_modrinth {
            let _ = &todo.base_name;
            let _ = todo.size;
            let mut dname = todo.display_name.clone();
            let mut icon = None;
            if let Some(pid) = hash_to_proj.get(&sha1) {
                if let Some((title, icon_url)) = proj_info.get(pid) {
                    if dname.is_none() {
                        dname = title.clone();
                    }
                    if let Some(u) = icon_url {
                        icon = icon_by_url
                            .entry(u.clone())
                            .or_insert_with(|| fetch_remote_icon(u))
                            .clone();
                    }
                }
            }
            if modrinth_reachable {
                save_cached(
                    &cache_root,
                    &todo.cache_key,
                    &CachedMeta {
                        display_name: dname.clone(),
                        version: todo.version.clone(),
                        checked_remote: true,
                    },
                    icon.as_ref(),
                );
            }
            if icon.is_some() || dname != todo.display_name {
                batch.push(ModVisualMeta {
                    file: todo.file,
                    display_name: dname,
                    version: todo.version,
                    icon_rgba: icon,
                });
                if batch.len() >= BATCH_SIZE {
                    flush_batch(&mut batch, &tx, &ctx);
                }
            }
        }
        flush_batch(&mut batch, &tx, &ctx);
    });
    rx
}

/// Extract pixel-art item/block icons (`assets/<ns>/textures/(item|block)/<name>.png`) from
/// the pack's installed `.jar` files for the given `mod:item` ids (used in the Quests tree & list).
pub fn spawn_quest_item_icons(
    game_dir: PathBuf,
    icon_ids: Vec<String>,
    ctx: egui::Context,
) -> Receiver<Vec<(String, usize, usize, Vec<u8>)>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut unique: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for id in icon_ids {
            let clean = id.trim().to_ascii_lowercase();
            if !clean.is_empty() && clean.contains(':') && seen.insert(clean.clone()) {
                unique.push(clean);
            }
        }
        if unique.is_empty() {
            return;
        }
        let cache_root = cache_dir();
        let mut pending: Vec<(String, String, String, String)> = Vec::new(); // (full_id, ns, name, cache_key)
        let mut batch: Vec<(String, usize, usize, Vec<u8>)> = Vec::new();

        for full in unique {
            let Some((ns_s, item_s)) = full.split_once(':') else { continue };
            let ns = ns_s.to_string();
            let item = item_s.to_string();
            let mut hasher = Sha1::new();
            hasher.update(full.as_bytes());
            let key = format!("qitem_{}", &hasher.digest().to_string()[..16]);
            let png_path = cache_root.join(format!("{key}.png"));
            if png_path.is_file() {
                if let Ok(bytes) = std::fs::read(&png_path) {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = img.to_rgba8();
                        batch.push((full, rgba.width() as usize, rgba.height() as usize, rgba.into_raw()));
                        continue;
                    }
                }
            }
            pending.push((full, ns, item, key));
        }
        if !batch.is_empty() {
            let _ = tx.send(std::mem::take(&mut batch));
            ctx.request_repaint();
        }
        if pending.is_empty() {
            return;
        }

        // Group pending items by namespace so we look for relevant jars first.
        let mods_dir = game_dir.join("mods");
        let mut jars: Vec<PathBuf> = std::fs::read_dir(&mods_dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        let low = p.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                        low.ends_with(".jar") || low.ends_with(".jar.disabled")
                    })
                    .collect()
            })
            .unwrap_or_default();
        jars.sort();

        // Also check the official Minecraft client jar in `.minecraft/versions/<ver>/<ver>.jar` if available?
        // For modded items, matching jars by namespace prefix is super fast (<50ms).
        let mut by_ns: HashMap<String, Vec<(String, String, String)>> = HashMap::new();
        for (full, ns, item, key) in pending {
            by_ns.entry(ns).or_default().push((full, item, key));
        }

        let decode_item_sprite = |bytes: &[u8]| -> Option<(usize, usize, Vec<u8>)> {
            let img = image::load_from_memory(bytes).ok()?;
            let mut rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            if w == 0 || h == 0 {
                return None;
            }
            // Animated Minecraft texture strips are tall multiples of `w`: crop the first square frame.
            if h > w && h % w == 0 {
                let cropped = image::imageops::crop(&mut rgba, 0, 0, w, w).to_image();
                return Some((w as usize, w as usize, cropped.into_raw()));
            }
            Some((w as usize, h as usize, rgba.into_raw()))
        };

        for (ns, items) in by_ns {
            if ns == "minecraft" {
                continue;
            }
            let ns_short = ns.replace('_', "").replace('-', "");
            // Prioritize jars whose filename contains the namespace (95%+ hit on first jar!)
            let mut candidate_jars: Vec<&PathBuf> = jars
                .iter()
                .filter(|j| {
                    let fname = j.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase().replace(['_', '-'], "")).unwrap_or_default();
                    fname.contains(&ns_short)
                })
                .collect();
            if candidate_jars.is_empty() {
                candidate_jars = jars.iter().take(60).collect();
            }
            let mut remaining = items;
            for jar_path in candidate_jars {
                if remaining.is_empty() {
                    break;
                }
                let Ok(file) = File::open(jar_path) else { continue };
                let Ok(mut archive) = zip::ZipArchive::new(file) else { continue };
                let mut still = Vec::new();
                for (full, item, key) in remaining {
                    let paths = [
                        format!("assets/{ns}/textures/item/{item}.png"),
                        format!("assets/{ns}/textures/block/{item}.png"),
                        format!("assets/{ns}/textures/items/{item}.png"),
                        format!("assets/{ns}/textures/blocks/{item}.png"),
                        format!("assets/{ns}/textures/block/{item}_front.png"),
                        format!("assets/{ns}/textures/block/{item}_side.png"),
                    ];
                    let mut decoded = None;
                    for p in &paths {
                        if let Some(bytes) = read_zip_entry_bytes(&mut archive, p, 512 * 1024) {
                            if let Some(spr) = decode_item_sprite(&bytes) {
                                decoded = Some(spr);
                                break;
                            }
                        }
                    }
                    if let Some((w, h, px)) = decoded {
                        let _ = std::fs::create_dir_all(&cache_root);
                        let _ = image::save_buffer(
                            cache_root.join(format!("{key}.png")),
                            &px,
                            w as u32,
                            h as u32,
                            image::ColorType::Rgba8,
                        );
                        batch.push((full, w, h, px));
                    } else {
                        still.push((full, item, key));
                    }
                }
                remaining = still;
            }
        }
        if !batch.is_empty() {
            let _ = tx.send(batch);
            ctx.request_repaint();
        }
    });
    rx
}

// ---------- Modpack / Instance Icons (Sidebar, Instalados & Pack Chat) ----------

#[derive(Clone, Debug)]
pub struct PackIconRequest {
    pub key: String,
    pub display_name: String,
    pub game_dir: Option<PathBuf>,
    pub prism_dir: Option<PathBuf>,
}

fn pack_cache_dir() -> PathBuf {
    storage::data_dir().join("pack_icons_cache")
}

fn pack_cache_key(key: &str, name: &str) -> String {
    let mut h = Sha1::new();
    h.update(key.to_ascii_lowercase().as_bytes());
    h.update(b"|");
    h.update(name.trim().to_ascii_lowercase().as_bytes());
    h.digest().to_string()[..20].to_string()
}

/// Center-crop and scale an image into a crisp square 96x96 RGBA icon (never stretched).
fn decode_pack_icon_bytes(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image();
    let resized = if side > 96 {
        image::imageops::resize(&cropped, 96, 96, image::imageops::FilterType::Lanczos3)
    } else {
        cropped
    };
    Some((resized.width() as usize, resized.height() as usize, resized.into_raw()))
}

/// Returns true for generic bare loader profiles ("NeoForge", "Fabric 1.21.1", "fabric-loader-0.16.10-1.21.1")
/// so we display their authentic loader emblem instead of searching modpacks for "NeoForge".
pub fn is_generic_loader_name(name: &str) -> bool {
    let tokens: Vec<String> = name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if tokens.is_empty() {
        return true;
    }
    tokens.iter().all(|t| {
        matches!(
            t.as_str(),
            "fabric" | "forge" | "neoforge" | "quilt" | "loader" | "minecraft" | "mc" | "vanilla" | "release" | "snapshot" | "latest" | "default" | "official" | "shared"
        ) || t.chars().all(|c| c.is_ascii_digit() || c == '.')
    })
}

fn find_local_pack_icon_file(game_dir: &Path, prism_dir: Option<&Path>) -> (Option<PathBuf>, Option<String>) {
    let names = [
        ".packpilot-icon.png",
        "icon.png",
        "icon.webp",
        "icon.jpg",
        "icon.jpeg",
        "pack.png",
        "logo.png",
    ];
    let mut search_dirs = vec![game_dir.to_path_buf()];
    if let Some(parent) = game_dir.parent() {
        // Prism instances put icon files/instance.cfg in the parent of `.minecraft`
        if game_dir.file_name().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case(".minecraft") || s.eq_ignore_ascii_case("minecraft")).unwrap_or(false) {
            search_dirs.push(parent.to_path_buf());
        }
    }

    for dir in &search_dirs {
        for n in &names {
            let p = dir.join(n);
            if p.is_file() {
                return (Some(p), None);
            }
        }
    }

    let mut remote_url: Option<String> = None;

    for dir in &search_dirs {
        // 1. Packpilot metadata (.packpilot-pack.json)
        if let Ok(txt) = std::fs::read_to_string(dir.join(".packpilot-pack.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(u) = v["iconUrl"].as_str().map(str::trim).filter(|s| s.starts_with("http")) {
                    remote_url = Some(u.to_string());
                }
            }
        }
        // 2. CurseForge App metadata (minecraftinstance.json)
        if let Ok(txt) = std::fs::read_to_string(dir.join("minecraftinstance.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                for cand in [
                    v["cachedImage"].as_str(),
                    v["thumbnailUrl"].as_str(),
                    v["installedModpack"]["cachedImage"].as_str(),
                    v["installedModpack"]["thumbnailUrl"].as_str(),
                ]
                .into_iter()
                .flatten()
                {
                    let c = cand.trim();
                    if c.is_empty() {
                        continue;
                    }
                    if c.starts_with("http://") || c.starts_with("https://") {
                        if remote_url.is_none() {
                            remote_url = Some(c.to_string());
                        }
                    } else {
                        let p = PathBuf::from(c);
                        if p.is_file() {
                            return (Some(p), remote_url);
                        }
                    }
                }
            }
        }
        // 3. Modrinth App metadata (profile.json)
        if let Ok(txt) = std::fs::read_to_string(dir.join("profile.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(ip) = v["icon_path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let p = PathBuf::from(ip);
                    if p.is_file() {
                        return (Some(p), remote_url);
                    }
                    let rel = dir.join(ip);
                    if rel.is_file() {
                        return (Some(rel), remote_url);
                    }
                }
            }
        }
        // 4. Prism Launcher metadata (instance.cfg iconKey=...)
        if let Ok(cfg) = std::fs::read_to_string(dir.join("instance.cfg")) {
            for line in cfg.lines() {
                if let Some(key) = line.strip_prefix("iconKey=") {
                    let k = key.trim();
                    if !k.is_empty() && k != "default" {
                        let base_prism = prism_dir
                            .map(|p| p.to_path_buf())
                            .or_else(|| dir.parent().and_then(|p| p.parent()).map(|p| p.to_path_buf()));
                        if let Some(pd) = base_prism {
                            let icons_dir = pd.join("icons");
                            for ext in ["png", "webp", "jpg", "jpeg"] {
                                let p = icons_dir.join(format!("{k}.{ext}"));
                                if p.is_file() {
                                    return (Some(p), remote_url);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    (None, remote_url)
}

fn lookup_modrinth_pack_icon_url(name: &str) -> Option<String> {
    let clean = crate::curseforge::clean_pack_search_name(name);
    if clean.len() < 3 {
        return None;
    }
    let url = format!(
        "https://api.modrinth.com/v2/search?query={}&facets=%5B%5B%22project_type%3Amodpack%22%5D%5D&limit=5",
        url_encode(&clean)
    );
    let v = http::get_json(&url).ok()?;
    let hits = v["hits"].as_array()?;
    let target_l = clean.to_ascii_lowercase();
    let best = hits
        .iter()
        .filter(|h| h["icon_url"].as_str().map(|s| !s.trim().is_empty()).unwrap_or(false))
        .max_by_key(|h| {
            let t = crate::curseforge::clean_pack_search_name(h["title"].as_str().unwrap_or("")).to_ascii_lowercase();
            let exact = if t == target_l { 1000 } else if t.contains(&target_l) || target_l.contains(&t) { 450 } else { 0 };
            let dl = h["downloads"].as_u64().unwrap_or(0).min(500_000) / 1000;
            exact + dl
        })?;
    let t = crate::curseforge::clean_pack_search_name(best["title"].as_str().unwrap_or("")).to_ascii_lowercase();
    let target_words: Vec<&str> = target_l.split_whitespace().filter(|w| w.len() >= 3).collect();
    let word_overlap = target_words.iter().filter(|w| t.contains(**w)).count();
    if word_overlap == 0 && !t.contains(&target_l) && !target_l.contains(&t) {
        return None;
    }
    best["icon_url"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn fetch_pack_icon_url_bytes(url: &str) -> Option<(usize, usize, Vec<u8>)> {
    let resp = http::agent(15).get(url).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(MAX_ICON_FILE_BYTES).read_to_end(&mut buf).ok()?;
    decode_pack_icon_bytes(&buf)
}

/// Resolve modpack/instance icons asynchronously (local launcher icons → disk cache → keyless Modrinth & CurseForge lookup).
pub fn spawn_pack_icons_loader(
    requests: Vec<PackIconRequest>,
    ctx: egui::Context,
) -> Receiver<(String, Option<(usize, usize, Vec<u8>)>)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let cache_root = pack_cache_dir();
        let _ = std::fs::create_dir_all(&cache_root);
        let now = storage::now_secs();

        for req in requests {
            let ckey = pack_cache_key(&req.key, &req.display_name);
            let png_cache = cache_root.join(format!("{ckey}.png"));
            let miss_cache = cache_root.join(format!("{ckey}.miss"));

            // 1. Local launcher/profile icon file
            let mut remote_hint: Option<String> = None;
            if let Some(ref gd) = req.game_dir {
                let (local_file, hint) = find_local_pack_icon_file(gd, req.prism_dir.as_deref());
                remote_hint = hint;
                if let Some(path) = local_file {
                    if let Ok(bytes) = std::fs::read(&path) {
                        if let Some(rgba) = decode_pack_icon_bytes(&bytes) {
                            let _ = tx.send((req.key.clone(), Some(rgba)));
                            ctx.request_repaint();
                            continue;
                        }
                    }
                }
            }

            // 2. Disk cache hit
            if png_cache.is_file() {
                if let Ok(bytes) = std::fs::read(&png_cache) {
                    if let Some(rgba) = decode_pack_icon_bytes(&bytes) {
                        let _ = tx.send((req.key.clone(), Some(rgba)));
                        ctx.request_repaint();
                        continue;
                    }
                }
            }

            // 3. Bare loader profile (e.g. "NeoForge", "Fabric") -> let UI draw crisp vector loader emblem
            if remote_hint.is_none() && is_generic_loader_name(&req.display_name) {
                let _ = tx.send((req.key.clone(), None));
                ctx.request_repaint();
                continue;
            }

            // 4. Recent negative cache (avoid repeating remote misses within 24h)
            if remote_hint.is_none() && miss_cache.is_file() {
                if let Ok(ts) = std::fs::read_to_string(&miss_cache).and_then(|s| s.trim().parse::<u64>().map_err(|_| std::io::ErrorKind::InvalidData.into())) {
                    if now.saturating_sub(ts) < 86_400 {
                        let _ = tx.send((req.key.clone(), None));
                        ctx.request_repaint();
                        continue;
                    }
                }
            }

            // 5. Keyless remote icon lookup (explicit URL hint → CurseForge/Bearman → Modrinth)
            let url = remote_hint
                .or_else(|| crate::curseforge::lookup_pack_icon_url(&req.display_name))
                .or_else(|| lookup_modrinth_pack_icon_url(&req.display_name));

            let loaded = url.as_deref().and_then(fetch_pack_icon_url_bytes);
            if let Some((w, h, ref px)) = loaded {
                let _ = image::save_buffer(&png_cache, px, w as u32, h as u32, image::ColorType::Rgba8);
                // Persist directly inside managed Packpilot modpack folders so future loads are instant & offline.
                if let Some(ref gd) = req.game_dir {
                    if gd.to_string_lossy().to_ascii_lowercase().contains("modbot-profiles") {
                        let _ = image::save_buffer(gd.join(".packpilot-icon.png"), px, w as u32, h as u32, image::ColorType::Rgba8);
                    }
                }
                let _ = std::fs::remove_file(&miss_cache);
            } else {
                let _ = std::fs::write(&miss_cache, now.to_string());
            }
            let _ = tx.send((req.key.clone(), loaded));
            ctx.request_repaint();
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_generic_loader_names_from_real_modpacks() {
        assert!(is_generic_loader_name("NeoForge"));
        assert!(is_generic_loader_name("fabric-loader-0.16.10-1.21.1"));
        assert!(is_generic_loader_name("Forge 1.20.1"));
        assert!(is_generic_loader_name("1.21.4 Vanilla"));
        assert!(!is_generic_loader_name("Prominence™ II: Hasturian Era"));
        assert!(!is_generic_loader_name("All the Mods 10"));
        assert!(!is_generic_loader_name("Better MC [FABRIC]"));
    }
}
