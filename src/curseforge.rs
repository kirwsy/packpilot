//! CurseForge API v1 client (search, file versions, and verified download with built-in malware scan).
//!
//! Requires the user's own free CurseForge API key (console.curseforge.com), stored locally in Settings.
//! Every downloaded `.jar` is scanned with `security::scan_jar` before being kept; critical threats are
//! deleted immediately so malicious copycat uploads cannot infect the user's Minecraft folder.

use crate::http::{self, HttpError};
use crate::security::{self, RiskLevel};
use crate::storage::{ModpackContentEntry, ModpackPhoto, ModpackPreview};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

pub const API_BASE: &str = "https://api.curseforge.com/v1";
/// Minecraft Java Edition gameId on CurseForge.
const MINECRAFT_GAME_ID: u32 = 432;
/// CurseForge classIds under Minecraft.
const CLASS_MODS: u32 = 6;
const CLASS_RESOURCEPACKS: u32 = 12;
const CLASS_MODPACKS: u32 = 4471;
const CLASS_SHADERS: u32 = 6552;

fn loader_type_id(loader: &str) -> Option<u32> {
    match loader.trim().to_ascii_lowercase().as_str() {
        "forge" => Some(1),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

fn class_id_for(project_type: &str) -> u32 {
    match project_type.trim().to_ascii_lowercase().as_str() {
        "shader" | "shaders" => CLASS_SHADERS,
        "resourcepack" | "resourcepacks" => CLASS_RESOURCEPACKS,
        "modpack" | "modpacks" => CLASS_MODPACKS,
        _ => CLASS_MODS,
    }
}

fn cf_get_json(api_key: &str, url: &str) -> Result<Value, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(
            "Chave da API do CurseForge não configurada. Abra Configurações → CurseForge, crie uma chave gratuita em console.curseforge.com e cole lá."
                .into(),
        );
    }
    let resp = http::agent(45)
        .get(url)
        .set("Accept", "application/json")
        .set("x-api-key", key)
        .call()
        .map_err(|e| {
            let he: HttpError = http::from_ureq(e);
            if he.status == 403 || he.status == 401 {
                "A chave da API do CurseForge foi recusada (HTTP 403). Confira se ela está correta em Configurações.".into()
            } else {
                format!("Erro no CurseForge: {he}")
            }
        })?;
    resp.into_json::<Value>().map_err(|e| format!("Resposta inválida do CurseForge: {e}"))
}

/// Search CurseForge for Minecraft mods, shaders, resource packs or modpacks, including safety
/// signals (download count, author, creation date, and impostor/clone warnings).
pub fn search(
    api_key: &str,
    query: &str,
    mc_version: Option<&str>,
    loader: Option<&str>,
    project_type: &str,
    limit: u32,
) -> Result<Value, String> {
    let class_id = class_id_for(project_type);
    let page_size = limit.clamp(1, 25);
    let mut url = format!(
        "{API_BASE}/mods/search?gameId={MINECRAFT_GAME_ID}&classId={class_id}&sortField=2&sortOrder=desc&pageSize={page_size}&searchFilter={}",
        http::url_encode(query.trim())
    );
    if let Some(v) = mc_version.filter(|s| !s.trim().is_empty()) {
        url.push_str(&format!("&gameVersion={}", http::url_encode(v.trim())));
    }
    if class_id == CLASS_MODS {
        if let Some(lid) = loader.and_then(loader_type_id) {
            url.push_str(&format!("&modLoaderType={lid}"));
        }
    }
    let v = cf_get_json(api_key, &url)?;
    let hits: Vec<Value> = v["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let name = m["name"].as_str().unwrap_or("").to_string();
            let slug = m["slug"].as_str().unwrap_or("").to_string();
            let downloads = m["downloadCount"].as_u64().unwrap_or(0);
            let created = m["dateCreated"].as_str().unwrap_or("").chars().take(10).collect::<String>();
            let authors: Vec<String> = m["authors"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let warnings = security::evaluate_curseforge_listing_risk(&name, &slug, &authors, downloads, &created);
            let risk = warnings.iter().map(|w| w.level).max().unwrap_or(RiskLevel::Safe);
            json!({
                "modId": m["id"],
                "slug": slug,
                "name": name,
                "summary": m["summary"].as_str().unwrap_or(""),
                "authors": authors,
                "downloads": downloads,
                "dateCreated": created,
                "allowModDistribution": m["allowModDistribution"].as_bool().unwrap_or(true),
                "url": m["links"]["websiteUrl"].as_str().unwrap_or(""),
                "safetyRisk": risk.as_str(),
                "safetyWarnings": warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "source": "curseforge", "hits": hits }))
}

/// List compatible files for a CurseForge project (`mod_id`), including dependencies and SHA-1 hashes.
pub fn get_files(
    api_key: &str,
    mod_id: u64,
    mc_version: Option<&str>,
    loader: Option<&str>,
    limit: u32,
) -> Result<Value, String> {
    let page_size = limit.clamp(1, 15);
    let mut url = format!("{API_BASE}/mods/{mod_id}/files?pageSize={page_size}");
    if let Some(v) = mc_version.filter(|s| !s.trim().is_empty()) {
        url.push_str(&format!("&gameVersion={}", http::url_encode(v.trim())));
    }
    if let Some(lid) = loader.and_then(loader_type_id) {
        url.push_str(&format!("&modLoaderType={lid}"));
    }
    let v = cf_get_json(api_key, &url)?;
    let files: Vec<Value> = v["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|f| {
            let sha1 = f["hashes"]
                .as_array()
                .and_then(|a| a.iter().find(|h| h["algo"].as_u64() == Some(1)))
                .and_then(|h| h["value"].as_str())
                .unwrap_or("");
            let required_deps: Vec<u64> = f["dependencies"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|d| d["relationType"].as_u64() == Some(3)) // RequiredDependency
                        .filter_map(|d| d["modId"].as_u64())
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "fileId": f["id"],
                "modId": mod_id,
                "filename": f["fileName"].as_str().unwrap_or(""),
                "displayName": f["displayName"].as_str().unwrap_or(""),
                "releaseType": match f["releaseType"].as_u64() { Some(1) => "release", Some(2) => "beta", _ => "alpha" },
                "fileDate": f["fileDate"].as_str().unwrap_or(""),
                "sizeBytes": f["fileLength"].as_u64().unwrap_or(0),
                "downloadAvailable": f["downloadUrl"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
                "sha1": sha1,
                "gameVersions": f["gameVersions"],
                "requiredDependencyModIds": required_deps,
            })
        })
        .collect();
    Ok(json!({ "source": "curseforge", "modId": mod_id, "files": files }))
}

/// Download a CurseForge file into `target_dir`, verify its SHA-1 hash, and run the static malware
/// scanner (`security::scan_jar`). If a CRITICAL malware indicator is detected, the file is deleted
/// immediately and an error is returned!
pub fn download_file(api_key: &str, mod_id: u64, file_id: u64, target_dir: &Path) -> Result<Value, String> {
    let meta = cf_get_json(api_key, &format!("{API_BASE}/mods/{mod_id}/files/{file_id}"))?;
    let f = &meta["data"];
    let filename = f["fileName"].as_str().filter(|s| !s.is_empty()).ok_or("Arquivo não encontrado no CurseForge.")?;
    // Prevent directory traversal
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err("Nome de arquivo inválido retornado pelo CurseForge.".into());
    }
    let dl_url = f["downloadUrl"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| {
        format!(
            "O autor deste mod bloqueou download direto pela API do CurseForge (\"{filename}\"). Baixe pelo site do CurseForge e coloque na pasta de mods."
        )
    })?;
    let expected_sha1 = f["hashes"]
        .as_array()
        .and_then(|a| a.iter().find(|h| h["algo"].as_u64() == Some(1)))
        .and_then(|h| h["value"].as_str())
        .map(|s| s.to_ascii_lowercase());

    let dest = target_dir.join(filename);
    let bytes = http::download_to(dl_url, &dest)?;

    // Run static malware + hash scan immediately after download
    let sec = security::scan_jar(&dest);
    if let Some(exp) = &expected_sha1 {
        if !sec.sha1.is_empty() && &sec.sha1 != exp {
            let _ = std::fs::remove_file(&dest);
            return Err(format!(
                "Download bloqueado por segurança: o hash SHA-1 de \"{filename}\" não bateu com o oficial do CurseForge."
            ));
        }
    }
    if sec.level == RiskLevel::Critical {
        let _ = std::fs::remove_file(&dest);
        let reasons: Vec<String> = sec.findings.iter().map(|x| x.message.clone()).collect();
        return Err(format!(
            "DOWNLOAD BLOQUEADO POR SEGURANÇA (arquivo removido): \"{filename}\" apresentou sinais críticos de malware: {}",
            reasons.join(" | ")
        ));
    }

    Ok(json!({
        "source": "curseforge",
        "modId": mod_id,
        "fileId": file_id,
        "filename": filename,
        "path": dest.to_string_lossy(),
        "bytesWritten": bytes,
        "security": sec.to_json(),
    }))
}

/// The project's listing (name, authors, downloads) and its impostor/clone warnings.
fn project_info(api_key: &str, mod_id: u64) -> Result<(String, Vec<security::SecurityFinding>), String> {
    let v = cf_get_json(api_key, &format!("{API_BASE}/mods/{mod_id}"))?;
    let m = &v["data"];
    let name = m["name"].as_str().unwrap_or("").to_string();
    let slug = m["slug"].as_str().unwrap_or("");
    let downloads = m["downloadCount"].as_u64().unwrap_or(0);
    let created: String = m["dateCreated"].as_str().unwrap_or("").chars().take(10).collect();
    let authors: Vec<String> = m["authors"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let warnings = security::evaluate_curseforge_listing_risk(&name, slug, &authors, downloads, &created);
    Ok((name, warnings))
}

/// Install a CurseForge mod for a Minecraft version and loader into `mods_dir`: picks the newest
/// release (else beta) file that allows direct download, then its required dependencies (two
/// levels deep), skipping ids already handled. Each file is hash-checked and scanned for malware.
/// A listing that looks like a copy of a famous mod is refused unless `allow_risky`.
pub fn install_with_deps(
    api_key: &str,
    mod_id: u64,
    mc_version: &str,
    loader: &str,
    mods_dir: &Path,
    allow_risky: bool,
    progress: &dyn Fn(String),
) -> Result<Value, String> {
    let (name, warnings) = project_info(api_key, mod_id)?;
    if !allow_risky && warnings.iter().any(|w| w.level == RiskLevel::Critical) {
        return Err(format!(
            "Instalação bloqueada por segurança: {}",
            warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>().join(" ")
        ));
    }
    let installed_names: Vec<String> = std::fs::read_dir(mods_dir)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect())
        .unwrap_or_default();
    let mut queue: Vec<(u64, usize)> = vec![(mod_id, 0)];
    let mut done: std::collections::BTreeSet<u64> = Default::default();
    let mut installed: Vec<Value> = vec![];
    let mut skipped: Vec<String> = vec![];
    let mut failed: Vec<String> = vec![];
    while let Some((id, depth)) = queue.pop() {
        if !done.insert(id) {
            continue;
        }
        let files = get_files(api_key, id, Some(mc_version), Some(loader), 15)?;
        let list = files["files"].as_array().cloned().unwrap_or_default();
        let pick = list
            .iter()
            .find(|f| f["releaseType"] == "release" && f["downloadAvailable"] == true)
            .or_else(|| list.iter().find(|f| f["downloadAvailable"] == true));
        let Some(file) = pick else {
            let what = if id == mod_id { name.clone() } else { format!("dependência {id}") };
            if list.is_empty() {
                failed.push(format!("{what}: sem arquivo para {loader} {mc_version} no CurseForge"));
            } else {
                failed.push(format!("{what}: o autor bloqueou o download pelo app (baixe pelo site do CurseForge)"));
            }
            continue;
        };
        let filename = file["filename"].as_str().unwrap_or("").to_string();
        if installed_names.contains(&filename.to_lowercase()) {
            skipped.push(filename.clone());
        } else {
            progress(format!("Baixando {filename} do CurseForge…"));
            match download_file(api_key, id, file["fileId"].as_u64().unwrap_or(0), mods_dir) {
                Ok(v) => installed.push(v),
                Err(e) => failed.push(e),
            }
        }
        if depth < 2 {
            for d in file["requiredDependencyModIds"].as_array().cloned().unwrap_or_default() {
                if let Some(did) = d.as_u64() {
                    queue.push((did, depth + 1));
                }
            }
        }
    }
    if installed.is_empty() && skipped.is_empty() {
        return Err(failed.join(" | "));
    }
    Ok(json!({
        "source": "curseforge",
        "name": name,
        "installed": installed,
        "alreadyInstalled": skipped,
        "failed": failed,
        "listingWarnings": warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
    }))
}

/// Download a CurseForge MODPACK zip (the original, complete pack — CurseForge-only mods such as
/// FTB Library/Quests/Teams included in its manifest). `file_id` picks a version, otherwise the
/// newest release (else newest file) for `mc_version` when given. With `download` false only the
/// facts are returned. Returns (facts, zip path when downloaded).
pub fn modpack_zip(
    api_key: &str,
    mod_id: u64,
    file_id: Option<u64>,
    mc_version: Option<&str>,
    download: bool,
    progress: &dyn Fn(String),
) -> Result<(Value, Option<std::path::PathBuf>), String> {
    let v = cf_get_json(api_key, &format!("{API_BASE}/mods/{mod_id}"))?;
    let m = &v["data"];
    if m["classId"].as_u64() != Some(CLASS_MODPACKS as u64) {
        return Err("Esse projeto do CurseForge não é um modpack. Use search_curseforge com projectType \"modpack\".".into());
    }
    let name = m["name"].as_str().unwrap_or("Modpack").to_string();
    let page_url = m["links"]["websiteUrl"].as_str().unwrap_or("").to_string();
    let fid = match file_id {
        Some(f) => f,
        None => {
            let mut url = format!("{API_BASE}/mods/{mod_id}/files?pageSize=20");
            if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
                url.push_str(&format!("&gameVersion={}", http::url_encode(mc)));
            }
            let list = cf_get_json(api_key, &url)?;
            let files = list["data"].as_array().cloned().unwrap_or_default();
            let newest = |only_release: bool| {
                files
                    .iter()
                    .filter(|f| !only_release || f["releaseType"].as_u64() == Some(1))
                    .max_by_key(|f| f["fileDate"].as_str().unwrap_or("").to_string())
                    .and_then(|f| f["id"].as_u64())
            };
            match newest(true).or_else(|| newest(false)).or_else(|| m["mainFileId"].as_u64()) {
                Some(f) => f,
                None => return Err(format!("O modpack \"{name}\" não tem arquivo para essa versão do Minecraft no CurseForge.")),
            }
        }
    };
    let meta = cf_get_json(api_key, &format!("{API_BASE}/mods/{mod_id}/files/{fid}"))?;
    let f = &meta["data"];
    let file_name = f["fileName"].as_str().unwrap_or("modpack.zip").to_string();
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err("Nome de arquivo inválido retornado pelo CurseForge.".into());
    }
    let game_versions: Vec<String> = f["gameVersions"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let facts = json!({
        "name": name,
        "modId": mod_id,
        "fileId": fid,
        "version": f["displayName"].as_str().unwrap_or(""),
        "fileName": file_name,
        "sizeMb": f["fileLength"].as_u64().unwrap_or(0) / 1_048_576,
        "gameVersions": game_versions,
        "downloads": m["downloadCount"].as_u64().unwrap_or(0),
        "pageUrl": page_url,
    });
    if !download {
        return Ok((facts, None));
    }
    // Modpack zips are normally downloadable by apps; when the API hides the link, CurseForge's
    // public file CDN still serves it under the file id.
    let dl_url = f["downloadUrl"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| {
        format!("https://edge.forgecdn.net/files/{}/{}/{}", fid / 1000, fid % 1000, http::url_encode(&file_name))
    });
    let dir = std::env::temp_dir().join("packpilot-cf-modpacks");
    let _ = std::fs::create_dir_all(&dir);
    let dest = dir.join(&file_name);
    progress(format!("Baixando o modpack original do CurseForge ({file_name})…"));
    http::download_to(&dl_url, &dest)
        .map_err(|e| format!("Não consegui baixar o modpack do CurseForge: {e}. Abra a página {page_url} e use Instalar no app do CurseForge."))?;
    let ok_zip = std::fs::File::open(&dest)
        .ok()
        .and_then(|fh| zip::ZipArchive::new(fh).ok())
        .map(|mut z| z.by_name("manifest.json").is_ok())
        .unwrap_or(false);
    if !ok_zip {
        return Err(format!("O arquivo baixado do CurseForge não é um modpack válido. Instale pela página {page_url}."));
    }
    Ok((facts, Some(dest)))
}

/// Quick validation check for the "Testar chave" button in Settings.
pub fn test_api_key(api_key: &str) -> Result<String, String> {
    let v = cf_get_json(api_key, &format!("{API_BASE}/games/{MINECRAFT_GAME_ID}"))?;
    let name = v["data"]["name"].as_str().unwrap_or("Minecraft");
    Ok(format!("Chave do CurseForge válida ({name} disponível)."))
}

/// Inspect a CurseForge modpack (`mod_id`): returns its screenshots, icon, summary, and (when a
/// direct zip download is allowed) the mods, shaders, resource packs, and quests inside `manifest.json`.
pub fn inspect_modpack(api_key: &str, mod_id: u64, progress: &dyn Fn(String)) -> Result<(Value, ModpackPreview), String> {
    progress("Buscando fotos e detalhes do modpack no CurseForge…".into());
    let v = cf_get_json(api_key, &format!("{API_BASE}/mods/{mod_id}"))?;
    let m = &v["data"];
    let name = m["name"].as_str().unwrap_or("Modpack").to_string();
    let slug = m["slug"].as_str().unwrap_or("").to_string();
    let summary = m["summary"].as_str().unwrap_or("").to_string();
    let downloads = m["downloadCount"].as_u64().unwrap_or(0);
    let icon_url = m["logo"]["thumbnailUrl"]
        .as_str()
        .or_else(|| m["logo"]["url"].as_str())
        .unwrap_or("")
        .to_string();
    let page_url = m["links"]["websiteUrl"].as_str().unwrap_or("").to_string();

    let mut photos: Vec<ModpackPhoto> = Vec::new();
    let mut seen_urls = HashSet::new();
    if let Some(arr) = m["screenshots"].as_array() {
        for s in arr {
            let url = s["thumbnailUrl"]
                .as_str()
                .filter(|u| !u.is_empty())
                .or_else(|| s["url"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let raw_url = s["url"].as_str().unwrap_or(&url).trim().to_string();
            if !url.starts_with("https://") || !seen_urls.insert(url.clone()) {
                continue;
            }
            photos.push(ModpackPhoto {
                url,
                raw_url: if raw_url.starts_with("https://") { raw_url } else { String::new() },
                title: s["title"].as_str().unwrap_or("").trim().to_string(),
                description: s["description"].as_str().unwrap_or("").trim().to_string(),
            });
        }
    }

    let mut preview = ModpackPreview {
        id: format!("curseforge:{mod_id}"),
        title: name.clone(),
        slug: slug.clone(),
        source: "CurseForge".into(),
        description: summary.clone(),
        icon_url,
        downloads,
        photos,
        page_url,
        ..Default::default()
    };

    // Peek at the latest modpack zip manifest if downloadable and compact (< 30 MB).
    let mut mod_entries: Vec<ModpackContentEntry> = Vec::new();
    let mut shaders: Vec<ModpackContentEntry> = Vec::new();
    let mut resourcepacks: Vec<ModpackContentEntry> = Vec::new();
    let mut quests_info = String::new();
    if let Some(files) = m["latestFiles"].as_array() {
        if let Some(pack_file) = files
            .iter()
            .find(|f| f["downloadUrl"].as_str().map(|u| !u.is_empty()).unwrap_or(false) && f["fileLength"].as_u64().unwrap_or(u64::MAX) <= 30 * 1024 * 1024)
        {
            if let Some(dl_url) = pack_file["downloadUrl"].as_str() {
                let tmp = std::env::temp_dir().join("modbot-livre-packs").join(format!("cf-{mod_id}.zip"));
                if tmp.is_file() || http::download_to(dl_url, &tmp).is_ok() {
                    if let Ok(f) = std::fs::File::open(&tmp) {
                        if let Ok(mut zip) = zip::ZipArchive::new(f) {
                            let mut manifest_txt = String::new();
                            if let Ok(mut mf) = zip.by_name("manifest.json") {
                                let _ = mf.read_to_string(&mut manifest_txt);
                            }
                            if let Ok(mv) = serde_json::from_str::<Value>(&manifest_txt) {
                                if let Some(mc) = mv["minecraft"]["version"].as_str() {
                                    preview.mc_version = mc.to_string();
                                }
                                if let Some(ml) = mv["minecraft"]["modLoaders"].as_array().and_then(|a| a.first()).and_then(|x| x["id"].as_str()) {
                                    preview.loader = ml.split('-').next().unwrap_or(ml).to_string();
                                }
                                let project_ids: Vec<u64> = mv["files"].as_array().map(|a| a.iter().filter_map(|x| x["projectID"].as_u64()).collect()).unwrap_or_default();
                                preview.total_files = project_ids.len();
                                for chunk in project_ids.chunks(50) {
                                    if let Ok(resp) = http::agent(45)
                                        .post(&format!("{API_BASE}/mods"))
                                        .set("Accept", "application/json")
                                        .set("x-api-key", api_key.trim())
                                        .send_json(json!({"modIds": chunk}))
                                    {
                                        if let Ok(mv_list) = resp.into_json::<Value>() {
                                            for item in mv_list["data"].as_array().cloned().unwrap_or_default() {
                                                let title = item["name"].as_str().unwrap_or("").trim().to_string();
                                                if title.is_empty() {
                                                    continue;
                                                }
                                                let desc = item["summary"].as_str().unwrap_or("").trim().to_string();
                                                let cid = item["classId"].as_u64().unwrap_or(CLASS_MODS as u64) as u32;
                                                match cid {
                                                    CLASS_SHADERS => shaders.push(ModpackContentEntry { name: title, summary: desc, kind: "shader".into() }),
                                                    CLASS_RESOURCEPACKS => resourcepacks.push(ModpackContentEntry { name: title, summary: desc, kind: "resourcepack".into() }),
                                                    _ => mod_entries.push(ModpackContentEntry { name: title, summary: desc, kind: "mod".into() }),
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            let mut ftb_chapters = 0usize;
                            for i in 0..zip.len() {
                                if let Ok(entry) = zip.by_index(i) {
                                    let n = entry.name().replace('\\', "/").to_ascii_lowercase();
                                    if n.contains("ftbquests/quests/chapters/") && n.ends_with(".snbt") {
                                        ftb_chapters += 1;
                                    }
                                }
                            }
                            if ftb_chapters > 0 {
                                quests_info = format!("FTB Quests ({ftb_chapters} capítulo(s))");
                            }
                        }
                    }
                }
            }
        }
    }

    preview.mods_count = mod_entries.len();
    preview.shaders_count = shaders.len();
    preview.resourcepacks_count = resourcepacks.len();
    preview.quests_info = quests_info.clone();
    let mut contents = mod_entries.clone();
    contents.extend(shaders.clone());
    contents.extend(resourcepacks.clone());
    if !quests_info.is_empty() {
        contents.push(ModpackContentEntry { name: quests_info.clone(), summary: "Livro de missões incluído".into(), kind: "quest".into() });
    }
    preview.contents = contents;

    let out = json!({
        "success": true,
        "source": "curseforge",
        "title": preview.title,
        "slug": preview.slug,
        "description": preview.description,
        "mcVersion": preview.mc_version,
        "loader": preview.loader,
        "downloads": preview.downloads,
        "photoCount": preview.photos.len(),
        "mainModsCount": mod_entries.len(),
        "mainMods": mod_entries.iter().take(90).map(|m| json!({"name": m.name, "summary": m.summary})).collect::<Vec<_>>(),
        "shaders": shaders.iter().map(|s| json!({"name": s.name})).collect::<Vec<_>>(),
        "resourcepacks": resourcepacks.iter().map(|r| json!({"name": r.name})).collect::<Vec<_>>(),
        "quests": quests_info,
        "note": "Photos and an interactive contents card have already been shown in the chat UI. Summarize what the modpack has in plain words.",
    });
    Ok((out, preview))
}
