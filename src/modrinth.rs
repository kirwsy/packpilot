//! Modrinth: search, versions, project details, downloads and .mrpack modpacks.

use crate::http::{self, url_encode};
use crate::minecraft::{self, Env};
use serde_json::{json, Value};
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
            json!({
                "slug": h["slug"], "title": h["title"], "description": h["description"],
                "downloads": h["downloads"], "projectId": h["project_id"], "latestVersion": h["latest_version"],
                "clientSide": h["client_side"], "categories": h["categories"],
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

pub fn details(args: &Value) -> Result<Value, String> {
    let slug = args["slug"].as_str().unwrap_or("").trim().to_string();
    let v = match http::get_json(&format!("{API}/project/{}", url_encode(&slug))) {
        Ok(v) => v,
        Err(e) if e.status == 404 => return Err(not_found_message(&slug)),
        Err(e) => return Err(format!("Modrinth project fetch failed: {e}")),
    };
    let body = v["body"].as_str().unwrap_or("");
    let body: String = body.chars().take(6000).collect();
    let gv = v["game_versions"].as_array().cloned().unwrap_or_default();
    let recent: Vec<Value> = gv.iter().rev().take(25).cloned().collect();
    Ok(json!({
        "slug": v["slug"], "title": v["title"], "projectType": v["project_type"], "description": v["description"],
        "loaders": v["loaders"], "recentGameVersions": recent, "clientSide": v["client_side"], "serverSide": v["server_side"],
        "downloads": v["downloads"], "body": body,
    }))
}

struct VersionFile {
    url: String,
    filename: String,
    project_id: String,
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
    Ok(VersionFile { url, filename: file["filename"].as_str().unwrap_or("").to_string(), project_id: v["project_id"].as_str().unwrap_or("").to_string() })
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
    if dest_dir.trim().is_empty() {
        return Err("destination folder is required (a profile's modsDir / shaderpacksDir / resourcepacksDir).".into());
    }
    let file = resolve_version_file(version_id)?;
    let name = clean_filename(&file.filename).ok_or("Could not get a safe file name for that download.")?;
    if !name.to_lowercase().ends_with(expect_ext) {
        return Err(format!("That version's file is {name}, not a {expect_ext} — it is probably the wrong kind of project for this tool."));
    }
    let path = Path::new(dest_dir).join(&name);
    let bytes = http::download_to(&file.url, &path)?;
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

fn read_index(pack: &Path) -> Result<String, String> {
    let f = std::fs::File::open(pack).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("The pack file is not a valid archive: {e}"))?;
    let mut entry = zip.by_name("modrinth.index.json").map_err(|_| "The archive has no modrinth.index.json — not a Modrinth modpack.".to_string())?;
    let mut text = String::new();
    entry.read_to_string(&mut text).map_err(|e| e.to_string())?;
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
            let Ok(mut entry) = zip.by_index(i) else { continue };
            let name = entry.name().replace('\\', "/");
            let Some(rel) = name.strip_prefix(prefix) else { continue };
            if rel.is_empty() || entry.is_dir() || escapes(rel) {
                continue;
            }
            let dest = dir.join(rel);
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() && std::fs::write(&dest, buf).is_ok() {
                written += 1;
            }
        }
    }
    Ok(json!({
        "name": index.name, "mcVersion": index.mc, "loader": index.loader, "loaderVersion": index.loader_version,
        "filesInstalled": count - failed.len(), "failedFiles": failed, "overrideFilesWritten": written,
    }))
}

pub fn import_mrpack(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    let version_id = args["version_id"].as_str().unwrap_or("").to_string();
    let confirmed = args["confirmed"].as_bool().unwrap_or(false);
    progress("Baixando o modpack…".into());
    let (pack, _project) = fetch_pack(&version_id)?;
    let index = match parse_index(&read_index(&pack)?) {
        Ok(i) => i,
        Err((code, msg)) => return Ok(json!({"success": false, "reasonCode": code, "error": msg})),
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
        return Ok(json!({
            "success": true, "survey": true, "name": index.name, "mcVersion": index.mc, "loader": index.loader,
            "loaderVersion": index.loader_version, "fileCount": index.files.len(), "totalBytes": total,
            "totalMb": (total as f64 / 1048576.0).round(), "hasOverrides": has_overrides,
            "canInstallHere": supported,
            "next": if supported { "Tell the user the size and ask; call again with confirmed:true only after they say yes." } else { "This loader isn't supported automatically here." },
        }));
    }
    if !supported {
        return Ok(json!({"success": false, "reasonCode": "loader_not_supported_here", "error": format!("This pack uses {}, which this app can't set up automatically.", index.loader)}));
    }
    let installed = match index.loader.as_str() {
        "fabric" => {
            progress(format!("Instalando o Fabric {} para o pack…", index.mc));
            minecraft::install_fabric(env, &index.mc, Some(&index.name), Some(&index.loader_version))
        }
        "forge" | "neoforge" => minecraft::install_forge_or_neoforge(env, &index.loader, &index.mc, Some(&index.name), progress),
        _ => unreachable!(),
    };
    if installed["success"].as_bool() != Some(true) {
        return Ok(installed);
    }
    let game_dir = PathBuf::from(installed["gameDir"].as_str().unwrap_or(""));
    let mut failed = vec![];
    let count = index.files.len();
    for (i, f) in index.files.iter().enumerate() {
        let dest = game_dir.join(f.path.replace('\\', "/"));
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
    let file = std::fs::File::open(&pack).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for prefix in ["overrides/", "client-overrides/"] {
        for i in 0..zip.len() {
            let mut entry = match zip.by_index(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let name = entry.name().replace('\\', "/");
            let Some(rel) = name.strip_prefix(prefix) else { continue };
            if rel.is_empty() || entry.is_dir() || escapes(rel) {
                continue;
            }
            let dest = game_dir.join(rel);
            // Re-imports never overwrite configs the user may have edited (client-overrides win over overrides on a first import).
            if dest.exists() && prefix == "overrides/" {
                continue;
            }
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() && std::fs::write(&dest, buf).is_ok() {
                written += 1;
            }
        }
    }
    Ok(json!({
        "success": failed.is_empty(),
        "name": index.name, "mcVersion": index.mc, "loader": "fabric",
        "gameDir": installed["gameDir"], "modsDir": installed["modsDir"], "launcher": installed["launcher"],
        "filesInstalled": count - failed.len(), "failedFiles": failed, "overrideFilesWritten": written,
        "nextStep": installed["nextStep"],
    }))
}
