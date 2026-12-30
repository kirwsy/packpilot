//! Modrinth: search, versions, project details, downloads and .mrpack modpacks.

use crate::http::{self, url_encode};
use crate::minecraft::{self, Env};
use crate::storage::{ModpackContentEntry, ModpackPhoto, ModpackPreview};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const API: &str = "https://api.modrinth.com/v2";
pub const PACK_HOSTS: &[&str] = &["cdn.modrinth.com", "github.com", "raw.githubusercontent.com", "gitlab.com"];

/// Words that only hurt Modrinth's every-word-must-match search (main.js:25333).
fn strip_noise(query: &str, project_type: &str) -> String {
    let noise_all = ["forge", "fabric", "neoforge", "quilt", "minecraft", "mc", "mod", "mods"];
    let noise_pack = ["forge", "fabric", "neoforge", "quilt"];
    let list: &[&str] = if project_type == "modpack" { &noise_pack } else { &noise_all };
    let kept: Vec<&str> = query
        .split_whitespace()
        .filter(|w| {
            let lw = w.to_lowercase();
            let is_version = lw.trim_end_matches(".x").split('.').count() >= 2 && lw.trim_end_matches(".x").split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
            !list.contains(&lw.as_str()) && !is_version
        })
        .collect();
    let cleaned = kept.join(" ");
    if cleaned.is_empty() {
        query.trim().to_string()
    } else {
        cleaned
    }
}

fn search_once(query: &str, mc: &str, loader: Option<&str>, project_type: &str, limit: u32) -> Result<Value, String> {
    let mut facets = vec![vec![format!("versions:{mc}")], vec![format!("project_type:{project_type}")]];
    if (project_type == "mod" || project_type == "modpack") && loader.is_some() {
        facets.push(vec![format!("categories:{}", loader.unwrap())]);
    }
    let url = format!(
        "{API}/search?query={}&facets={}&limit={}",
        url_encode(query),
        url_encode(&serde_json::to_string(&facets).unwrap_or_default()),
        limit
    );
    let v = http::get_json(&url).map_err(|e| format!("Modrinth search failed: {e}"))?;
    let hits: Vec<Value> = v["hits"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|h| {
            let gallery_count = h["gallery"].as_array().map(|a| a.len()).unwrap_or(0);
            json!({
                "slug": h["slug"], "title": h["title"], "description": h["description"],
                "downloads": h["downloads"], "projectId": h["project_id"], "latestVersion": h["latest_version"],
                "clientSide": h["client_side"], "categories": h["categories"],
                "iconUrl": h["icon_url"], "galleryCount": gallery_count,
            })
        })
        .collect();
    Ok(json!({"hits": hits, "totalHits": v["total_hits"]}))
}

pub fn search(args: &Value) -> Result<Value, String> {
    let query = args["query"].as_str().unwrap_or("").to_string();
    let mc = args["mcVersion"].as_str().unwrap_or("").trim().to_string();
    if mc.is_empty() {
        return Err("mcVersion is required (ask the user which Minecraft version if you don't know).".into());
    }
    let project_type = args["projectType"].as_str().unwrap_or("mod");
    let loader = args["loader"].as_str().filter(|s| !s.is_empty());
    if project_type == "mod" && loader.is_none() {
        return Err("Missing loader: searching mods requires a loader (fabric/forge/neoforge).".into());
    }
    let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 100) as u32;
    let original = strip_noise(&query, project_type);
    let first = search_once(&original, &mc, loader, project_type, limit)?;
    let has_hits = |v: &Value| v["hits"].as_array().map(|a| !a.is_empty()).unwrap_or(false);
    if has_hits(&first) {
        let mut out = first;
        if original != query.trim() {
            out["queryUsed"] = json!(original);
        }
        return Ok(out);
    }
    let words: Vec<&str> = original.split(' ').collect();
    for n in (1..words.len()).rev() {
        let variant = words[..n].join(" ");
        let r = search_once(&variant, &mc, loader, project_type, limit)?;
        if has_hits(&r) {
            let mut out = r;
            out["queryUsed"] = json!(variant);
            out["note"] = json!(format!("No results for \"{query}\"; these are for the broader \"{variant}\". Check they fit before concluding anything."));
            return Ok(out);
        }
    }
    let mut out = first;
    out["note"] = json!("Zero hits does not mean it isn't on Modrinth: every query word must match. Retry with 1-2 words, the mod's real name, or get_mod_versions with a guessed slug.");
    Ok(out)
}

fn not_found_message(slug: &str) -> String {
    let similar = http::get_json(&format!("{API}/search?query={}&limit=5", url_encode(&slug.replace('-', " "))))
        .ok()
        .and_then(|v| v["hits"].as_array().cloned())
        .map(|a| a.iter().filter_map(|h| h["slug"].as_str().map(|s| s.to_string())).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    if similar.is_empty() {
        format!("No Modrinth project with slug '{slug}'.")
    } else {
        format!("No Modrinth project with slug '{slug}'. Similar real slugs: {similar}")
    }
}

pub fn versions(args: &Value) -> Result<Value, String> {
    let slug = args["slug"].as_str().unwrap_or("").trim().to_string();
    if slug.is_empty() || slug == "undefined" || slug == "null" {
        return Err("Missing slug: pass the slug or project id from a search result.".into());
    }
    let project_type = args["projectType"].as_str().unwrap_or("mod");
    let loader = args["loader"].as_str().filter(|s| !s.is_empty());
    if project_type == "mod" && loader.is_none() {
        return Err("Missing loader: mod versions need a loader (fabric/forge/neoforge).".into());
    }
    let mc = args["mcVersion"].as_str().unwrap_or("").trim().to_string();
    let mut url = format!("{API}/project/{}/version?", url_encode(&slug));
    if (project_type == "mod" || project_type == "modpack") && loader.is_some() {
        url.push_str(&format!("loaders={}&", url_encode(&format!("[\"{}\"]", loader.unwrap()))));
    }
    if !mc.is_empty() {
        url.push_str(&format!("game_versions={}", url_encode(&format!("[\"{mc}\"]"))));
    }
    let v = match http::get_json(&url) {
        Ok(v) => v,
        Err(e) if e.status == 404 => return Err(not_found_message(&slug)),
        Err(e) => return Err(format!("Modrinth versions fetch failed for {slug}: {e}")),
    };
    let list: Vec<Value> = v
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|ver| {
            let files = ver["files"].as_array()?;
            let file = files.iter().find(|f| f["primary"].as_bool() == Some(true)).or_else(|| files.first())?;
            let deps: Vec<Value> = ver["dependencies"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter(|d| d["dependency_type"].as_str() != Some("embedded"))
                .map(|d| json!({"projectId": d["project_id"], "versionId": d["version_id"], "dependencyType": d["dependency_type"]}))
                .collect();
            Some(json!({
                "id": ver["id"], "name": ver["name"], "versionNumber": ver["version_number"], "versionType": ver["version_type"],
                "datePublished": ver["date_published"], "loaders": ver["loaders"], "gameVersions": ver["game_versions"],
                "filename": file["filename"], "dependencies": deps,
            }))
        })
        .take(8)
        .collect();
    let mut out = json!({"slug": slug, "versions": list});
    if out["versions"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
        out["note"] = json!("The project exists but has no build for this Minecraft version + loader. Use get_mod_details to see what it supports.");
    }
    Ok(out)
}

/// Fetch a Modrinth project's details plus a `ModpackPreview` when it is a modpack or has gallery photos.
pub fn details_with_preview(args: &Value) -> Result<(Value, Option<ModpackPreview>), String> {
    let slug = args["slug"].as_str().unwrap_or("").trim().to_string();
    let v = match http::get_json(&format!("{API}/project/{}", url_encode(&slug))) {
        Ok(v) => v,
        Err(e) if e.status == 404 => return Err(not_found_message(&slug)),
        Err(e) => return Err(format!("Modrinth project fetch failed: {e}")),
    };
    let body = v["body"].as_str().unwrap_or("");
    let body_trimmed: String = body.chars().take(6000).collect();
    let gv = v["game_versions"].as_array().cloned().unwrap_or_default();
    let recent: Vec<Value> = gv.iter().rev().take(25).cloned().collect();
    let photos = extract_gallery_photos(&v);
    let gallery_json: Vec<Value> = photos
        .iter()
        .map(|p| json!({"url": p.url, "rawUrl": p.raw_url, "title": p.title, "description": p.description}))
        .collect();
    let project_type = v["project_type"].as_str().unwrap_or("");
    let preview = if project_type == "modpack" || !photos.is_empty() {
        Some(preview_from_project_json(&v))
    } else {
        None
    };
    let out = json!({
        "slug": v["slug"], "title": v["title"], "projectType": project_type, "description": v["description"],
        "iconUrl": v["icon_url"], "categories": v["categories"],
        "loaders": v["loaders"], "recentGameVersions": recent, "clientSide": v["client_side"], "serverSide": v["server_side"],
        "downloads": v["downloads"], "gallery": gallery_json, "body": body_trimmed,
    });
    Ok((out, preview))
}

struct VersionFile {
    sha1: String,
    url: String,
    filename: String,
    project_id: String,
    loaders: Vec<String>,
    game_versions: Vec<String>,
    /// Project ids this version needs (dependency_type "required").
    required: Vec<String>,
}

pub(crate) fn stage_datapack(id:&str, destination:impl FnOnce(&str)->Result<PathBuf,String>)->Result<String,String>{
    let file=resolve_version_file(id)?;
    let project=http::get_json(&format!("{API}/project/{}",url_encode(&file.project_id))).map_err(|e|e.to_string())?;
    if project["project_type"]!="datapack" {return Err("Essa versão não é de um datapack do Modrinth.".into())}
    let path=destination(&file.filename)?;
    http::download_to(&file.url,&path)?;
    if file.sha1.len()!=40 || sha1_file(&path).as_deref()!=Some(file.sha1.as_str()){
        return Err("O arquivo não confere com o hash do Modrinth.".into())
    }
    Ok(file.filename)
}

fn resolve_version_file(version_id: &str) -> Result<VersionFile, String> {
    let id = version_id.trim();
    if id.is_empty() || id.contains('/') || id.contains(':') {
        return Err("version_id must be the `id` from get_mod_versions (not a URL or file name).".into());
    }
    let v = match http::get_json(&format!("{API}/version/{}", url_encode(id))) {
        Ok(v) => v,
        Err(e) if e.status == 404 => return Err(format!("No Modrinth version with id '{id}'. Use an id from get_mod_versions.")),
        Err(e) => return Err(format!("Modrinth version fetch failed: {e}")),
    };
    let files = v["files"].as_array().cloned().unwrap_or_default();
    let file = files.iter().find(|f| f["primary"].as_bool() == Some(true)).or_else(|| files.first()).ok_or("That version has no files.")?;
    let url = file["url"].as_str().unwrap_or("").to_string();
    let host = http::host_of(&url).unwrap_or_default();
    if !PACK_HOSTS.contains(&host.as_str()) {
        return Err(format!("Refusing a download from {host}: not a Modrinth file host."));
    }
    let strs = |k: &str| -> Vec<String> { v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_ascii_lowercase())).collect()).unwrap_or_default() };
    let required = v["dependencies"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|d| d["dependency_type"].as_str() == Some("required"))
                .filter_map(|d| d["project_id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Ok(VersionFile {
        sha1: file["hashes"]["sha1"].as_str().unwrap_or_default().into(),
        url,
        filename: file["filename"].as_str().unwrap_or("").to_string(),
        project_id: v["project_id"].as_str().unwrap_or("").to_string(),
        loaders: strs("loaders"),
        game_versions: strs("game_versions"),
        required,
    })
}

/// Why a mod build doesn't fit the pack it's going into (its loader or Minecraft version), if it doesn't.
fn mismatch_with_pack(file: &VersionFile, mods_dir: &Path) -> Option<String> {
    let game_dir = mods_dir.parent()?;
    let (mc, loader) = crate::libfix::pack_versions(game_dir);
    if let Some(ld) = loader.as_deref() {
        let ok = file.loaders.is_empty()
            || file.loaders.iter().any(|l| l == ld)
            || (ld == "quilt" && file.loaders.iter().any(|l| l == "fabric"))
            || (ld == "neoforge" && mc.as_deref() == Some("1.20.1") && file.loaders.iter().any(|l| l == "forge"));
        if !ok {
            return Some(format!(
                "This build is for {} but the pack uses {ld}. Call get_mod_versions with loader \"{ld}\" and pick a version id from that list.",
                file.loaders.join("/")
            ));
        }
    }
    if let Some(mc) = mc.as_deref() {
        if !file.game_versions.is_empty() && !file.game_versions.iter().any(|g| g == mc) {
            return Some(format!(
                "This build is for Minecraft {} but the pack is on {mc}. Call get_mod_versions with mcVersion \"{mc}\" and pick a version id from that list.",
                file.game_versions.iter().rev().take(4).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    None
}

/// Other jars in `mods_dir` that are the same mod as `new_jar` (another version of it).
pub fn same_mod_already_there(mods_dir: &Path, new_jar: &Path) -> Vec<(String, String)> {
    let Some(meta) = crate::health::read_jar_meta(new_jar) else { return vec![] };
    let ids: Vec<&String> = meta.mod_ids.iter().filter(|i| !crate::health::BUILTIN_IDS.contains(&i.as_str())).collect();
    if ids.is_empty() {
        return vec![];
    }
    let new_name = new_jar.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(mods_dir) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".jar") || name.to_lowercase() == new_name {
            continue;
        }
        if let Some(other) = crate::health::read_jar_meta(&e.path()) {
            if let Some(id) = other.mod_ids.iter().find(|i| ids.contains(i)) {
                out.push((name, id.clone()));
            }
        }
    }
    out
}

fn clean_filename(raw: &str) -> Option<String> {
    let decoded = percent_decode(raw);
    let base = decoded.rsplit(['/', '\\']).next().unwrap_or("").to_string();
    (minecraft::safe_basename(&base)).then_some(base)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(a), Some(b)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((a * 16 + b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Download one Modrinth version's primary file into a folder (mods, shaderpacks or resourcepacks).
pub fn download(version_id: &str, dest_dir: &str, expect_ext: &str) -> Result<Value, String> {
    download_with(version_id, dest_dir, expect_ext, false)
}

/// `download`, for mods also making sure the build fits the pack and isn't a second copy of a mod
/// that's already there (two versions of one mod stop the game). `replace_existing` swaps the old
/// copy out (kept in the pack's backup folder) instead of refusing.
pub fn download_with(version_id: &str, dest_dir: &str, expect_ext: &str, replace_existing: bool) -> Result<Value, String> {
    if dest_dir.trim().is_empty() {
        return Err("destination folder is required (a profile's modsDir / shaderpacksDir / resourcepacksDir).".into());
    }
    let file = resolve_version_file(version_id)?;
    let name = clean_filename(&file.filename).ok_or("Could not get a safe file name for that download.")?;
    if !name.to_lowercase().ends_with(expect_ext) {
        return Err(format!("That version's file is {name}, not a {expect_ext} — it is probably the wrong kind of project for this tool."));
    }
    let dest = Path::new(dest_dir);
    if expect_ext == ".jar" {
        if let Some(why) = mismatch_with_pack(&file, dest) {
            return Err(format!("Not installed: {why}"));
        }
    }
    let path = dest.join(&name);
    let already = path.is_file();
    let pins = if expect_ext==".jar" {
        crate::packs::load(dest.parent().ok_or("Pasta sem instância.")?)?.pins
    } else {Default::default()};
    if pins.iter().any(|p|p.eq_ignore_ascii_case(&name)) {return Err(format!("{name} está fixado."));}
    let bytes = http::download_to(&file.url, &path)?;
    if file.sha1.len()!=40 || sha1_file(&path).as_deref()!=Some(file.sha1.as_str()) {
        let _=std::fs::remove_file(&path);
        return Err("O arquivo não confere com o hash publicado no Modrinth.".into());
    }
    // Safety check on every mod we add: a jar with malware signs is deleted right away.
    if expect_ext == ".jar" {
        let sec = crate::security::scan_jar(&path);
        if sec.level == crate::security::RiskLevel::Critical {
            let _ = std::fs::remove_file(&path);
            let reasons: Vec<String> = sec.findings.iter().map(|x| x.message.clone()).collect();
            return Err(format!("DOWNLOAD BLOQUEADO POR SEGURANÇA (arquivo removido): \"{name}\" tem sinais de malware: {}", reasons.join(" | ")));
        }
        let twins = same_mod_already_there(dest, &path);
        let mut replaced: Vec<String> = vec![];
        if !twins.is_empty() {
            if !replace_existing || twins.iter().any(|(n,_)|pins.contains(n)) {
                if !already {
                    let _ = std::fs::remove_file(&path);
                }
                let list: Vec<String> = twins.iter().map(|(f, id)| format!("{f} (mod id {id})")).collect();
                return Ok(json!({
                    "success": false,
                    "alreadyInstalled": true,
                    "existing": list,
                    "error": format!("This mod is already in the pack as {}. Nothing was added (two copies of a mod stop the game).", list.join(", ")),
                    "next": "Tell the user it's already installed. Only if they want this other version: call download_mod again with replace_existing:true (the old file goes to a backup), or use update_mods.",
                }));
            }
            let backup = dest.parent().unwrap_or(dest).join(".packpilot-backups").join("replaced-mods");
            let _ = std::fs::create_dir_all(&backup);
            for (f, _) in &twins {
                let target = backup.join(format!("{}-{f}", crate::storage::now_secs()));
                if std::fs::rename(dest.join(f), &target).is_ok() {
                    replaced.push(f.clone());
                }
            }
        }
        let mut out = json!({"success": true, "filename": name, "folder": dest_dir, "bytesWritten": bytes, "projectId": file.project_id, "safety": sec.level.label_pt()});
        if !replaced.is_empty() {
            out["replaced"] = json!(replaced);
        }
        if !file.required.is_empty() {
            out["requiredDependencies"] = json!(file.required);
            out["next"] = json!("This mod needs the projects in requiredDependencies: install each one that isn't in the pack yet (get_mod_versions with the project id as slug, same version and loader), then run check_modpack_health.");
        }
        return Ok(out);
    }
    Ok(json!({"success": true, "filename": name, "folder": dest_dir, "bytesWritten": bytes, "projectId": file.project_id}))
}

// ---------- Modrinth modpacks (.mrpack) ----------

struct PackFile {
    path: String,
    url: String,
    sha1: String,
    size: u64,
}

struct PackIndex {
    name: String,
    mc: String,
    loader: String,
    loader_version: String,
    files: Vec<PackFile>,
}

fn prepare_download(import: &crate::backup::Import, file: &PackFile,
    fetch: impl FnOnce(&Path) -> Result<u64, String>) -> Result<(), String> {
    let path = import.file(&file.path.replace('\\', "/"))?;
    let bytes = fetch(&path).map_err(|e| format!("{}: {e}", file.path))?;
    if (file.size > 0 && bytes != file.size) || sha1_file(&path).as_deref() != Some(file.sha1.as_str()) {
        return Err(format!("Download inválido: {}. Perfil preservado.", file.path));
    }
    Ok(())
}

#[test]
fn failed_import_does_not_touch_existing_jar() {
    let dir = tempfile::tempdir().unwrap();
    let file = PackFile { path: "mods/current.jar".into(), size: 4, sha1: "0".repeat(40), url: String::new() };
    let original = dir.path().join(&file.path);
    std::fs::create_dir(dir.path().join("mods")).unwrap();
    std::fs::write(&original, b"original").unwrap();
    let batch = crate::backup::Import::new().unwrap();
    assert!(prepare_download(&batch, &file, |_| Err("offline".into())).is_err());
    assert!(prepare_download(&batch, &file, |p| {
        std::fs::write(p, b"oops").unwrap();
        Ok(4)
    }).is_err());
    drop(batch);
    assert_eq!(std::fs::read(original).unwrap(), b"original");
}

fn escapes(path: &str) -> bool {
    let p = path.replace('\\', "/");
    p.starts_with('/') || p.contains(':') || p.split('/').any(|seg| seg == "..")
}

fn parse_index(text: &str) -> Result<PackIndex, (String, String)> {
    parse_index_for(text, "client")
}

/// Parse a pack's index keeping the files a `side` ("client" or "server") needs.
fn parse_index_for(text: &str, side: &str) -> Result<PackIndex, (String, String)> {
    let refuse = |code: &str, msg: String| Err((code.to_string(), msg));
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return refuse("bad_format_version", format!("modrinth.index.json is not valid JSON: {e}")),
    };
    if v["formatVersion"].as_i64() != Some(1) {
        return refuse("bad_format_version", "Only formatVersion 1 packs are supported.".into());
    }
    if v["game"].as_str() != Some("minecraft") {
        return refuse("bad_format_version", "This pack is not for Minecraft.".into());
    }
    let deps = v["dependencies"].as_object().cloned().unwrap_or_default();
    let mc = deps.get("minecraft").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if mc.is_empty() {
        return refuse("bad_format_version", "The pack doesn't say its Minecraft version.".into());
    }
    if deps.contains_key("quilt-loader") {
        return refuse("quilt_unsupported", "This pack needs the Quilt loader, which isn't supported. Look for a Fabric version of the same pack.".into());
    }
    let loaders: Vec<(&str, &str)> = [("fabric-loader", "fabric"), ("forge", "forge"), ("neoforge", "neoforge")]
        .iter()
        .filter(|(k, _)| deps.contains_key(*k))
        .map(|(k, l)| (*k, *l))
        .collect();
    if loaders.len() != 1 {
        return refuse("unknown_dependency", "The pack must declare exactly one mod loader.".into());
    }
    let (key, loader) = loaders[0];
    let loader_version = deps[key].as_str().unwrap_or("").to_string();
    let mut files = vec![];
    let mut seen = std::collections::HashSet::new();
    for (i, f) in v["files"].as_array().cloned().unwrap_or_default().iter().enumerate() {
        let path = f["path"].as_str().unwrap_or("").to_string();
        if path.is_empty() {
            return refuse("bad_format_version", format!("files[{i}] has no path."));
        }
        if escapes(&path) {
            return refuse("path_traversal_in_index", format!("files[{i}] tries to write outside the pack folder ({path}). Refusing the whole pack."));
        }
        if !seen.insert(path.to_lowercase()) {
            return refuse("bad_format_version", format!("files[{i}] repeats {path}."));
        }
        if f["env"][side].as_str() == Some("unsupported") {
            continue;
        }
        let sha1 = f["hashes"]["sha1"].as_str().unwrap_or("").to_lowercase();
        if sha1.len() != 40 || f["hashes"]["sha512"].as_str().map(|s| s.len()) != Some(128) {
            return refuse("bad_format_version", format!("files[{i}] ({path}) is missing its hashes."));
        }
        let downloads = f["downloads"].as_array().cloned().unwrap_or_default();
        let mut url = None;
        for d in &downloads {
            let Some(d) = d.as_str() else { continue };
            match http::host_of(d) {
                Some(h) if PACK_HOSTS.contains(&h.as_str()) => {
                    if url.is_none() {
                        url = Some(d.to_string())
                    }
                }
                _ => return refuse("disallowed_download_domain", format!("files[{i}] ({path}) downloads from a site outside the Modrinth allow-list.")),
            }
        }
        let Some(url) = url else { return refuse("bad_format_version", format!("files[{i}] ({path}) has no download.")) };
        files.push(PackFile { path, url, sha1, size: f["fileSize"].as_u64().unwrap_or(0) });
    }
    Ok(PackIndex { name: v["name"].as_str().unwrap_or("Modpack").to_string(), mc, loader: loader.into(), loader_version, files })
}

fn pack_cache_path(version_id: &str) -> PathBuf {
    std::env::temp_dir().join("modbot-livre-packs").join(format!("{}.mrpack", version_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()))
}

fn fetch_pack(version_id: &str) -> Result<(PathBuf, String), String> {
    let file = resolve_version_file(version_id)?;
    if !file.filename.to_lowercase().ends_with(".mrpack") {
        return Err("That version is not a Modrinth modpack (.mrpack). Use get_mod_versions with projectType 'modpack'.".into());
    }
    let path = pack_cache_path(version_id);
    if !path.exists() {
        http::download_to(&file.url, &path)?;
    }
    Ok((path, file.project_id))
}

pub(crate) fn read_index(pack: &Path) -> Result<String, String> {
    crate::security::require_safe_pack(pack)?;
    let f = std::fs::File::open(pack).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("The pack file is not a valid archive: {e}"))?;
    let mut entry = zip.by_name("modrinth.index.json").map_err(|_| "The archive has no modrinth.index.json — not a Modrinth modpack.".to_string())?;
    let mut text = String::new();
    let size=entry.size();
    if entry.by_ref().take(size+1).read_to_string(&mut text).map_err(|e|e.to_string())? as u64!=size {
        return Err("Índice de modpack incompleto.".into());
    }
    Ok(text)
}

fn sha1_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = sha1_smol::Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.digest().to_string())
}

/// Download the newest `.mrpack` of a Modrinth modpack (slug, id or exact name), optionally for
/// one Minecraft version. Returns the cached file.
pub fn fetch_modpack_latest(project: &str, mc_version: Option<&str>) -> Result<PathBuf, String> {
    let p = project.trim();
    if p.is_empty() {
        return Err("Diga qual modpack do Modrinth.".into());
    }
    let mut url = format!("{API}/project/{}/version", http::url_encode(p));
    if let Some(mc) = mc_version.filter(|s| !s.trim().is_empty()) {
        url.push_str(&format!("?game_versions={}", http::url_encode(&format!("[\"{mc}\"]"))));
    }
    let versions = match http::get_json(&url) {
        Ok(v) => v,
        Err(e) if e.status == 404 => {
            // Not a slug: search modpacks by name and take the best match.
            let hits = http::get_json(&format!(
                "{API}/search?limit=1&query={}&facets={}",
                http::url_encode(p),
                http::url_encode("[[\"project_type:modpack\"]]")
            ))
            .map_err(|e| e.to_string())?;
            let slug = hits["hits"][0]["slug"].as_str().ok_or_else(|| format!("Não achei o modpack \"{p}\" no Modrinth."))?.to_string();
            return fetch_modpack_latest(&slug, mc_version);
        }
        Err(e) => return Err(format!("O Modrinth não respondeu: {e}")),
    };
    let first = versions
        .as_array()
        .and_then(|a| a.iter().find(|v| v["files"].as_array().map(|f| f.iter().any(|x| x["filename"].as_str().unwrap_or("").ends_with(".mrpack"))).unwrap_or(false)))
        .ok_or_else(|| format!("O modpack \"{p}\" não tem versão .mrpack{}.", mc_version.map(|m| format!(" para o {m}")).unwrap_or_default()))?;
    let id = first["id"].as_str().unwrap_or("").to_string();
    fetch_pack(&id).map(|(path, _)| path)
}

/// Facts from a `.mrpack`: (name, minecraft version, loader, loader version, file count).
pub fn mrpack_info(pack: &Path) -> Result<(String, String, String, String, usize), String> {
    let index = parse_index_for(&read_index(pack)?, "server").map_err(|(_, msg)| msg)?;
    Ok((index.name, index.mc, index.loader, index.loader_version, index.files.len()))
}

/// Set up a server folder from a `.mrpack`: download every file a server needs (files marked
/// client-only are skipped), then write `overrides/` and `server-overrides/`.
pub fn install_mrpack_server(pack: &Path, dir: &Path, progress: &dyn Fn(String)) -> Result<Value, String> {
    let index = parse_index_for(&read_index(pack)?, "server").map_err(|(_, msg)| msg)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut failed = vec![];
    let count = index.files.len();
    for (i, f) in index.files.iter().enumerate() {
        let dest = dir.join(f.path.replace('\\', "/"));
        if dest.exists() && sha1_file(&dest).as_deref() == Some(f.sha1.as_str()) {
            continue;
        }
        progress(format!("Baixando {} de {}: {}", i + 1, count, f.path.rsplit('/').next().unwrap_or(&f.path)));
        let ok = http::download_to(&f.url, &dest).is_ok() && sha1_file(&dest).as_deref() == Some(f.sha1.as_str());
        if !ok {
            let _ = std::fs::remove_file(&dest);
            failed.push(f.path.clone());
        }
    }
    progress("Copiando as configurações do pack…".into());
    let mut written = 0usize;
    let file = std::fs::File::open(pack).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for prefix in ["overrides/", "server-overrides/"] {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().replace('\\', "/");
            let Some(rel) = name.strip_prefix(prefix) else { continue };
            if rel.is_empty() || entry.is_dir() || escapes(rel) {
                continue;
            }
            let dest = dir.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            crate::security::extract_override(&mut entry,&dest)?;
            written += 1;
        }
    }
    Ok(json!({
        "name": index.name, "mcVersion": index.mc, "loader": index.loader, "loaderVersion": index.loader_version,
        "filesInstalled": count - failed.len(), "failedFiles": failed, "overrideFilesWritten": written,
    }))
}

pub fn import_mrpack_with_preview(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<(Value, Option<ModpackPreview>), String> {
    let local_path = args["mrpack_path"].as_str().unwrap_or("").trim().to_string();
    let version_id = args["version_id"].as_str().unwrap_or("").trim().to_string();
    let confirmed = args["confirmed"].as_bool().unwrap_or(false);
    let (pack, project_id) = if !local_path.is_empty() {
        let p = PathBuf::from(&local_path);
        if !p.is_file() {
            return Err(format!("Arquivo de modpack não encontrado: {local_path}"));
        }
        crate::security::require_safe_pack(&p)?;
        // Check if this is a CurseForge .zip (manifest.json without modrinth.index.json)
        let is_cf_zip = std::fs::File::open(&p)
            .ok()
            .and_then(|f| zip::ZipArchive::new(f).ok())
            .map(|mut z| {
                let no_mr = z.by_name("modrinth.index.json").is_err();
                let has_cf = z.by_name("manifest.json").is_ok();
                no_mr && has_cf
            })
            .unwrap_or(false);
        if is_cf_zip {
            if !confirmed {
                let mv: Value = std::fs::File::open(&p)
                    .ok()
                    .and_then(|f| zip::ZipArchive::new(f).ok())
                    .and_then(|mut z| {
                        let mut s = String::new();
                        z.by_name("manifest.json").ok()?.read_to_string(&mut s).ok()?;
                        serde_json::from_str(&s).ok()
                    })
                    .unwrap_or_default();
                let name = mv["name"].as_str().unwrap_or("Modpack CurseForge");
                let mc = mv["minecraft"]["version"].as_str().unwrap_or("");
                let loader = mv["minecraft"]["modLoaders"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|x| x["id"].as_str())
                    .unwrap_or("fabric");
                let files_n = mv["files"].as_array().map(|a| a.len()).unwrap_or(0);
                return Ok((
                    json!({
                        "survey": true,
                        "source": "curseforge",
                        "keyless": true,
                        "name": name,
                        "mcVersion": mc,
                        "loader": loader,
                        "fileCount": files_n,
                        "totalMb": std::fs::metadata(&p).map(|m| m.len() / 1_048_576).unwrap_or(0),
                    }),
                    None,
                ));
            }
            let tier = args["shader_tier"].as_str();
            let ram = args["ram_gb"].as_u64();
            let res = crate::curseforge::install_curseforge_zip(env, &p, None, None, tier, ram, progress)?;
            return Ok((res, None));
        }
        (p, String::new())
    } else {
        if version_id.is_empty() {
            return Err("Informe version_id ou mrpack_path para importar o modpack.".into());
        }
        progress("Baixando o modpack…".into());
        fetch_pack(&version_id)?
    };
    let index = match parse_index(&read_index(&pack)?) {
        Ok(i) => i,
        Err((code, msg)) => return Ok((json!({"success": false, "reasonCode": code, "error": msg}), None)),
    };
    let has_overrides = {
        let f = std::fs::File::open(&pack).map_err(|e| e.to_string())?;
        let zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        let names: Vec<String> = zip.file_names().map(|s| s.to_string()).collect();
        names.iter().any(|n| n.starts_with("overrides/") || n.starts_with("client-overrides/"))
    };
    let total: u64 = index.files.iter().map(|f| f.size).sum();
    let supported = matches!(index.loader.as_str(), "fabric" | "forge" | "neoforge");
    if !confirmed {
        let base_preview = if !project_id.is_empty() {
            http::get_json(&format!("{API}/project/{}", url_encode(&project_id)))
                .ok()
                .map(|v| preview_from_project_json(&v))
                .unwrap_or_else(|| ModpackPreview {
                    id: format!("modrinth:{project_id}"),
                    title: index.name.clone(),
                    source: "Modrinth".into(),
                    ..Default::default()
                })
        } else {
            ModpackPreview {
                title: index.name.clone(),
                source: "Modrinth".into(),
                ..Default::default()
            }
        };
        let (summary_json, preview) = inspect_mrpack_archive(&pack, base_preview, progress).unwrap_or_else(|_| {
            (
                json!({}),
                ModpackPreview {
                    id: format!("modrinth:{project_id}"),
                    title: index.name.clone(),
                    mc_version: index.mc.clone(),
                    loader: index.loader.clone(),
                    total_files: index.files.len(),
                    total_mb: (total as f64 / 1048576.0).round() as u64,
                    ..Default::default()
                },
            )
        });
        return Ok((
            json!({
                "success": true, "survey": true, "name": index.name, "mcVersion": index.mc, "loader": index.loader,
                "loaderVersion": index.loader_version, "fileCount": index.files.len(), "totalBytes": total,
                "totalMb": (total as f64 / 1048576.0).round(), "hasOverrides": has_overrides,
                "canInstallHere": supported,
                "photoCount": preview.photos.len(),
                "mainMods": summary_json["mainMods"],
                "libraryCount": summary_json["libraryCount"],
                "shaders": summary_json["shaders"],
                "resourcepacks": summary_json["resourcepacks"],
                "quests": summary_json["quests"],
                "next": if supported { "Tell the user the size and ask; call again with confirmed:true only after they say yes." } else { "This loader isn't supported automatically here." },
            }),
            Some(preview),
        ));
    }
    if !supported {
        return Ok((
            json!({"success": false, "reasonCode": "loader_not_supported_here", "error": format!("This pack uses {}, which this app can't set up automatically.", index.loader)}),
            None,
        ));
    }
    let import = crate::backup::Import::new()?;
    let count = index.files.len();
    for (i, f) in index.files.iter().enumerate() {
        progress(format!("Baixando {} de {}: {}", i + 1, count, f.path.rsplit('/').next().unwrap_or(&f.path)));
        prepare_download(&import, f, |dest| http::download_to(&f.url, dest))?;
    }
    progress("Copiando as configurações do pack…".into());
    let mut written = 0usize;
    let file = std::fs::File::open(&pack).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for prefix in ["overrides/", "client-overrides/"] {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().replace('\\', "/");
            let Some(rel) = name.strip_prefix(prefix) else { continue };
            if rel.is_empty() || entry.is_dir() || escapes(rel) {
                continue;
            }
            let dest = import.file(rel)?;
            crate::security::extract_override(&mut entry,&dest)?;
            written += 1;
        }
    }
    let installed = match index.loader.as_str() {
        "fabric" => {
            progress(format!("Instalando o Fabric {} para o pack…", index.mc));
            minecraft::install_fabric(env, &index.mc, Some(&index.name), Some(&index.loader_version))
        }
        "forge" | "neoforge" => minecraft::install_forge_or_neoforge(
            env,
            &index.loader,
            &index.mc,
            Some(&index.name),
            Some(&index.loader_version),
            progress,
        ),
        _ => unreachable!(),
    };
    if installed["success"].as_bool() != Some(true) {
        return Ok((installed, None));
    }
    let game_dir = PathBuf::from(installed["gameDir"].as_str().unwrap_or(""));
    progress("Aplicando o modpack verificado…".into());
    import.apply(&game_dir)?;
    minecraft::write_pack_meta(&game_dir, &index.name, &index.mc, &index.loader, &index.loader_version);
    // Automatically allocate the recommended RAM for the installed modpack (including any bundled
    // shaders/resourcepacks and explicit RAM hint from the Modrinth page), safely clamped to this PC.
    let project_info = if !project_id.is_empty() {
        http::get_json(&format!("{API}/project/{}", url_encode(&project_id))).ok()
    } else {
        None
    };
    if let Some(ico) = project_info
        .as_ref()
        .and_then(|p| p["icon_url"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        minecraft::write_pack_meta_with_icon(&game_dir, &index.name, &index.mc, &index.loader, &index.loader_version, Some(ico));
        let _ = crate::curseforge::download_pack_icon_to_dir(ico, &game_dir);
    }
    let pack_ram_hint = project_info
        .as_ref()
        .and_then(|p| p["body"].as_str().and_then(minecraft::parse_recommended_ram_hint));
    let shader_tier = minecraft::ShaderRamTier::from_str_opt(args["shader_tier"].as_str());
    let ram_plan = minecraft::recommend_profile_ram(env, &game_dir, pack_ram_hint, shader_tier, None);
    let ram_target = args["ram_gb"].as_u64().filter(|&g| (2..=64).contains(&g)).unwrap_or(ram_plan.recommended_gb);
    let ram_set = minecraft::set_profile_ram(env, &game_dir, ram_target).ok();
    let ram_allocated_gb = ram_set.as_ref().and_then(|v| v["newRamGb"].as_u64());
    Ok((
        json!({
            "success": true,
            "name": index.name, "mcVersion": index.mc, "loader": index.loader,
            "gameDir": installed["gameDir"], "modsDir": installed["modsDir"], "launcher": installed["launcher"],
            "filesInstalled": count, "failedFiles": [], "overrideFilesWritten": written,
            "ramAllocatedGb": ram_allocated_gb,
            "ramRecommendation": ram_plan.to_json(),
            "nextStep": installed["nextStep"],
        }),
        None,
    ))
}

pub(crate) fn import_env(prefs: &minecraft::LauncherPrefs, launcher: &str) -> Env {
    if launcher.eq_ignore_ascii_case("prism") {
        minecraft::prism_env_for_prefs(prefs).unwrap_or_else(|| minecraft::resolve_env(prefs))
    } else {
        minecraft::resolve_env(prefs)
    }
}

pub fn import_catalog_pack(prefs: &minecraft::LauncherPrefs, launcher: &str, version: &str,
    progress: &dyn Fn(String)) -> Result<Value, String> {
    let args = json!({"version_id": version, "confirmed": true});
    let (res, _) = import_mrpack_with_preview(&import_env(prefs, launcher), &args, progress)?;
    if res["success"] != true {
        return Err(res["error"].as_str().map(String::from).unwrap_or_else(|| {
            format!("Instalação incompleta. {} arquivo(s) falharam.", res["failedFiles"].as_array().map_or(0, Vec::len))
        }));
    }
    Ok(res)
}

/// 1-click import of a locally downloaded Modrinth (`.mrpack`) or CurseForge (`.zip`) modpack — no API key needed.
pub fn import_local_modpack_archive(
    prefs: &minecraft::LauncherPrefs,
    play_launcher: &str,
    archive_path: &Path,
    progress: &dyn Fn(String),
) -> Result<Value, String> {
    if !archive_path.is_file() {
        return Err("O arquivo selecionado não foi encontrado.".into());
    }
    crate::security::require_safe_pack(archive_path)?;
    let (has_mrpack, has_cf_manifest) = {
        let f = std::fs::File::open(archive_path).map_err(|e| format!("Não consegui abrir o arquivo: {e}"))?;
        let mut z = zip::ZipArchive::new(f).map_err(|_| "Este arquivo não é um .mrpack nem um .zip válido de modpack.".to_string())?;
        let has_mr = z.by_name("modrinth.index.json").is_ok();
        let has_cf = z.by_name("manifest.json").is_ok();
        (has_mr, has_cf)
    };
    let env = import_env(prefs, play_launcher);
    if has_cf_manifest && !has_mrpack {
        return crate::curseforge::install_curseforge_zip(&env, archive_path, None, None, None, None, progress);
    }
    if !has_mrpack {
        return Err("Este arquivo não é um modpack válido (precisa ser um .mrpack do Modrinth ou .zip do CurseForge).".into());
    }
    let args = json!({
        "mrpack_path": archive_path.to_string_lossy(),
        "confirmed": true,
    });
    let (res, _) = import_mrpack_with_preview(&env, &args, progress)?;
    if res["success"].as_bool() == Some(false) {
        let err = res["error"].as_str().unwrap_or("Falha ao importar o modpack.").to_string();
        return Err(err);
    }
    Ok(res)
}

// ---------- Modpack gallery & contents inspection ----------

const BADGE_HOSTS: &[&str] = &[
    "shields.io",
    "img.shields.io",
    "badgen.net",
    "bstats.org",
    "ko-fi.com",
    "patreon.com",
    "opencollective.com",
    "paypal.com",
    "paypalobjects.com",
    "bisecthosting.com",
    "apexminecrafthosting.com",
];

fn is_badge_or_tracker_url(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    if !low.starts_with("https://") {
        return true;
    }
    if BADGE_HOSTS.iter().any(|h| low.contains(h)) {
        return true;
    }
    low.ends_with(".svg") || low.contains("/badge") || low.contains("shields.io")
}

/// Extract image URLs from a Modrinth project's `gallery` array (featured first, sorted by ordering),
/// falling back to screenshot URLs inside the markdown `body` if `gallery` is empty.
pub fn extract_gallery_photos(v: &Value) -> Vec<ModpackPhoto> {
    let mut items: Vec<(bool, i64, ModpackPhoto)> = Vec::new();
    let mut seen = HashSet::new();
    if let Some(arr) = v["gallery"].as_array() {
        for g in arr {
            let url = g["url"].as_str().unwrap_or("").trim().to_string();
            let raw_url = g["raw_url"].as_str().unwrap_or("").trim().to_string();
            let pick = if !url.is_empty() { url.clone() } else { raw_url.clone() };
            if !pick.starts_with("https://") || !seen.insert(pick.clone()) {
                continue;
            }
            let featured = g["featured"].as_bool().unwrap_or(false);
            let ordering = g["ordering"].as_i64().unwrap_or(0);
            items.push((
                featured,
                ordering,
                ModpackPhoto {
                    url: pick,
                    raw_url: if raw_url.starts_with("https://") { raw_url } else { url },
                    title: g["title"].as_str().unwrap_or("").trim().to_string(),
                    description: g["description"].as_str().unwrap_or("").trim().to_string(),
                },
            ));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut photos: Vec<ModpackPhoto> = items.into_iter().map(|(_, _, p)| p).collect();
    if photos.is_empty() {
        if let Some(body) = v["body"].as_str() {
            for (alt, url) in extract_markdown_image_urls(body) {
                if !is_badge_or_tracker_url(&url) && seen.insert(url.clone()) {
                    photos.push(ModpackPhoto {
                        url: url.clone(),
                        raw_url: url,
                        title: alt,
                        description: String::new(),
                    });
                    if photos.len() >= 10 {
                        break;
                    }
                }
            }
        }
    }
    photos
}

/// Extract `(alt, url)` pairs from Markdown `![alt](url)` and HTML `<img src="url">` in project descriptions.
pub fn extract_markdown_image_urls(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(pos) = rest.find("![") {
        let after = &rest[pos + 2..];
        if let Some(mid) = after.find("](") {
            let alt = after[..mid].trim().to_string();
            let url_part = &after[mid + 2..];
            if let Some(end) = url_part.find(')') {
                let raw = url_part[..end].split_whitespace().next().unwrap_or("").trim();
                if raw.starts_with("https://") {
                    out.push((alt, raw.to_string()));
                }
                rest = &url_part[end + 1..];
                continue;
            }
        }
        rest = &rest[pos + 2..];
    }
    let lower = body.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("<img") {
        let start = search_from + rel;
        let Some(tag_end) = body[start..].find('>') else { break };
        let tag = &body[start..start + tag_end];
        let tag_low = &lower[start..start + tag_end];
        if let Some(src_pos) = tag_low.find("src=") {
            let val = tag[src_pos + 4..].trim_start();
            let quote = val.chars().next();
            let url = if quote == Some('"') || quote == Some('\'') {
                let q = quote.unwrap();
                val[1..].split(q).next().unwrap_or("")
            } else {
                val.split_whitespace().next().unwrap_or("")
            };
            if url.starts_with("https://") {
                out.push((String::new(), url.to_string()));
            }
        }
        search_from = start + tag_end + 1;
    }
    out
}

pub fn preview_from_project_json(v: &Value) -> ModpackPreview {
    let slug = v["slug"].as_str().unwrap_or("").to_string();
    let id = v["id"].as_str().unwrap_or(&slug).to_string();
    let ptype = v["project_type"].as_str().unwrap_or("modpack");
    let loaders: Vec<String> = v["loaders"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(pretty_loader)).collect())
        .unwrap_or_default();
    let latest_mc = v["game_versions"]
        .as_array()
        .and_then(|a| a.last())
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    ModpackPreview {
        id: format!("modrinth:{id}"),
        title: v["title"].as_str().unwrap_or(&slug).to_string(),
        slug: slug.clone(),
        source: "Modrinth".into(),
        description: v["description"].as_str().unwrap_or("").to_string(),
        icon_url: v["icon_url"].as_str().unwrap_or("").to_string(),
        mc_version: latest_mc,
        loader: loaders.join(" / "),
        downloads: v["downloads"].as_u64().unwrap_or(0),
        photos: extract_gallery_photos(v),
        page_url: if slug.is_empty() { String::new() } else { format!("https://modrinth.com/{ptype}/{slug}") },
        ..Default::default()
    }
}

fn pretty_loader(l: &str) -> String {
    match l.to_ascii_lowercase().as_str() {
        "fabric" => "Fabric".into(),
        "forge" => "Forge".into(),
        "neoforge" => "NeoForge".into(),
        "quilt" => "Quilt".into(),
        other => other.to_string(),
    }
}

fn resolve_modpack_project(query: &str) -> Result<Value, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Informe o nome ou slug do modpack.".into());
    }
    match http::get_json(&format!("{API}/project/{}", url_encode(q))) {
        Ok(v) => Ok(v),
        Err(e) if e.status == 404 => {
            let search_url = format!(
                "{API}/search?limit=3&query={}&facets={}",
                url_encode(q),
                url_encode("[[\"project_type:modpack\"]]")
            );
            let hits = http::get_json(&search_url).map_err(|e2| format!("Modrinth search failed: {e2}"))?;
            let slug = hits["hits"][0]["slug"]
                .as_str()
                .ok_or_else(|| format!("Não encontrei o modpack \"{q}\" no Modrinth."))?;
            http::get_json(&format!("{API}/project/{}", url_encode(slug)))
                .map_err(|e2| format!("Modrinth project fetch failed: {e2}"))
        }
        Err(e) => Err(format!("Modrinth project fetch failed: {e}")),
    }
}

fn fetch_projects_bulk(ids: &[String]) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    let unique: Vec<String> = {
        let mut s = HashSet::new();
        ids.iter().filter(|id| !id.is_empty() && s.insert((*id).clone())).cloned().collect()
    };
    for chunk in unique.chunks(100) {
        let json_ids = serde_json::to_string(chunk).unwrap_or_default();
        let url = format!("{API}/projects?ids={}", url_encode(&json_ids));
        if let Ok(Value::Array(arr)) = http::get_json(&url) {
            for p in arr {
                if let Some(id) = p["id"].as_str() {
                    map.insert(id.to_string(), p);
                }
            }
        }
    }
    map
}

pub fn extract_modrinth_project_id_from_url(url: &str) -> Option<String> {
    let rest = url.split("cdn.modrinth.com/data/").nth(1)?;
    let id = rest.split('/').next()?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_string())
}

fn is_library_project(categories: &[String], title: &str, filename: &str) -> bool {
    const GAMEPLAY: &[&str] = &[
        "adventure", "magic", "technology", "worldgen", "mobs", "equipment",
        "food", "storage", "economy", "decoration", "transportation", "minigame",
        "optimization", "utility", "social", "cursed", "game-mechanics",
    ];
    if categories.iter().any(|c| c == "library") {
        let has_gameplay = categories.iter().any(|c| GAMEPLAY.contains(&c.as_str()));
        if !has_gameplay {
            return true;
        }
    }
    let low_t = title.to_ascii_lowercase();
    let low_f = filename.to_ascii_lowercase();
    let lib_markers = [
        "fabric api", "fabric-api", "architectury", "cloth config", "cloth-config",
        "geckolib", "curios", "balm", "puzzles lib", "puzzleslib", "moonlight lib",
        "resourceful lib", "resourceful config", "creativecore", "kotlin", "kotlinforforge",
        "yung's api", "yungsapi", "collective", "framework", "bookshelf", "placebo",
        "citadel", "patchouli", "iceberg", "prism", "lib", "core", "api",
    ];
    if categories.is_empty() {
        return lib_markers.iter().any(|m| low_t.contains(m) || low_f.contains(m));
    }
    false
}

fn clean_mod_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = base
        .strip_suffix(".jar.disabled")
        .or_else(|| base.strip_suffix(".jar"))
        .or_else(|| base.strip_suffix(".zip"))
        .unwrap_or(base);
    let mut parts: Vec<&str> = Vec::new();
    for seg in stem.split(['-', '_']) {
        let starts_ver = seg.starts_with('v') && seg[1..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
            || seg.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false);
        let loader_tag = matches!(seg.to_ascii_lowercase().as_str(), "fabric" | "forge" | "neoforge" | "quilt" | "mc" | "mod");
        if (!parts.is_empty()) && (starts_ver || loader_tag) {
            break;
        }
        parts.push(seg);
    }
    if parts.is_empty() { stem.to_string() } else { parts.join(" ") }
}

fn read_nested_jar_name_desc(bytes: &[u8]) -> Option<(String, Option<String>)> {
    let cur = std::io::Cursor::new(bytes);
    let mut za = zip::ZipArchive::new(cur).ok()?;
    if let Ok(mut entry) = za.by_name("fabric.mod.json") {
        let mut txt = String::new();
        if entry.read_to_string(&mut txt).is_ok() {
            if let Some(v) = crate::health::lenient_json(&txt) {
                let name = v["name"].as_str().or(v["id"].as_str()).unwrap_or("").trim().to_string();
                let desc = v["description"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                if !name.is_empty() {
                    return Some((name, desc));
                }
            }
        }
    }
    for toml_path in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Ok(mut entry) = za.by_name(toml_path) {
            let mut txt = String::new();
            if entry.read_to_string(&mut txt).is_ok() {
                let mut name = None;
                let mut desc = None;
                for line in txt.lines() {
                    let l = line.trim();
                    if let Some((k, v)) = l.split_once('=') {
                        let key = k.trim();
                        let val = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                        if key == "displayName" && !val.is_empty() && !val.contains("${") {
                            name = Some(val.to_string());
                        } else if key == "description" && !val.is_empty() && !val.contains("${") {
                            desc = Some(val.to_string());
                        }
                    }
                }
                if let Some(n) = name {
                    return Some((n, desc));
                }
            }
        }
    }
    None
}

struct LenientPackFile {
    path: String,
    project_id: Option<String>,
    size: u64,
}

struct LenientPackIndex {
    name: String,
    summary: String,
    mc: String,
    loader: String,
    loader_version: String,
    files: Vec<LenientPackFile>,
}

fn parse_index_lenient(text: &str) -> Result<LenientPackIndex, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("modrinth.index.json inválido: {e}"))?;
    let deps = v["dependencies"].as_object().cloned().unwrap_or_default();
    let mc = deps.get("minecraft").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let mut loader = String::new();
    let mut loader_version = String::new();
    for (k, label) in [
        ("neoforge", "neoforge"),
        ("fabric-loader", "fabric"),
        ("forge", "forge"),
        ("quilt-loader", "quilt"),
    ] {
        if let Some(val) = deps.get(k).and_then(|x| x.as_str()) {
            loader = label.to_string();
            loader_version = val.to_string();
            break;
        }
    }
    let mut files = Vec::new();
    for f in v["files"].as_array().cloned().unwrap_or_default() {
        let path = f["path"].as_str().unwrap_or("").to_string();
        if path.is_empty() {
            continue;
        }
        let pid = f["downloads"]
            .as_array()
            .and_then(|a| a.iter().filter_map(|u| u.as_str()).find_map(extract_modrinth_project_id_from_url));
        files.push(LenientPackFile {
            path,
            project_id: pid,
            size: f["fileSize"].as_u64().unwrap_or(0),
        });
    }
    Ok(LenientPackIndex {
        name: v["name"].as_str().unwrap_or("Modpack").to_string(),
        summary: v["summary"].as_str().unwrap_or("").to_string(),
        mc,
        loader,
        loader_version,
        files,
    })
}

/// Inspect a `.mrpack` archive, resolving Modrinth project names/descriptions and scanning overrides.
pub fn inspect_mrpack_archive(pack: &Path, mut preview: ModpackPreview, progress: &dyn Fn(String)) -> Result<(Value, ModpackPreview), String> {
    let index = parse_index_lenient(&read_index(pack)?)?;
    if preview.title.is_empty() {
        preview.title = index.name.clone();
    }
    if preview.description.is_empty() && !index.summary.is_empty() {
        preview.description = index.summary.clone();
    }
    if !index.mc.is_empty() {
        preview.mc_version = index.mc.clone();
    }
    if !index.loader.is_empty() {
        preview.loader = pretty_loader(&index.loader);
    }

    let pids: Vec<String> = index.files.iter().filter_map(|f| f.project_id.clone()).collect();
    if !pids.is_empty() {
        progress(format!("Consultando detalhes de {} arquivos do modpack…", pids.len()));
    }
    let project_map = fetch_projects_bulk(&pids);

    let mut total_bytes: u64 = 0;
    let mut main_mods: Vec<(u64, ModpackContentEntry, Vec<String>)> = Vec::new();
    let mut lib_mods: Vec<(u64, ModpackContentEntry)> = Vec::new();
    let mut shaders: Vec<ModpackContentEntry> = Vec::new();
    let mut resourcepacks: Vec<ModpackContentEntry> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    for f in &index.files {
        total_bytes += f.size;
        let path_low = f.path.replace('\\', "/").to_ascii_lowercase();
        let meta = f.project_id.as_ref().and_then(|id| project_map.get(id));
        let title = meta
            .and_then(|m| m["title"].as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| clean_mod_filename(&f.path));
        if !seen_names.insert(title.to_ascii_lowercase()) {
            continue;
        }
        let summary = meta
            .and_then(|m| m["description"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let categories: Vec<String> = meta
            .and_then(|m| m["categories"].as_array())
            .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let dl = meta.and_then(|m| m["downloads"].as_u64()).unwrap_or(0);
        let ptype = meta.and_then(|m| m["project_type"].as_str()).unwrap_or("");

        if path_low.starts_with("shaderpacks/") || ptype == "shader" {
            shaders.push(ModpackContentEntry { name: title, summary, kind: "shader".into() });
        } else if path_low.starts_with("resourcepacks/") || ptype == "resourcepack" {
            resourcepacks.push(ModpackContentEntry { name: title, summary, kind: "resourcepack".into() });
        } else if is_library_project(&categories, &title, &f.path) {
            lib_mods.push((dl, ModpackContentEntry { name: title, summary, kind: "library".into() }));
        } else {
            main_mods.push((dl, ModpackContentEntry { name: title, summary, kind: "mod".into() }, categories));
        }
    }

    // Also scan overrides/ and client-overrides/ for bundled mods, shaders, resource packs, quests, kubejs, datapacks, saves.
    let mut ftb_chapters = 0usize;
    let mut heracles_quests = 0usize;
    let mut better_questing = false;
    let mut kubejs_count = 0usize;
    let mut config_count = 0usize;
    let mut datapacks: Vec<String> = Vec::new();
    let mut worlds: Vec<String> = Vec::new();
    let mut override_seen_paths = HashSet::new();

    if let Ok(file) = std::fs::File::open(pack) {
        if let Ok(mut zip) = zip::ZipArchive::new(file) {
            for i in 0..zip.len() {
                let Ok(mut entry) = zip.by_index(i) else { continue };
                if entry.is_dir() {
                    continue;
                }
                let raw_name = entry.name().replace('\\', "/");
                let Some(rel) = raw_name.strip_prefix("overrides/").or_else(|| raw_name.strip_prefix("client-overrides/")) else {
                    continue;
                };
                if rel.is_empty() || !override_seen_paths.insert(rel.to_ascii_lowercase()) {
                    continue;
                }
                let rel_low = rel.to_ascii_lowercase();
                if rel_low.starts_with("mods/") && rel_low.ends_with(".jar") {
                    let mut name = clean_mod_filename(rel);
                    let mut desc = String::new();
                    if entry.size() <= 8 * 1024 * 1024 {
                        let mut buf = Vec::new();
                        if entry.read_to_end(&mut buf).is_ok() {
                            if let Some((jn, jd)) = read_nested_jar_name_desc(&buf) {
                                name = jn;
                                desc = jd.unwrap_or_default();
                            }
                        }
                    }
                    if seen_names.insert(name.to_ascii_lowercase()) {
                        main_mods.push((0, ModpackContentEntry { name, summary: desc, kind: "mod".into() }, vec![]));
                    }
                } else if rel_low.starts_with("shaderpacks/") && (rel_low.ends_with(".zip") || !rel_low.ends_with(".txt")) {
                    let fname = rel.strip_prefix("shaderpacks/").unwrap_or(rel).split('/').next().unwrap_or("");
                    let name = clean_mod_filename(fname);
                    if !name.is_empty() && seen_names.insert(name.to_ascii_lowercase()) {
                        shaders.push(ModpackContentEntry { name, summary: "Incluído no modpack".into(), kind: "shader".into() });
                    }
                } else if rel_low.starts_with("resourcepacks/") && rel_low.ends_with(".zip") {
                    let fname = rel.strip_prefix("resourcepacks/").unwrap_or(rel).split('/').next().unwrap_or("");
                    let name = clean_mod_filename(fname);
                    if !name.is_empty() && seen_names.insert(name.to_ascii_lowercase()) {
                        resourcepacks.push(ModpackContentEntry { name, summary: "Incluído no modpack".into(), kind: "resourcepack".into() });
                    }
                } else if rel_low.starts_with("config/ftbquests/quests/chapters/") && rel_low.ends_with(".snbt") {
                    ftb_chapters += 1;
                } else if rel_low.starts_with("config/heracles/quests/") && rel_low.ends_with(".json") {
                    heracles_quests += 1;
                } else if rel_low.starts_with("config/betterquesting/") {
                    better_questing = true;
                } else if rel_low.starts_with("kubejs/") {
                    kubejs_count += 1;
                } else if rel_low.starts_with("config/") {
                    config_count += 1;
                } else if rel_low.starts_with("datapacks/") {
                    if let Some(dp) = rel.strip_prefix("datapacks/").and_then(|s| s.split('/').next()) {
                        if !dp.is_empty() && !datapacks.contains(&dp.to_string()) {
                            datapacks.push(dp.to_string());
                        }
                    }
                } else if rel_low.starts_with("saves/") {
                    if let Some(w) = rel.strip_prefix("saves/").and_then(|s| s.split('/').next()) {
                        if !w.is_empty() && !worlds.contains(&w.to_string()) {
                            worlds.push(w.to_string());
                        }
                    }
                }
            }
        }
    }

    main_mods.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    lib_mods.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    shaders.sort_by(|a, b| a.name.cmp(&b.name));
    resourcepacks.sort_by(|a, b| a.name.cmp(&b.name));

    let quests_info = if ftb_chapters > 0 {
        format!("FTB Quests ({ftb_chapters} capítulo(s))")
    } else if heracles_quests > 0 {
        format!("Odyssey / Heracles Quests ({heracles_quests} missão(ões))")
    } else if better_questing {
        "Better Questing".to_string()
    } else {
        String::new()
    };

    preview.total_files = index.files.len();
    preview.total_mb = (total_bytes as f64 / 1048576.0).round() as u64;
    preview.mods_count = main_mods.len();
    preview.libraries_count = lib_mods.len();
    preview.shaders_count = shaders.len();
    preview.resourcepacks_count = resourcepacks.len();
    preview.quests_info = quests_info.clone();

    let mut all_contents = Vec::with_capacity(main_mods.len() + lib_mods.len() + shaders.len() + resourcepacks.len());
    for (_, m, _) in &main_mods {
        all_contents.push(m.clone());
    }
    for s in &shaders {
        all_contents.push(s.clone());
    }
    for r in &resourcepacks {
        all_contents.push(r.clone());
    }
    if !quests_info.is_empty() {
        all_contents.push(ModpackContentEntry {
            name: quests_info.clone(),
            summary: "Livro de missões incluído no modpack".into(),
            kind: "quest".into(),
        });
    }
    for (_, l) in &lib_mods {
        all_contents.push(l.clone());
    }
    preview.contents = all_contents;

    let main_mods_json: Vec<Value> = main_mods
        .iter()
        .take(90)
        .map(|(_, m, cats)| json!({"name": m.name, "summary": m.summary, "categories": cats}))
        .collect();
    let lib_names_json: Vec<String> = lib_mods.iter().take(40).map(|(_, l)| l.name.clone()).collect();
    let shaders_json: Vec<Value> = shaders.iter().map(|s| json!({"name": s.name, "summary": s.summary})).collect();
    let resourcepacks_json: Vec<Value> = resourcepacks.iter().map(|r| json!({"name": r.name, "summary": r.summary})).collect();
    let photo_captions: Vec<Value> = preview
        .photos
        .iter()
        .map(|p| json!({"title": p.title, "description": p.description}))
        .collect();

    let out = json!({
        "success": true,
        "title": preview.title,
        "slug": preview.slug,
        "source": preview.source,
        "description": preview.description,
        "mcVersion": index.mc,
        "loader": index.loader,
        "loaderVersion": index.loader_version,
        "downloads": preview.downloads,
        "totalFiles": index.files.len(),
        "totalMb": preview.total_mb,
        "photoCount": preview.photos.len(),
        "photoCaptions": photo_captions,
        "mainModsCount": main_mods.len(),
        "mainMods": main_mods_json,
        "libraryCount": lib_mods.len(),
        "libraryNames": lib_names_json,
        "shaders": shaders_json,
        "resourcepacks": resourcepacks_json,
        "quests": quests_info,
        "extras": {
            "configsCount": config_count,
            "kubejsScriptsCount": kubejs_count,
            "datapacks": datapacks,
            "includedWorlds": worlds,
        },
        "note": "Photos and an interactive contents card have already been shown in the chat UI. Summarize what the modpack has in plain words grouped by theme.",
    });
    Ok((out, preview))
}

/// Inspect a Modrinth modpack by slug, project id, or name: loads its gallery photos + full `.mrpack` contents.
pub fn inspect_modpack(slug_or_name: &str, mc_version: Option<&str>, progress: &dyn Fn(String)) -> Result<(Value, ModpackPreview), String> {
    progress(format!("Buscando fotos e informações de \"{}\"…", slug_or_name.trim()));
    let project = resolve_modpack_project(slug_or_name)?;
    let mut preview = preview_from_project_json(&project);
    let id = project["id"].as_str().unwrap_or(&preview.slug).to_string();

    let pack_ram_hint = project["body"].as_str().and_then(minecraft::parse_recommended_ram_hint);
    let pack_path = fetch_modpack_latest(&id, mc_version)
        .or_else(|_| fetch_modpack_latest(&id, None));
    match pack_path {
        Ok(pack) => {
            let (mut val, preview) = inspect_mrpack_archive(&pack, preview, progress)?;
            if let Some(gb) = pack_ram_hint {
                val["packRecommendedRamGb"] = json!(gb);
            }
            Ok((val, preview))
        }
        Err(_) => {
            // Project page has no downloadable .mrpack yet; still show its photos and description!
            let body_summary: String = project["body"].as_str().unwrap_or("").chars().take(4000).collect();
            let photo_captions: Vec<Value> = preview
                .photos
                .iter()
                .map(|p| json!({"title": p.title, "description": p.description}))
                .collect();
            let out = json!({
                "success": true,
                "title": preview.title,
                "slug": preview.slug,
                "source": "Modrinth",
                "description": preview.description,
                "downloads": preview.downloads,
                "photoCount": preview.photos.len(),
                "photoCaptions": photo_captions,
                "body": body_summary,
                "note": "Photos and project details were shown in chat; no .mrpack file was available to list individual mods.",
            });
            if preview.mc_version.is_empty() {
                preview.mc_version = mc_version.unwrap_or("").to_string();
            }
            Ok((out, preview))
        }
    }
}

/// Inspect a local `.mrpack` file on disk (for example an attached file in chat) and also look up
/// its Modrinth project page for gallery photos when published.
pub fn inspect_mrpack_file(pack_path: &Path, progress: &dyn Fn(String)) -> Result<(Value, ModpackPreview), String> {
    if !pack_path.is_file() {
        return Err(format!("Arquivo .mrpack não encontrado: {}", pack_path.display()));
    }
    let index = parse_index_lenient(&read_index(pack_path)?)?;
    let mut base = ModpackPreview {
        id: format!("mrpack:{}", pack_path.file_name().and_then(|n| n.to_str()).unwrap_or("pack")),
        title: index.name.clone(),
        source: ".mrpack".into(),
        description: index.summary.clone(),
        ..Default::default()
    };
    if let Ok(proj) = resolve_modpack_project(&index.name) {
        if proj["title"].as_str().map(|t| t.eq_ignore_ascii_case(&index.name) || t.to_ascii_lowercase().contains(&index.name.to_ascii_lowercase())).unwrap_or(false) {
            let remote = preview_from_project_json(&proj);
            base.slug = remote.slug;
            base.icon_url = remote.icon_url;
            base.photos = remote.photos;
            base.downloads = remote.downloads;
            base.page_url = remote.page_url;
            if base.description.is_empty() {
                base.description = remote.description;
            }
        }
    }
    inspect_mrpack_archive(pack_path, base, progress)
}

/// Inspect an already-installed local modpack folder (`game_dir`), resolving Modrinth descriptions
/// by SHA-1 and loading official Modrinth gallery photos if the profile links to a Modrinth project.
pub fn inspect_local_modpack(game_dir: &Path, progress: &dyn Fn(String)) -> Result<(Value, ModpackPreview), String> {
    if !game_dir.is_dir() {
        return Err(format!("Pasta do modpack não encontrada: {}", game_dir.display()));
    }
    let folder_name = game_dir.file_name().and_then(|n| n.to_str()).unwrap_or("Modpack").to_string();
    let mut preview = ModpackPreview {
        id: format!("local:{}", game_dir.to_string_lossy().to_ascii_lowercase()),
        title: folder_name.clone(),
        source: "Instalado".into(),
        ..Default::default()
    };

    // Check Modrinth App profile.json for linked project_id & pack metadata.
    let profile_json = game_dir.join("profile.json");
    if let Ok(txt) = std::fs::read_to_string(&profile_json) {
        if let Ok(v) = serde_json::from_str::<Value>(&txt) {
            if let Some(name) = v["name"].as_str().filter(|s| !s.trim().is_empty()) {
                preview.title = name.to_string();
            }
            if let Some(mc) = v["game_version"].as_str() {
                preview.mc_version = mc.to_string();
            }
            if let Some(ld) = v["loader"].as_str() {
                preview.loader = pretty_loader(ld);
            }
            if let Some(pid) = v["linked_data"]["project_id"].as_str() {
                if let Ok(proj) = http::get_json(&format!("{API}/project/{}", url_encode(pid))) {
                    let remote = preview_from_project_json(&proj);
                    preview.slug = remote.slug;
                    preview.description = remote.description;
                    preview.icon_url = remote.icon_url;
                    preview.photos = remote.photos;
                    preview.downloads = remote.downloads;
                    preview.page_url = remote.page_url;
                }
            }
        }
    }

    let mods_dir = game_dir.join("mods");
    let mut jar_files: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
    let mut hashes: Vec<String> = Vec::new();
    if mods_dir.is_dir() {
        progress("Lendo os mods da pasta instalada…".into());
        if let Ok(rd) = std::fs::read_dir(&mods_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                let fname = entry.file_name().to_string_lossy().to_string();
                let low = fname.to_ascii_lowercase();
                if !p.is_file() || (!low.ends_with(".jar") && !low.ends_with(".jar.disabled")) {
                    continue;
                }
                let mut local_name = None;
                let mut local_desc = None;
                if let Ok(bytes) = std::fs::read(&p) {
                    if bytes.len() <= 16 * 1024 * 1024 {
                        if let Some((jn, jd)) = read_nested_jar_name_desc(&bytes) {
                            local_name = Some(jn);
                            local_desc = jd;
                        }
                    }
                }
                let sha1 = sha1_file(&p).unwrap_or_default();
                if !sha1.is_empty() {
                    hashes.push(sha1.clone());
                }
                jar_files.push((fname, sha1, local_name, local_desc));
            }
        }
    }

    let mut hash_to_pid: HashMap<String, String> = HashMap::new();
    for chunk in hashes.chunks(100) {
        if let Ok(resp) = http::agent(30)
            .post(&format!("{API}/version_files"))
            .set("Accept", "application/json")
            .send_json(json!({"hashes": chunk, "algorithm": "sha1"}))
        {
            if let Ok(Value::Object(obj)) = resp.into_json::<Value>() {
                for (h, ver) in obj {
                    if let Some(pid) = ver["project_id"].as_str() {
                        hash_to_pid.insert(h, pid.to_string());
                    }
                }
            }
        }
    }
    let pids: Vec<String> = hash_to_pid.values().cloned().collect();
    let project_map = fetch_projects_bulk(&pids);

    let mut main_mods: Vec<(u64, ModpackContentEntry, Vec<String>)> = Vec::new();
    let mut lib_mods: Vec<(u64, ModpackContentEntry)> = Vec::new();
    let mut seen = HashSet::new();
    for (fname, sha1, local_name, local_desc) in &jar_files {
        let proj = hash_to_pid.get(sha1).and_then(|pid| project_map.get(pid));
        let title = proj
            .and_then(|p| p["title"].as_str())
            .map(|s| s.trim().to_string())
            .or_else(|| local_name.clone())
            .unwrap_or_else(|| clean_mod_filename(fname));
        if !seen.insert(title.to_ascii_lowercase()) {
            continue;
        }
        let summary = proj
            .and_then(|p| p["description"].as_str())
            .map(|s| s.trim().to_string())
            .or_else(|| local_desc.clone())
            .unwrap_or_default();
        let cats: Vec<String> = proj
            .and_then(|p| p["categories"].as_array())
            .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let dl = proj.and_then(|p| p["downloads"].as_u64()).unwrap_or(0);
        if is_library_project(&cats, &title, fname) {
            lib_mods.push((dl, ModpackContentEntry { name: title, summary, kind: "library".into() }));
        } else {
            main_mods.push((dl, ModpackContentEntry { name: title, summary, kind: "mod".into() }, cats));
        }
    }

    let list_zips = |sub: &str, kind: &str| -> Vec<ModpackContentEntry> {
        let dir = game_dir.join(sub);
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.to_ascii_lowercase().ends_with(".zip") {
                    out.push(ModpackContentEntry {
                        name: clean_mod_filename(&n),
                        summary: String::new(),
                        kind: kind.into(),
                    });
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    };
    let shaders = list_zips("shaderpacks", "shader");
    let resourcepacks = list_zips("resourcepacks", "resourcepack");

    let ftb_dir = game_dir.join("config/ftbquests/quests/chapters");
    let heracles_dir = game_dir.join("config/heracles/quests");
    let quests_info = if ftb_dir.is_dir() {
        let n = std::fs::read_dir(&ftb_dir).map(|r| r.count()).unwrap_or(0);
        format!("FTB Quests ({n} capítulo(s))")
    } else if heracles_dir.is_dir() {
        "Odyssey / Heracles Quests".to_string()
    } else {
        String::new()
    };

    main_mods.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    lib_mods.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));

    preview.total_files = jar_files.len() + shaders.len() + resourcepacks.len();
    preview.mods_count = main_mods.len();
    preview.libraries_count = lib_mods.len();
    preview.shaders_count = shaders.len();
    preview.resourcepacks_count = resourcepacks.len();
    preview.quests_info = quests_info.clone();
    let mut contents = Vec::new();
    for (_, m, _) in &main_mods {
        contents.push(m.clone());
    }
    contents.extend(shaders.clone());
    contents.extend(resourcepacks.clone());
    if !quests_info.is_empty() {
        contents.push(ModpackContentEntry { name: quests_info.clone(), summary: "Livro de missões instalado".into(), kind: "quest".into() });
    }
    for (_, l) in &lib_mods {
        contents.push(l.clone());
    }
    preview.contents = contents;

    let out = json!({
        "success": true,
        "title": preview.title,
        "source": "Instalado",
        "mcVersion": preview.mc_version,
        "loader": preview.loader,
        "photoCount": preview.photos.len(),
        "mainModsCount": main_mods.len(),
        "mainMods": main_mods.iter().take(90).map(|(_, m, c)| json!({"name": m.name, "summary": m.summary, "categories": c})).collect::<Vec<_>>(),
        "libraryCount": lib_mods.len(),
        "libraryNames": lib_mods.iter().take(40).map(|(_, l)| l.name.clone()).collect::<Vec<_>>(),
        "shaders": shaders.iter().map(|s| json!({"name": s.name})).collect::<Vec<_>>(),
        "resourcepacks": resourcepacks.iter().map(|r| json!({"name": r.name})).collect::<Vec<_>>(),
        "quests": quests_info,
    });
    Ok((out, preview))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_for_another_pack_and_second_copies_are_caught() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("pp-mr-fit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mods = root.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(root.join(".packpilot-pack.json"), r#"{"mcVersion":"1.20.1","loader":"fabric"}"#).unwrap();
        let vf = |loaders: &[&str], mcs: &[&str]| VersionFile {
            sha1: String::new(),
            url: String::new(),
            filename: String::new(),
            project_id: String::new(),
            loaders: loaders.iter().map(|s| s.to_string()).collect(),
            game_versions: mcs.iter().map(|s| s.to_string()).collect(),
            required: vec![],
        };
        assert!(mismatch_with_pack(&vf(&["fabric", "quilt"], &["1.20", "1.20.1"]), &mods).is_none());
        assert!(mismatch_with_pack(&vf(&["forge"], &["1.20.1"]), &mods).unwrap().contains("fabric"));
        assert!(mismatch_with_pack(&vf(&["fabric"], &["1.21.1"]), &mods).unwrap().contains("1.20.1"));
        // A folder Packpilot knows nothing about lets anything through.
        assert!(mismatch_with_pack(&vf(&["forge"], &["1.12.2"]), &root.join("x").join("mods")).is_none());

        let jar = |name: &str, id: &str| {
            let f = std::fs::File::create(mods.join(name)).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
            zw.write_all(json!({"schemaVersion": 1, "id": id, "version": "1"}).to_string().as_bytes()).unwrap();
            zw.finish().unwrap();
        };
        jar("sodium-old.jar", "sodium");
        jar("lithium.jar", "lithium");
        jar("sodium-new.jar", "sodium");
        let twins = same_mod_already_there(&mods, &mods.join("sodium-new.jar"));
        assert_eq!(twins, vec![("sodium-old.jar".to_string(), "sodium".to_string())]);
        assert!(same_mod_already_there(&mods, &mods.join("lithium.jar")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_gallery_and_markdown_images_skipping_badges() {
        let proj = json!({
            "gallery": [
                {"url": "https://cdn.modrinth.com/data/x/images/b.webp", "raw_url": "https://cdn.modrinth.com/data/x/images/b.png", "featured": false, "ordering": 2, "title": "Second"},
                {"url": "https://cdn.modrinth.com/data/x/images/a.webp", "raw_url": "https://cdn.modrinth.com/data/x/images/a.png", "featured": true, "ordering": 5, "title": "Featured"}
            ]
        });
        let photos = extract_gallery_photos(&proj);
        assert_eq!(photos.len(), 2);
        assert_eq!(photos[0].title, "Featured");
        assert_eq!(photos[1].title, "Second");

        let fallback_proj = json!({
            "gallery": [],
            "body": "![badge](https://img.shields.io/badge/mc-1.21-green)\n![Vista aérea](https://cdn.modrinth.com/data/x/images/sky.png)"
        });
        let fallback_photos = extract_gallery_photos(&fallback_proj);
        assert_eq!(fallback_photos.len(), 1);
        assert_eq!(fallback_photos[0].title, "Vista aérea");
        assert_eq!(fallback_photos[0].url, "https://cdn.modrinth.com/data/x/images/sky.png");
    }

    #[test]
    fn rc_import_prism_reimport_preserves_edited_configuration() {
        let temp = tempfile::tempdir().unwrap();
        let instances = temp.path().join("instances");
        std::fs::create_dir(&instances).unwrap();
        // Keep launcher mirroring inside the temporary fixture.
        std::fs::write(instances.join("launcher_profiles.json"), br#"{"profiles":{}}"#).unwrap();
        let env = Env::Prism { data_dir: temp.path().into(), instances_dir: instances.clone() };
        let pack = temp.path().join("fixture.mrpack");
        let index = json!({
            "formatVersion":1, "game":"minecraft", "name":"Packpilot RC Test",
            "dependencies":{"minecraft":"1.20.1","fabric-loader":"0.16.10"},
            "files":[]
        }).to_string();
        let bytes = crate::rc_stress::archive(&[
            ("modrinth.index.json", index.as_bytes()),
            ("overrides/config/local.toml", b"default"),
            ("client-overrides/config/local.toml", b"client"),
        ]);
        std::fs::write(&pack, bytes).unwrap();
        let run = || {
            let (v, _) = import_mrpack_with_preview(&env, &json!({"mrpack_path":pack,"confirmed":true}), &|_|{}).unwrap();
            assert_eq!(v["success"], true, "{v}");
            let gd = PathBuf::from(v["gameDir"].as_str().unwrap());
            assert!(gd.starts_with(&instances));
            assert!(gd.parent().unwrap().join("mmc-pack.json").exists());
            gd.join("config/local.toml")
        };
        let file = run();
        assert_eq!(std::fs::read(&file).unwrap(), b"client");
        std::fs::write(&file, b"edited").unwrap();
        assert_eq!(run(),file);
        assert_eq!(std::fs::read(file).unwrap(), b"edited");
    }

    #[test]
    fn inspects_mrpack_overrides_and_index_files() {
        let dir = std::env::temp_dir().join(format!("pp-mrpack-inspect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pack = dir.join("sample.mrpack");
        let f = std::fs::File::create(&pack).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        let idx = json!({
            "formatVersion": 1,
            "game": "minecraft",
            "name": "Sky Test Pack",
            "summary": "Ilhas no céu",
            "dependencies": {"minecraft": "1.21.1", "neoforge": "21.1.10"},
            "files": [
                {"path": "mods/create-aeroscapes-1.0.jar", "fileSize": 2_097_152, "hashes": {"sha1": "0".repeat(40), "sha512": "0".repeat(128)}, "downloads": []},
                {"path": "mods/fabric-api-0.100.jar", "fileSize": 1_048_576, "hashes": {"sha1": "1".repeat(40), "sha512": "1".repeat(128)}, "downloads": []},
                {"path": "shaderpacks/ComplementaryUnbound_r5.zip", "fileSize": 524_288, "hashes": {"sha1": "2".repeat(40), "sha512": "2".repeat(128)}, "downloads": []}
            ]
        });
        zw.start_file("modrinth.index.json", opts).unwrap();
        std::io::Write::write_all(&mut zw, idx.to_string().as_bytes()).unwrap();
        zw.start_file("overrides/config/ftbquests/quests/chapters/start.snbt", opts).unwrap();
        std::io::Write::write_all(&mut zw, b"{}").unwrap();
        zw.start_file("overrides/resourcepacks/Faithful.zip", opts).unwrap();
        std::io::Write::write_all(&mut zw, b"zip").unwrap();
        zw.finish().unwrap();

        let (val, preview) = inspect_mrpack_archive(&pack, ModpackPreview::default(), &|_| {}).unwrap();
        assert_eq!(preview.title, "Sky Test Pack");
        assert_eq!(preview.mc_version, "1.21.1");
        assert_eq!(preview.loader, "NeoForge");
        assert_eq!(preview.mods_count, 1);
        assert_eq!(preview.libraries_count, 1);
        assert_eq!(preview.shaders_count, 1);
        assert_eq!(preview.resourcepacks_count, 1);
        assert!(preview.quests_info.contains("FTB Quests"));
        assert_eq!(val["mainModsCount"].as_u64(), Some(1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
