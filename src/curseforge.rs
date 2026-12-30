//! Keyless CurseForge integration (search, versions, mod/shader/texture downloads, modpack preview,
//! and complete CurseForge `.zip` modpack installer) — requires ZERO CurseForge API key!
//!
//! Uses open public catalogues (`romanbearman.com` + `api.cfwidget.com`) together with CurseForge's
//! public file CDN (`mediafilez.forgecdn.net` / `edge.forgecdn.net`), running `security::scan_jar`
//! on every downloaded `.jar` and deleting any critical malware match immediately.

use crate::calendar;
use crate::http::{self, url_encode};
use crate::minecraft::{self, Env};
use crate::security::{self, RiskLevel};
use crate::storage::{ModpackContentEntry, ModpackPhoto, ModpackPreview};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const CFWIDGET_BASE: &str = "https://api.cfwidget.com";
const BEARMAN_BASE: &str = "https://romanbearman.com";

/// Public CurseForge file CDN URLs for a `(file_id, filename)` pair (no API key needed).
pub fn cdn_urls(file_id: u64, filename: &str) -> [String; 2] {
    let hi = file_id / 1000;
    let lo = file_id % 1000;
    let enc = url_encode(filename);
    [
        format!("https://mediafilez.forgecdn.net/files/{hi}/{lo}/{enc}"),
        format!("https://edge.forgecdn.net/files/{hi}/{lo}/{enc}"),
    ]
}

fn cfwidget_section(project_type: &str) -> &'static str {
    match project_type.trim().to_ascii_lowercase().as_str() {
        "modpack" | "modpacks" => "modpacks",
        "shader" | "shaders" => "shaders",
        "resourcepack" | "resourcepacks" | "texture" | "texture-packs" => "texture-packs",
        _ => "mc-mods",
    }
}

fn bearman_type_matches(kind_id: &str, kind: &str, wanted: &str) -> bool {
    let w = wanted.trim().to_ascii_lowercase();
    if w.is_empty() || w == "all" {
        return true;
    }
    let k = if !kind_id.is_empty() { kind_id.to_ascii_lowercase() } else { kind.to_ascii_lowercase() };
    match w.as_str() {
        "modpack" | "modpacks" => k.contains("modpack"),
        "shader" | "shaders" => k.contains("shader"),
        "resourcepack" | "resourcepacks" | "texture" => k.contains("resource") || k.contains("texture"),
        _ => k == "mod" || k.is_empty(),
    }
}

fn norm_loader(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "neoforge" => "neoforge".into(),
        "forge" => "forge".into(),
        "fabric" => "fabric".into(),
        "quilt" => "quilt".into(),
        other => other.to_string(),
    }
}

/// Extract a numeric CurseForge project ID from `"466901"`, `"cf:466901"`, or a Bearman project's IDs.
pub fn parse_cf_id(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if let Ok(n) = trimmed.parse::<u64>() {
        return (n > 0).then_some(n);
    }
    if let Some(rest) = trimmed.strip_prefix("cf:") {
        if let Ok(n) = rest.trim().parse::<u64>() {
            return (n > 0).then_some(n);
        }
    }
    None
}

fn cf_id_from_project(p: &Value) -> Option<u64> {
    if let Some(id) = p["id"].as_str().and_then(parse_cf_id) {
        return Some(id);
    }
    if let Some(alts) = p["alternateProjectIds"].as_array() {
        for a in alts {
            if let Some(id) = a.as_str().and_then(parse_cf_id) {
                return Some(id);
            }
        }
    }
    None
}

fn modrinth_id_from_project(p: &Value) -> Option<String> {
    if let Some(rest) = p["id"].as_str().and_then(|s| s.strip_prefix("mr:")).filter(|s| !s.is_empty()) {
        return Some(rest.to_string());
    }
    if let Some(alts) = p["alternateProjectIds"].as_array() {
        for a in alts {
            if let Some(rest) = a.as_str().and_then(|s| s.strip_prefix("mr:")).filter(|s| !s.is_empty()) {
                return Some(rest.to_string());
            }
        }
    }
    if p["mirror"]["verified"].as_bool() == Some(true) {
        if let Some(slug) = p["mirror"]["slug"].as_str().filter(|s| !s.is_empty()) {
            return Some(slug.to_string());
        }
    }
    None
}

/// Fetch a CurseForge project JSON from CFWidget (`https://api.cfwidget.com/...`), retrying briefly on HTTP 202 queued responses.
fn cfwidget_get(path: &str) -> Result<Value, String> {
    let url = format!("{CFWIDGET_BASE}/{path}");
    for attempt in 0..3 {
        let resp = http::agent(25)
            .get(&url)
            .set("Accept", "application/json")
            .call();
        match resp {
            Ok(r) => {
                let status = r.status();
                let v = r
                    .into_json::<Value>()
                    .map_err(|e| format!("Resposta inválida do CurseForge (CFWidget): {e}"))?;
                if status == 202 || v["error"].as_str() == Some("queued") {
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(1400));
                        continue;
                    }
                    return Err("O projeto ainda está sendo indexado no catálogo público do CurseForge. Tente novamente em alguns segundos.".into());
                }
                if let Some(err) = v["error"].as_str() {
                    return Err(format!("CurseForge: {err}"));
                }
                return Ok(v);
            }
            Err(e) => {
                let he = http::from_ureq(e);
                if (he.status == 202 || he.status == 429 || he.status >= 500) && attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(1200));
                    continue;
                }
                return Err(format!("Não consegui consultar o CurseForge agora ({he})."));
            }
        }
    }
    Err("Tempo esgotado ao consultar o CurseForge.".into())
}

fn bearman_get(path_and_query: &str) -> Result<Value, String> {
    let url = format!("{BEARMAN_BASE}{path_and_query}");
    http::get_json(&url).map_err(|e| format!("Não consegui consultar o catálogo do CurseForge ({e})."))
}

/// Infer loader names from CFWidget's `versions` strings (`["1.20.1", "Fabric"]`) and filename.
fn infer_loaders_from_file(versions: &[String], filename: &str) -> Vec<String> {
    let mut out = Vec::new();
    fn push_unique(out: &mut Vec<String>, l: &str) {
        if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(l)) {
            out.push(l.to_string());
        }
    }
    for v in versions {
        let low = v.trim().to_ascii_lowercase();
        if low == "neoforge" {
            push_unique(&mut out, "neoforge");
        } else if low == "forge" {
            push_unique(&mut out, "forge");
        } else if low == "fabric" {
            push_unique(&mut out, "fabric");
        } else if low == "quilt" {
            push_unique(&mut out, "quilt");
        }
    }
    if out.is_empty() {
        let low = filename.to_ascii_lowercase();
        if low.contains("neoforge") {
            push_unique(&mut out, "neoforge");
        }
        if low.contains("fabric") {
            push_unique(&mut out, "fabric");
        }
        if low.contains("quilt") {
            push_unique(&mut out, "quilt");
        }
        if low.contains("forge") && !low.contains("neoforge") {
            push_unique(&mut out, "forge");
        }
    }
    out
}

fn file_matches_mc(versions: &[String], filename: &str, wanted_mc: &str) -> bool {
    let mc = wanted_mc.trim();
    if mc.is_empty() {
        return true;
    }
    if versions.iter().any(|v| v.trim().eq_ignore_ascii_case(mc)) {
        return true;
    }
    // Check filename token match as fallback (e.g. "mc1.20.1" or "-1.20.1-")
    let low = filename.to_ascii_lowercase();
    let mc_l = mc.to_ascii_lowercase();
    if let Some(pos) = low.find(&mc_l) {
        let after = low[pos + mc_l.len()..].chars().next();
        if !after.map(|c| c.is_ascii_digit() || c == '.').unwrap_or(false) {
            return true;
        }
    }
    false
}

fn file_matches_loader(loaders: &[String], wanted_loader: &str) -> bool {
    let w = norm_loader(wanted_loader);
    if w.is_empty() {
        return true;
    }
    if loaders.is_empty() {
        // Modpacks, shaders, resourcepacks or legacy jars with no explicit loader tag.
        return true;
    }
    loaders.iter().any(|l| l.eq_ignore_ascii_case(&w))
}

fn download_from_cdn(file_id: u64, filename: &str, dest: &Path) -> Result<u64, String> {
    if filename.is_empty() || filename.contains(':') || filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err("Nome de arquivo inválido retornado pelo CurseForge.".into());
    }
    let urls = cdn_urls(file_id, filename);
    let mut last_err = String::new();
    for url in &urls {
        match http::download_to(url, dest) {
            Ok(bytes) if bytes > 0 => return Ok(bytes),
            Ok(_) => {
                let _ = std::fs::remove_file(dest);
                last_err = "arquivo vazio retornado pelo servidor".into();
            }
            Err(e) => {
                let _ = std::fs::remove_file(dest);
                last_err = e;
            }
        }
    }
    Err(last_err)
}

/// Search CurseForge for Minecraft mods, modpacks, shaders or resource packs WITHOUT any API key.
pub fn search(
    query: &str,
    mc_version: Option<&str>,
    loader: Option<&str>,
    project_type: &str,
    limit: u32,
) -> Result<Value, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Informe um termo para buscar no CurseForge.".into());
    }
    let max_hits = limit.clamp(1, 20) as usize;
    let wanted_mc = mc_version.map(str::trim).filter(|s| !s.is_empty());
    let wanted_loader = loader.map(norm_loader).filter(|s| !s.is_empty());
    let mut hits: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<u64> = HashSet::new();

    // Direct numeric ID lookup if the caller passed a CurseForge project ID.
    if let Some(id) = parse_cf_id(q) {
        if let Ok(cw) = cfwidget_get(&id.to_string()) {
            let title = cw["title"].as_str().unwrap_or("").to_string();
            if !title.is_empty() {
                let url = cw["urls"]["curseforge"].as_str().unwrap_or("").to_string();
                if !url.is_empty() && !url.contains(&format!("/{}/",cfwidget_section(project_type))) {
                    return Ok(json!({"source":"curseforge","keyless":true,"hits":[]}));
                }
                let slug = url.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
                let authors: Vec<String> = cw["members"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|m| m["username"].as_str().map(String::from)).collect())
                    .unwrap_or_default();
                let downloads = cw["downloads"]["total"].as_u64().unwrap_or(0);
                let created = cw["created_at"].as_str().unwrap_or("").chars().take(10).collect::<String>();
                let warnings = security::evaluate_curseforge_listing_risk(&title, &slug, &authors, downloads, &created);
                let risk = warnings.iter().map(|w| w.level).max().unwrap_or(RiskLevel::Safe);
                seen_ids.insert(id);
                hits.push(json!({
                    "modId": id,
                    "slug": slug,
                    "name": title,
                    "summary": cw["summary"].as_str().unwrap_or(""),
                    "authors": authors,
                    "downloads": downloads,
                    "dateCreated": created,
                    "iconUrl": cw["thumbnail"].as_str().unwrap_or(""),
                    "url": url,
                    "riskLevel": format!("{risk:?}").to_lowercase(),
                    "warnings": warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
                }));
            }
        }
    }

    // Main search via Bearman's live CurseForge + Modrinth index (keyless).
    if hits.len() < max_hits {
        if let Ok(raw) = bearman_get(&format!("/api/search?q={}&stage=live&limit=24&offset=0", url_encode(q))) {
            let projects = raw["projects"].as_array().cloned().unwrap_or_default();
            for p in projects {
                let Some(cf_id) = cf_id_from_project(&p) else { continue };
                if !seen_ids.insert(cf_id) {
                    continue;
                }
                let kind_id = p["kindId"].as_str().or_else(|| p["type"].as_str()).unwrap_or("");
                let kind = p["kind"].as_str().unwrap_or("");
                if !bearman_type_matches(kind_id, kind, project_type) {
                    continue;
                }
                let loaders: Vec<String> = p["loaders"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(norm_loader)).collect())
                    .unwrap_or_default();
                if let Some(ref wl) = wanted_loader {
                    if matches!(project_type,"mod"|"modpack") && !loaders.is_empty() && !loaders.iter().any(|l| l == wl) {
                        continue;
                    }
                }
                let game_versions: Vec<String> = p["gameVersions"]
                    .as_array()
                    .or_else(|| p["versions"].as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                if let Some(mc) = wanted_mc {
                    if !game_versions.is_empty() && !game_versions.iter().any(|v| v.eq_ignore_ascii_case(mc)) {
                        continue;
                    }
                }
                let name = p["title"].as_str().unwrap_or("").to_string();
                let slug = p["slug"].as_str().unwrap_or("").to_string();
                let author = p["author"].as_str().unwrap_or("").to_string();
                let authors = if author.is_empty() { vec![] } else { vec![author] };
                let downloads = p["downloads"].as_u64().unwrap_or(0);
                let created = p["published"].as_str().unwrap_or("").chars().take(10).collect::<String>();
                let warnings = security::evaluate_curseforge_listing_risk(&name, &slug, &authors, downloads, &created);
                let risk = warnings.iter().map(|w| w.level).max().unwrap_or(RiskLevel::Safe);
                let icon_raw = p["localIcon"].as_str().filter(|s| !s.is_empty()).or_else(|| p["icon"].as_str()).unwrap_or("");
                let icon_url = calendar::resolve_media_url(icon_raw).unwrap_or_default();

                hits.push(json!({
                    "modId": cf_id,
                    "slug": slug,
                    "name": name,
                    "summary": p["summary"].as_str().or_else(|| p["description"].as_str()).unwrap_or(""),
                    "authors": authors,
                    "downloads": downloads,
                    "dateCreated": created,
                    "loaders": loaders,
                    "gameVersions": game_versions.iter().take(12).cloned().collect::<Vec<_>>(),
                    "modrinthMirror": modrinth_id_from_project(&p),
                    "iconUrl": icon_url,
                    "url": p["url"].as_str().unwrap_or(""),
                    "riskLevel": format!("{risk:?}").to_lowercase(),
                    "warnings": warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
                }));
                if hits.len() >= max_hits {
                    break;
                }
            }
        }
    }

    // Slug fallback via CFWidget if search returned nothing (e.g. exact CurseForge slug).
    if hits.is_empty() {
        let slug_guess = q.to_ascii_lowercase().replace(' ', "-");
        let sec = cfwidget_section(project_type);
        if let Ok(cw) = cfwidget_get(&format!("minecraft/{sec}/{}", url_encode(&slug_guess))) {
            if let Some(id) = cw["id"].as_u64() {
                let title = cw["title"].as_str().unwrap_or("").to_string();
                let authors: Vec<String> = cw["members"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|m| m["username"].as_str().map(String::from)).collect())
                    .unwrap_or_default();
                let downloads = cw["downloads"]["total"].as_u64().unwrap_or(0);
                let created = cw["created_at"].as_str().unwrap_or("").chars().take(10).collect::<String>();
                let warnings = security::evaluate_curseforge_listing_risk(&title, &slug_guess, &authors, downloads, &created);
                let risk = warnings.iter().map(|w| w.level).max().unwrap_or(RiskLevel::Safe);
                hits.push(json!({
                    "modId": id,
                    "slug": slug_guess,
                    "name": title,
                    "summary": cw["summary"].as_str().unwrap_or(""),
                    "authors": authors,
                    "downloads": downloads,
                    "dateCreated": created,
                    "iconUrl": cw["thumbnail"].as_str().unwrap_or(""),
                    "url": cw["urls"]["curseforge"].as_str().unwrap_or(""),
                    "riskLevel": format!("{risk:?}").to_lowercase(),
                    "warnings": warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
                }));
            }
        }
    }

    Ok(json!({
        "source": "curseforge",
        "keyless": true,
        "hits": hits,
    }))
}

#[derive(Clone, Debug)]
struct CfFileEntry {
    id: u64,
    filename: String,
    display_name: String,
    release_type: String,
    date: String,
    size_bytes: u64,
    game_versions: Vec<String>,
    loaders: Vec<String>,
    url: String,
}

fn fetch_all_files(mod_id: u64) -> Result<(String, String, String, Vec<CfFileEntry>), String> {
    let mut title = String::new();
    let mut icon_url = String::new();
    let mut page_url = String::new();
    let mut by_id: HashMap<u64, CfFileEntry> = HashMap::new();

    // Primary: CFWidget has full file history (often hundreds/thousands of files with exact filenames & file IDs).
    if let Ok(cw) = cfwidget_get(&mod_id.to_string()) {
        title = cw["title"].as_str().unwrap_or("").to_string();
        icon_url = cw["thumbnail"].as_str().unwrap_or("").to_string();
        page_url = cw["urls"]["curseforge"].as_str().unwrap_or("").to_string();
        if let Some(arr) = cw["files"].as_array() {
            for f in arr {
                let Some(fid) = f["id"].as_u64() else { continue };
                let filename = f["name"].as_str().unwrap_or("").trim().to_string();
                if filename.is_empty() {
                    continue;
                }
                let display = f["display"].as_str().unwrap_or(&filename).trim().to_string();
                let versions: Vec<String> = f["versions"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
                    .unwrap_or_default();
                let loaders = infer_loaders_from_file(&versions, &filename);
                let game_versions: Vec<String> = versions
                    .into_iter()
                    .filter(|v| {
                        let l = v.to_ascii_lowercase();
                        !matches!(l.as_str(), "fabric" | "forge" | "neoforge" | "quilt" | "client" | "server")
                    })
                    .collect();
                by_id.insert(
                    fid,
                    CfFileEntry {
                        id: fid,
                        filename,
                        display_name: display,
                        release_type: f["type"].as_str().unwrap_or("release").to_ascii_lowercase(),
                        date: f["uploaded_at"].as_str().unwrap_or("").to_string(),
                        size_bytes: f["filesize"].as_u64().unwrap_or(0),
                        game_versions,
                        loaders,
                        url: f["url"].as_str().unwrap_or("").to_string(),
                    },
                );
            }
        }
    }

    // Supplement/fallback: Bearman `/api/versions` has explicit `loaders` arrays and recent releases.
    if let Ok(bv) = bearman_get(&format!("/api/versions?id={}", url_encode(&format!("cf:{mod_id}")))) {
        if let Some(arr) = bv["versions"].as_array() {
            for v in arr {
                let fid_opt = v["id"].as_u64().or_else(|| v["id"].as_str().and_then(|s| s.parse::<u64>().ok()));
                let Some(fid) = fid_opt else { continue };
                let loaders: Vec<String> = v["loaders"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(norm_loader)).filter(|s| !s.is_empty()).collect())
                    .unwrap_or_default();
                let gvs: Vec<String> = v["gameVersions"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
                    .unwrap_or_default();
                if let Some(existing) = by_id.get_mut(&fid) {
                    if !loaders.is_empty() {
                        existing.loaders = loaders;
                    }
                    if existing.game_versions.is_empty() && !gvs.is_empty() {
                        existing.game_versions = gvs;
                    }
                } else {
                    let filename = v["number"].as_str().unwrap_or("").trim().to_string();
                    if filename.is_empty() {
                        continue;
                    }
                    let display = v["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(&filename).trim().to_string();
                    let inferred = if loaders.is_empty() { infer_loaders_from_file(&gvs, &filename) } else { loaders };
                    by_id.insert(
                        fid,
                        CfFileEntry {
                            id: fid,
                            filename,
                            display_name: display,
                            release_type: v["channel"].as_str().unwrap_or("release").to_ascii_lowercase(),
                            date: v["date"].as_str().unwrap_or("").to_string(),
                            size_bytes: 0,
                            game_versions: gvs,
                            loaders: inferred,
                            url: v["url"].as_str().unwrap_or("").to_string(),
                        },
                    );
                }
            }
        }
    }

    if title.is_empty() {
        if let Ok(bp) = bearman_get(&format!("/api/project?id={}", url_encode(&format!("cf:{mod_id}")))) {
            let p = bp.get("project").unwrap_or(&bp);
            title = p["title"].as_str().unwrap_or("").to_string();
            if icon_url.is_empty() {
                let raw = p["localIcon"].as_str().filter(|s| !s.is_empty()).or_else(|| p["icon"].as_str()).unwrap_or("");
                icon_url = calendar::resolve_media_url(raw).unwrap_or_default();
            }
            if page_url.is_empty() {
                page_url = p["url"].as_str().unwrap_or("").to_string();
            }
        }
    }

    if by_id.is_empty() {
        return Err(format!("Não encontrei arquivos disponíveis para o projeto {mod_id} no CurseForge."));
    }
    let mut files: Vec<CfFileEntry> = by_id.into_values().collect();
    files.sort_by(|a, b| b.id.cmp(&a.id));
    Ok((title, icon_url, page_url, files))
}

/// List compatible files for a CurseForge project (`mod_id`) WITHOUT any API key.
pub fn get_files(
    mod_id: u64,
    mc_version: Option<&str>,
    loader: Option<&str>,
    limit: u32,
) -> Result<Value, String> {
    let (title, icon_url, page_url, all_files) = fetch_all_files(mod_id)?;
    let mc = mc_version.unwrap_or("").trim();
    let ld = loader.unwrap_or("").trim();
    let cap = limit.clamp(1, 20) as usize;

    let filtered: Vec<Value> = all_files
        .into_iter()
        .filter(|f| file_matches_mc(&f.game_versions, &f.filename, mc) && file_matches_loader(&f.loaders, ld))
        .take(cap)
        .map(|f| {
            json!({
                "fileId": f.id,
                "modId": mod_id,
                "filename": f.filename,
                "displayName": f.display_name,
                "releaseType": f.release_type,
                "fileDate": f.date,
                "sizeBytes": f.size_bytes,
                "gameVersions": f.game_versions,
                "loaders": f.loaders,
                "url": f.url,
            })
        })
        .collect();

    Ok(json!({
        "source": "curseforge",
        "keyless": true,
        "modId": mod_id,
        "title": title,
        "iconUrl": icon_url,
        "pageUrl": page_url,
        "files": filtered,
    }))
}

/// Download a specific CurseForge file into `target_dir` via CurseForge's public CDN (no API key),
/// running `security::scan_jar` on every `.jar` and deleting critical threats immediately.
pub fn download_file(
    mod_id: u64,
    file_id: u64,
    filename_hint: Option<&str>,
    target_dir: &Path,
) -> Result<Value, String> {
    let (title, _, page_url, files) = if let Some(hint) = filename_hint.map(str::trim).filter(|s| !s.is_empty()) {
        (String::new(), String::new(), String::new(), vec![CfFileEntry {
            id: file_id,
            filename: hint.to_string(),
            display_name: hint.to_string(),
            release_type: "release".into(),
            date: String::new(),
            size_bytes: 0,
            game_versions: vec![],
            loaders: vec![],
            url: String::new(),
        }])
    } else {
        fetch_all_files(mod_id)?
    };

    let entry = files
        .into_iter()
        .find(|f| f.id == file_id)
        .ok_or_else(|| format!("Arquivo {file_id} não encontrado no projeto {mod_id} do CurseForge."))?;

    let filename = entry.filename.trim();
    if filename.is_empty() || filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err("Nome de arquivo inválido retornado pelo CurseForge.".into());
    }
    let _ = std::fs::create_dir_all(target_dir);
    let dest = target_dir.join(filename);
    if dest.is_file() {
        return Ok(json!({
            "source": "curseforge",
            "keyless": true,
            "modId": mod_id,
            "fileId": file_id,
            "filename": filename,
            "path": dest.to_string_lossy(),
            "alreadyInstalled": true,
        }));
    }

    let bytes = download_from_cdn(file_id, filename, &dest).map_err(|e| {
        let link = if !entry.url.is_empty() {
            entry.url.clone()
        } else if !page_url.is_empty() {
            format!("{}/files/{file_id}", page_url.trim_end_matches('/'))
        } else {
            format!("https://www.curseforge.com/projects/{mod_id}/files/{file_id}")
        };
        format!(
            "Não consegui baixar \"{filename}\" diretamente do CurseForge ({e}). O autor pode ter desativado o download externo — abra {link} para baixar manualmente ou tente buscar a versão equivalente no Modrinth."
        )
    })?;

    let is_jar = filename.to_ascii_lowercase().ends_with(".jar");
    let mut security_level = "safe".to_string();
    let mut sha1 = String::new();
    let mut findings: Vec<String> = vec![];
    if is_jar {
        let sec = security::scan_jar(&dest);
        sha1 = sec.sha1;
        security_level = format!("{:?}", sec.level).to_lowercase();
        findings = sec.findings.iter().map(|f| f.message.clone()).collect();
        if sec.level == RiskLevel::Critical {
            let _ = std::fs::remove_file(&dest);
            return Err(format!(
                "DOWNLOAD BLOQUEADO POR SEGURANÇA (arquivo removido): \"{filename}\" apresentou sinais críticos de malware: {}",
                findings.join(" | ")
            ));
        }
    }

    Ok(json!({
        "source": "curseforge",
        "keyless": true,
        "modId": mod_id,
        "fileId": file_id,
        "title": title,
        "filename": filename,
        "path": dest.to_string_lossy(),
        "bytesWritten": bytes,
        "sha1": sha1,
        "securityLevel": security_level,
        "securityFindings": findings,
    }))
}

/// Find and install the best compatible CurseForge file for `(mod_id, mc_version, loader)` into `target_dir` WITHOUT any API key.
pub fn install_mod(
    mod_id: u64,
    mc_version: &str,
    loader: &str,
    target_dir: &Path,
    project_type: &str,
    explicit_file_id: Option<u64>,
    progress: &dyn Fn(String),
) -> Result<Value, String> {
    let (title, _, page_url, all_files) = fetch_all_files(mod_id)?;
    let chosen = if let Some(fid) = explicit_file_id {
        all_files
            .into_iter()
            .find(|f| f.id == fid)
            .ok_or_else(|| format!("Arquivo {fid} não encontrado para \"{title}\" no CurseForge."))?
    } else {
        let is_mod = project_type.trim().is_empty() || project_type.eq_ignore_ascii_case("mod");
        let matching: Vec<CfFileEntry> = all_files
            .into_iter()
            .filter(|f| {
                file_matches_mc(&f.game_versions, &f.filename, mc_version)
                    && (!is_mod || file_matches_loader(&f.loaders, loader))
            })
            .collect();
        matching
            .iter()
            .find(|f| f.release_type == "release")
            .or_else(|| matching.first())
            .cloned()
            .ok_or_else(|| {
                format!(
                    "\"{title}\" no CurseForge não tem arquivo compatível com Minecraft {mc_version}{}.",
                    if loader.is_empty() { String::new() } else { format!(" ({loader})") }
                )
            })?
    };

    progress(format!("Baixando {} do CurseForge (sem chave de API)…", chosen.filename));
    let mut res = download_file(mod_id, chosen.id, Some(&chosen.filename), target_dir)?;
    if let Some(obj) = res.as_object_mut() {
        obj.insert("name".into(), json!(if title.is_empty() { chosen.display_name } else { title }));
        obj.insert("pageUrl".into(), json!(page_url));
        obj.insert("loaders".into(), json!(chosen.loaders));
        obj.insert("gameVersions".into(), json!(chosen.game_versions));
    }
    Ok(res)
}

/// Inspect a CurseForge modpack (photos, gallery, description, versions, icon) WITHOUT any API key.
pub fn inspect_modpack(mod_id_or_slug: &str, mc_version: Option<&str>, progress: &dyn Fn(String)) -> Result<(Value, ModpackPreview), String> {
    progress("Consultando detalhes e fotos do modpack no CurseForge…".into());
    let mod_id = match parse_cf_id(mod_id_or_slug) {
        Some(id) => id,
        None => {
            let sr = search(mod_id_or_slug, mc_version, None, "modpack", 5)?;
            sr["hits"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|h| h["modId"].as_u64())
                .ok_or_else(|| format!("Não encontrei o modpack \"{mod_id_or_slug}\" no CurseForge."))?
        }
    };

    let mut preview = ModpackPreview {
        id: format!("curseforge:{mod_id}"),
        source: "CurseForge".into(),
        ..Default::default()
    };

    // Load rich details + gallery from Bearman
    if let Ok(bp) = bearman_get(&format!("/api/project?id={}", url_encode(&format!("cf:{mod_id}")))) {
        let p = bp.get("project").unwrap_or(&bp);
        preview.title = p["title"].as_str().unwrap_or("").trim().to_string();
        preview.slug = p["slug"].as_str().unwrap_or("").trim().to_string();
        preview.description = p["summary"]
            .as_str()
            .or_else(|| p["description"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        preview.downloads = p["downloads"].as_u64().unwrap_or(0);
        preview.page_url = p["url"].as_str().unwrap_or("").to_string();
        let raw_icon = p["localIcon"].as_str().filter(|s| !s.is_empty()).or_else(|| p["icon"].as_str()).unwrap_or("");
        preview.icon_url = calendar::resolve_media_url(raw_icon).unwrap_or_default();
        if let Some(arr) = p["loaders"].as_array() {
            if let Some(l) = arr.first().and_then(|x| x.as_str()) {
                preview.loader = l.to_string();
            }
        }
        if let Some(arr) = p["gameVersions"].as_array() {
            if let Some(v) = arr.first().and_then(|x| x.as_str()) {
                preview.mc_version = v.to_string();
            }
        }
        if let Some(gal) = p["gallery"].as_array() {
            for item in gal.iter().take(10) {
                let raw = item["localURL"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| item["url"].as_str())
                    .unwrap_or("");
                let Some(url) = calendar::resolve_media_url(raw) else { continue };
                preview.photos.push(ModpackPhoto {
                    url: url.clone(),
                    raw_url: url,
                    title: item["title"].as_str().unwrap_or("").trim().to_string(),
                    description: item["description"].as_str().unwrap_or("").trim().to_string(),
                });
            }
        }
    }

    // Supplement with CFWidget for latest version & download size
    let mut latest_file_id: Option<u64> = None;
    let mut latest_file_name = String::new();
    if let Ok((cw_title, cw_icon, cw_url, files)) = fetch_all_files(mod_id) {
        if preview.title.is_empty() {
            preview.title = cw_title;
        }
        if preview.icon_url.is_empty() {
            preview.icon_url = cw_icon;
        }
        if preview.page_url.is_empty() {
            preview.page_url = cw_url;
        }
        let mc_filter = mc_version.unwrap_or("").trim();
        let picked = files
            .iter()
            .find(|f| f.release_type == "release" && file_matches_mc(&f.game_versions, &f.filename, mc_filter))
            .or_else(|| files.iter().find(|f| file_matches_mc(&f.game_versions, &f.filename, mc_filter)))
            .or_else(|| files.first());
        if let Some(f) = picked {
            latest_file_id = Some(f.id);
            latest_file_name = f.filename.clone();
            preview.total_mb = f.size_bytes / 1_048_576;
            if let Some(v) = f.game_versions.first() {
                preview.mc_version = v.clone();
            }
            if let Some(l) = f.loaders.first() {
                preview.loader = l.clone();
            }
        }
    }

    if preview.title.is_empty() {
        return Err(format!("Não consegui carregar o modpack {mod_id} do CurseForge."));
    }

    // Add a clean summary entry so the card displays metadata even before downloading the 400 MB zip.
    if !latest_file_name.is_empty() {
        preview.contents.push(ModpackContentEntry {
            name: latest_file_name.clone(),
            summary: format!(
                "Pacote CurseForge ({} · {}) — pronto para instalar sem chave de API",
                if preview.mc_version.is_empty() { "MC".into() } else { format!("MC {}", preview.mc_version) },
                if preview.loader.is_empty() { "Auto".into() } else { preview.loader.clone() }
            ),
            kind: "mod".into(),
        });
    }

    let out = json!({
        "success": true,
        "source": "curseforge",
        "keyless": true,
        "modId": mod_id,
        "title": preview.title,
        "slug": preview.slug,
        "description": preview.description,
        "mcVersion": preview.mc_version,
        "loader": preview.loader,
        "downloads": preview.downloads,
        "sizeMb": preview.total_mb,
        "latestFileId": latest_file_id,
        "latestFileName": latest_file_name,
        "iconUrl": preview.icon_url,
        "pageUrl": preview.page_url,
        "photoCount": preview.photos.len(),
        "note": "Photos and an interactive modpack card have already been shown in chat. Summarize the pack in plain words and offer to install it with install_curseforge_modpack (no API key needed).",
    });
    Ok((out, preview))
}

/// Download & install a complete CurseForge modpack (by `mod_id`) into an isolated profile WITHOUT any API key.
/// With `confirmed: false`, returns the modpack summary (name, version, size, MC version, loader) without installing.
pub fn install_modpack(
    env: &Env,
    mod_id: u64,
    file_id: Option<u64>,
    mc_version: Option<&str>,
    confirmed: bool,
    shader_tier: Option<&str>,
    ram_gb: Option<u64>,
    progress: &dyn Fn(String),
) -> Result<Value, String> {
    progress("Consultando versões do modpack no CurseForge…".into());
    let (title, icon_url, page_url, files) = fetch_all_files(mod_id)?;
    let mc_filter = mc_version.unwrap_or("").trim();
    let chosen = if let Some(fid) = file_id {
        files
            .into_iter()
            .find(|f| f.id == fid)
            .ok_or_else(|| format!("Arquivo {fid} não encontrado para \"{title}\" no CurseForge."))?
    } else {
        let matching: Vec<CfFileEntry> = files
            .into_iter()
            .filter(|f| file_matches_mc(&f.game_versions, &f.filename, mc_filter))
            .collect();
        matching
            .iter()
            .find(|f| f.release_type == "release")
            .or_else(|| matching.first())
            .cloned()
            .ok_or_else(|| format!("O modpack \"{title}\" não tem arquivo para Minecraft {mc_filter} no CurseForge."))?
    };

    let pack_name = if title.is_empty() { chosen.display_name.clone() } else { title.clone() };
    let facts = json!({
        "needsConfirmation": !confirmed,
        "source": "curseforge",
        "keyless": true,
        "modId": mod_id,
        "fileId": chosen.id,
        "name": pack_name,
        "version": chosen.display_name,
        "fileName": chosen.filename,
        "sizeMb": chosen.size_bytes / 1_048_576,
        "gameVersions": chosen.game_versions,
        "loaders": chosen.loaders,
        "iconUrl": icon_url,
        "pageUrl": page_url,
    });
    if !confirmed {
        return Ok(facts);
    }

    let tmp_dir = std::env::temp_dir().join("packpilot-cf-modpacks");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let zip_path = tmp_dir.join(&chosen.filename);
    if !zip_path.is_file() {
        progress(format!("Baixando o pacote do modpack \"{pack_name}\" ({})…", chosen.filename));
        download_from_cdn(chosen.id, &chosen.filename, &zip_path).map_err(|e| {
            format!("Não consegui baixar o pacote do modpack \"{pack_name}\" do CurseForge ({e}).")
        })?;
    }

    let mut res = install_curseforge_zip(env, &zip_path, Some(&pack_name), (!icon_url.is_empty()).then_some(icon_url.as_str()), shader_tier, ram_gb, progress)?;
    if let Some(obj) = res.as_object_mut() {
        obj.insert("modId".into(), json!(mod_id));
        obj.insert("fileId".into(), json!(chosen.id));
        obj.insert("pageUrl".into(), json!(page_url));
    }
    Ok(res)
}

/// Import the exact file chosen in the catalog, without reselecting a release.
pub fn import_catalog_file(prefs:&minecraft::LauncherPrefs,launcher:&str,build:&crate::packs::Build,
    progress:&dyn Fn(String))->Result<Value,String>{
    let dir=std::env::temp_dir().join(format!("packpilot-catalog-{}-{}",std::process::id(),crate::storage::now_secs()));
    std::fs::create_dir(&dir).map_err(|e|e.to_string())?;
    progress(format!("Baixando {}…",build.file));
    let path=dir.join(&build.file);
    let result=build.fetch(&dir).and_then(|_|{
        let env=crate::modrinth::import_env(prefs,launcher);
        let result=install_curseforge_zip(&env,&path,None,None,None,None,progress)?;
        let failed=result["failedFiles"].as_array().map_or(0,Vec::len);
        if failed>0 || result["success"]!=true {
            return Err(format!("Instalação incompleta. {failed} arquivo(s) do CurseForge falharam. Confira o perfil antes de jogar."));
        }
        Ok(result)
    });
    let _=std::fs::remove_file(path);
    let _=std::fs::remove_dir(dir);
    result
}

pub fn install_curseforge_zip(
    env: &Env,
    zip_path: &Path,
    name_override: Option<&str>,
    icon_url_hint: Option<&str>,
    shader_tier: Option<&str>,
    ram_gb: Option<u64>,
    progress: &dyn Fn(String),
) -> Result<Value, String> {
    crate::security::require_safe_pack(zip_path)?;
    let manifest_val: Value = {
        let fh = std::fs::File::open(zip_path).map_err(|e| format!("Não consegui abrir o modpack .zip: {e}"))?;
        let mut za = zip::ZipArchive::new(fh).map_err(|e| format!("Arquivo .zip do CurseForge inválido: {e}"))?;
        let mut entry = za
            .by_name("manifest.json")
            .map_err(|_| "Este .zip não contém manifest.json de modpack do CurseForge.".to_string())?;
        let mut txt = String::new();
        entry.read_to_string(&mut txt).map_err(|e| format!("Erro ao ler manifest.json: {e}"))?;
        serde_json::from_str(&txt).map_err(|e| format!("manifest.json inválido: {e}"))?
    };

    let pack_name = name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| manifest_val["name"].as_str().map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or("Modpack CurseForge")
        .to_string();
    let mc_version = manifest_val["minecraft"]["version"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("manifest.json não informa a versão do Minecraft.")?
        .to_string();

    let loader_spec = manifest_val["minecraft"]["modLoaders"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["primary"].as_bool() == Some(true)).or_else(|| a.first()))
        .and_then(|x| x["id"].as_str())
        .unwrap_or("fabric");
    let (loader, loader_ver) = match loader_spec.split_once('-') {
        Some((l, v)) => (norm_loader(l), Some(v.trim().to_string()).filter(|s| !s.is_empty())),
        None => (norm_loader(loader_spec), None),
    };
    let overrides_prefix = manifest_val["overrides"]
        .as_str()
        .map(|s| s.trim().trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "overrides".into());

    let import = crate::backup::Import::new()?;
    let mods_dir = import.dir("mods")?;
    let rp_dir = import.dir("resourcepacks")?;
    let sp_dir = import.dir("shaderpacks")?;

    // 2. Extract overrides/ safely (protecting against zip-slip)
    progress("Extraindo configurações, missões e arquivos do modpack…".into());
    let mut override_count = 0usize;
    {
        let fh = std::fs::File::open(zip_path).map_err(|e| format!("Erro ao abrir .zip: {e}"))?;
        let mut za = zip::ZipArchive::new(fh).map_err(|e| format!("Erro ao ler .zip: {e}"))?;
        let prefix_slash = format!("{overrides_prefix}/");
        for i in 0..za.len() {
            let mut entry = za.by_index(i).map_err(|e| e.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let raw_name = entry.name().replace('\\', "/");
            let Some(rel) = raw_name.strip_prefix(&prefix_slash) else { continue };
            if rel.is_empty() || rel.contains("..") || rel.contains(':') || rel.starts_with('/') || entry.is_symlink() {
                continue;
            }
            let out_path = import.file(rel)?;
            crate::security::extract_override(&mut entry,&out_path)?;
            override_count += 1;
        }
    }

    // 3. Resolve & download every `{projectID, fileID}` from manifest.json in parallel (ZERO API key!)
    let cf_files: Vec<(u64, u64)> = manifest_val["files"].as_array()
        .ok_or("Manifesto sem lista de arquivos.")?.iter()
        .map(|item| match (item["projectID"].as_u64(), item["fileID"].as_u64()) {
            (Some(project), Some(file)) => Ok((project, file)),
            _ => Err("Entrada inválida no manifesto CurseForge."),
        }).collect::<Result<_, _>>()?;

    let total_cf = cf_files.len();
    let done = AtomicUsize::new(0);
    let ok_count = AtomicUsize::new(0);
    let failed: Mutex<Vec<Value>> = Mutex::new(Vec::new());
    let next = AtomicUsize::new(0);

    if total_cf > 0 {
        progress(format!("Baixando {total_cf} arquivos do modpack pelo CurseForge (sem chave de API)…"));
        let workers = 6usize.min(total_cf);
        let (ptx, prx) = std::sync::mpsc::channel::<String>();
        let (next_r, done_r, ok_r, failed_r, cf_r, mods_r, rp_r, sp_r) =
            (&next, &done, &ok_count, &failed, &cf_files, &mods_dir, &rp_dir, &sp_dir);
        std::thread::scope(|s| {
            for _ in 0..workers {
                let ptx_w = ptx.clone();
                s.spawn(move || loop {
                    let idx = next_r.fetch_add(1, Ordering::Relaxed);
                    if idx >= total_cf {
                        break;
                    }
                    let (pid, fid) = cf_r[idx];
                    let res = resolve_and_download_manifest_entry(pid, fid, mods_r, rp_r, sp_r);
                    match res {
                        Ok(()) => {
                            ok_r.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(err) => {
                            if let Ok(mut f) = failed_r.lock() {
                                f.push(json!({
                                    "projectId": pid,
                                    "fileId": fid,
                                    "error": err,
                                    "url": format!("https://www.curseforge.com/projects/{pid}/files/{fid}"),
                                }));
                            }
                        }
                    }
                    let n = done_r.fetch_add(1, Ordering::Relaxed) + 1;
                    if n % 12 == 0 || n == total_cf {
                        let _ = ptx_w.send(format!("Baixando mods do modpack: {n}/{total_cf}…"));
                    }
                });
            }
            drop(ptx);
            for msg in prx {
                progress(msg);
            }
        });
    }

    let failed_list = failed.into_inner().map_err(|_| "Falha ao validar downloads.")?;
    let installed_count = ok_count.load(Ordering::Relaxed);
    if !failed_list.is_empty() || installed_count != total_cf {
        return Err(format!("Importação cancelada. {installed_count}/{total_cf} arquivos baixados. Perfil preservado. {}",
            failed_list.first().and_then(|v| v["error"].as_str()).unwrap_or("")));
    }

    // 1. Create the isolated loader profile with exact pinned loader version!
    progress(format!("Preparando perfil {loader} {mc_version} para \"{pack_name}\"…"));
    let installed = match loader.as_str() {
        "fabric" | "quilt" => minecraft::install_fabric(env, &mc_version, Some(&pack_name), loader_ver.as_deref()),
        "neoforge" => minecraft::install_forge_or_neoforge(env, "neoforge", &mc_version, Some(&pack_name), loader_ver.as_deref(), progress),
        "forge" => minecraft::install_forge_or_neoforge(env, "forge", &mc_version, Some(&pack_name), loader_ver.as_deref(), progress),
        _ => minecraft::install_fabric(env, &mc_version, Some(&pack_name), loader_ver.as_deref()),
    };
    if installed["success"].as_bool() == Some(false) {
        let err = installed["error"].as_str().unwrap_or("Falha ao instalar o loader do modpack.").to_string();
        return Err(err);
    }
    let game_dir = PathBuf::from(installed["gameDir"].as_str().ok_or("Falha ao criar pasta do perfil.")?);
    progress("Aplicando o modpack verificado…".into());
    import.apply(&game_dir)?;

    let effective_lv = loader_ver
        .as_deref()
        .or_else(|| installed["loaderVersion"].as_str())
        .unwrap_or("");
    let resolved_icon = icon_url_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| lookup_pack_icon_url(&pack_name));
    minecraft::write_pack_meta_with_icon(&game_dir, &pack_name, &mc_version, &loader, effective_lv, resolved_icon.as_deref());
    if let Some(ref ico_u) = resolved_icon {
        let _ = download_pack_icon_to_dir(ico_u, &game_dir);
    }

    // 4. Complete any still-missing dependencies via keyless FTB/Modrinth completion
    let _ = crate::libfix::complete_pack(&game_dir, Some(&mc_version), Some(&loader), progress);

    // 5. Auto-allocate recommended RAM
    let tier = minecraft::ShaderRamTier::from_str_opt(shader_tier);
    let ram_plan = minecraft::recommend_profile_ram(env, &game_dir, None, tier, None);
    let ram_target = ram_gb.filter(|&g| (2..=64).contains(&g)).unwrap_or(ram_plan.recommended_gb);
    let ram_set = minecraft::set_profile_ram(env, &game_dir, ram_target).ok();
    let ram_allocated_gb = ram_set.as_ref().and_then(|v| v["newRamGb"].as_u64());

    Ok(json!({
        "success": true,
        "source": "curseforge",
        "keyless": true,
        "name": pack_name,
        "mcVersion": mc_version,
        "loader": loader,
        "gameDir": installed["gameDir"],
        "modsDir": installed["modsDir"],
        "launcher": installed["launcher"],
        "filesTotal": total_cf,
        "filesInstalled": installed_count,
        "failedFiles": failed_list,
        "overrideFilesWritten": override_count,
        "ramAllocatedGb": ram_allocated_gb,
        "ramRecommendation": ram_plan.to_json(),
        "nextStep": installed["nextStep"],
    }))
}

fn resolve_and_download_manifest_entry(
    project_id: u64,
    file_id: u64,
    mods_dir: &Path,
    rp_dir: &Path,
    sp_dir: &Path,
) -> Result<(), String> {
    // 1. Resolve exact filename & category via CFWidget (fallback Bearman)
    let mut filename: Option<String> = None;
    let mut project_type = String::new();
    if let Ok(cw) = cfwidget_get(&project_id.to_string()) {
        project_type = cw["type"].as_str().unwrap_or("").to_ascii_lowercase();
        if let Some(arr) = cw["files"].as_array() {
            if let Some(f) = arr.iter().find(|x| x["id"].as_u64() == Some(file_id)) {
                filename = f["name"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            }
        }
    }
    if filename.is_none() {
        if let Ok(bv) = bearman_get(&format!("/api/versions?id={}", url_encode(&format!("cf:{project_id}")))) {
            if let Some(arr) = bv["versions"].as_array() {
                if let Some(v) = arr.iter().find(|x| {
                    x["id"].as_u64() == Some(file_id)
                        || x["id"].as_str().and_then(|s| s.parse::<u64>().ok()) == Some(file_id)
                }) {
                    filename = v["number"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                }
            }
        }
    }
    let fname = filename.ok_or_else(|| format!("Arquivo {file_id} não listado no catálogo público do projeto {project_id}."))?;
    if !minecraft::safe_basename(&fname) || fname.contains(':') || fname.contains("..") {
        return Err("Nome de arquivo inválido.".into());
    }

    let dest_dir = if project_type.contains("shader") {
        sp_dir
    } else if project_type.contains("texture") || project_type.contains("resource") {
        rp_dir
    } else if fname.to_ascii_lowercase().ends_with(".zip") && !project_type.contains("mod") {
        rp_dir
    } else {
        mods_dir
    };

    let dest = dest_dir.join(&fname);
    if dest.is_file() {
        return Ok(());
    }
    download_from_cdn(file_id, &fname, &dest)?;
    if fname.to_ascii_lowercase().ends_with(".jar") {
        let sec = security::scan_jar(&dest);
        if sec.level == RiskLevel::Critical {
            let _ = std::fs::remove_file(&dest);
            return Err(format!("Bloqueado por segurança: {fname}"));
        }
    }
    Ok(())
}

/// Look up a modpack's icon URL from CurseForge/Bearman by display name (keyless, used for sidebar/Instalados icons).
pub fn lookup_pack_icon_url(name: &str) -> Option<String> {
    let clean = clean_pack_search_name(name);
    if clean.len() < 3 {
        return None;
    }
    let raw = bearman_get(&format!("/api/search?q={}&stage=live&limit=8&offset=0", url_encode(&clean))).ok()?;
    let projects = raw["projects"].as_array()?;
    let target_l = clean.to_ascii_lowercase();
    let best = projects
        .iter()
        .filter(|p| {
            let k = p["kindId"].as_str().or_else(|| p["type"].as_str()).unwrap_or("");
            k.eq_ignore_ascii_case("modpack") || p["kind"].as_str().unwrap_or("").eq_ignore_ascii_case("Modpack")
        })
        .max_by_key(|p| {
            let t = clean_pack_search_name(p["title"].as_str().unwrap_or("")).to_ascii_lowercase();
            let exact = if t == target_l { 1000 } else if t.contains(&target_l) || target_l.contains(&t) { 400 } else { 0 };
            let dl = p["downloads"].as_u64().unwrap_or(0).min(500_000) / 1000;
            exact + dl
        })
        .or_else(|| projects.first())?;
    let icon_raw = best["localIcon"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| best["icon"].as_str())
        .unwrap_or("");
    calendar::resolve_media_url(icon_raw)
}

/// Strip trademark symbols and extra punctuation so display names like `"Prominence™ II: Hasturian Era"` match cleanly.
pub fn clean_pack_search_name(raw: &str) -> String {
    let mut s = raw
        .replace('™', "")
        .replace('®', "")
        .replace('©', "")
        .replace('[', " ")
        .replace(']', " ")
        .replace('(', " ")
        .replace(')', " ");
    // Trim trailing version suffix like "1.20.1" if attached
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim().to_string()
}

/// Download a pack icon URL and save it as `.packpilot-icon.png` inside `game_dir` (96x96 PNG).
pub fn download_pack_icon_to_dir(url: &str, game_dir: &Path) -> Result<PathBuf, String> {
    let (w, h, rgba) = calendar::fetch_thumbnail(url, 96).ok_or("Não consegui baixar o ícone do modpack.")?;
    let dest = game_dir.join(".packpilot-icon.png");
    image::save_buffer(&dest, &rgba, w as u32, h as u32, image::ColorType::Rgba8)
        .map_err(|e| format!("Erro ao salvar ícone: {e}"))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_keyless_forgecdn_urls_and_parses_ids() {
        let urls = cdn_urls(9980592, "Prominence-II-Hasturian-Era-v4.1.11.zip");
        assert_eq!(urls[0], "https://mediafilez.forgecdn.net/files/9980/592/Prominence-II-Hasturian-Era-v4.1.11.zip");
        assert_eq!(urls[1], "https://edge.forgecdn.net/files/9980/592/Prominence-II-Hasturian-Era-v4.1.11.zip");

        let small_lo = cdn_urls(5000012, "mod 1.jar");
        assert_eq!(small_lo[0], "https://mediafilez.forgecdn.net/files/5000/12/mod%201.jar");

        assert_eq!(parse_cf_id("466901"), Some(466901));
        assert_eq!(parse_cf_id("cf:466901"), Some(466901));
        assert_eq!(parse_cf_id("mr:AANobbMI"), None);
    }

    #[test]
    fn infers_loaders_and_matches_mc_versions() {
        let loaders = infer_loaders_from_file(&["1.21.1".into(), "NeoForge".into()], "sodium-0.6.jar");
        assert_eq!(loaders, vec!["neoforge"]);

        let from_name = infer_loaders_from_file(&["1.20.1".into()], "waystones-fabric-1.20.1-14.1.jar");
        assert_eq!(from_name, vec!["fabric"]);

        assert!(file_matches_mc(&["1.20.1".into()], "x.jar", "1.20.1"));
        assert!(!file_matches_mc(&["1.20.1".into()], "x.jar", "1.20"));
        assert!(file_matches_mc(&[], "mod-1.21.1-neoforge.jar", "1.21.1"));
        assert!(!file_matches_mc(&[], "mod-1.21.1-neoforge.jar", "1.21"));
    }

    #[test]
    fn cleans_pack_names_for_icon_search() {
        assert_eq!(clean_pack_search_name("Prominence™ II: Hasturian Era"), "Prominence II: Hasturian Era");
        assert_eq!(clean_pack_search_name("All the Mods 10 [ATM10]"), "All the Mods 10 ATM10");
    }
}
