//! 1-click Modrinth mod updater for Packpilot.
//!
//! Hashes installed `.jar` files in `mods/` (SHA-1), asks Modrinth for the newest
//! compatible build for the SAME Minecraft version & loader, and updates them safely
//! after taking an automatic snapshot backup.

use crate::http;
use serde_json::{json, Value};
use sha1_smol::Sha1;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MODRINTH_API: &str = "https://api.modrinth.com/v2";
const ALLOWED_HOSTS: &[&str] = &["cdn.modrinth.com", "github.com", "raw.githubusercontent.com", "gitlab.com"];

#[derive(Clone, Debug)]
pub struct ModUpdate {
    pub old_filename: String,
    pub old_version: String,
    pub new_filename: String,
    pub new_version: String,
    pub download_url: String,
    pub expected_sha1: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct UpdatePlan {
    pub mc_version: String,
    pub loader: String,
    pub checked_count: usize,
    pub up_to_date_count: usize,
    pub unrecognized_count: usize,
    pub available: Vec<ModUpdate>,
}

#[derive(Clone, Debug)]
pub struct UpdateApplyResult {
    pub backup_label: Option<String>,
    pub updated_count: usize,
    pub failed: Vec<(String, String)>,
}

fn sha1_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Erro lendo {}: {e}", path.display()))?;
    let mut h = Sha1::new();
    h.update(&bytes);
    Ok(h.digest().to_string())
}

fn allowed_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("").to_lowercase();
    ALLOWED_HOSTS.iter().any(|h| *h == host)
}

fn primary_file(version_obj: &Value) -> Option<&Value> {
    let files = version_obj["files"].as_array()?;
    files.iter().find(|f| f["primary"].as_bool() == Some(true)).or_else(|| files.first())
}

fn post_json(url: &str, body: &Value) -> Result<Value, String> {
    http::agent(30)
        .post(url)
        .set("Content-Type", "application/json")
        .send_json(body.clone())
        .map_err(|e| format!("{e}"))?
        .into_json::<Value>()
        .map_err(|e| format!("{e}"))
}

/// Inspect `mods_dir` and find all Modrinth updates available for `(mc_version, loader)`.
pub fn check_updates(mods_dir: &Path, mc_version: &str, loader: &str) -> Result<UpdatePlan, String> {
    if !mods_dir.is_dir() {
        return Err("Pasta de mods não encontrada.".into());
    }
    let mc = mc_version.trim();
    let ld = loader.trim().to_lowercase();
    if mc.is_empty() || ld.is_empty() {
        return Err("Não consegui saber a versão do Minecraft ou o loader deste perfil para verificar atualizações.".into());
    }

    // Hash all active `.jar` files (skip `.jar.disabled`)
    let mut hash_to_file: HashMap<String, String> = HashMap::new();
    let mut hashes: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(mods_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()) else { continue };
            if !name.to_lowercase().ends_with(".jar") {
                continue;
            }
            if let Ok(h) = sha1_file(&p) {
                hash_to_file.insert(h.clone(), name);
                hashes.push(h);
            }
        }
    }
    if hashes.is_empty() {
        return Ok(UpdatePlan {
            mc_version: mc.to_string(),
            loader: ld,
            checked_count: 0,
            up_to_date_count: 0,
            unrecognized_count: 0,
            available: vec![],
        });
    }

    let mut current_map: HashMap<String, Value> = HashMap::new();
    let mut latest_map: HashMap<String, Value> = HashMap::new();
    for chunk in hashes.chunks(180) {
        let cur_body = json!({"hashes": chunk, "algorithm": "sha1"});
        if let Ok(v) = post_json(&format!("{MODRINTH_API}/version_files"), &cur_body) {
            if let Some(obj) = v.as_object() {
                for (k, val) in obj {
                    current_map.insert(k.to_lowercase(), val.clone());
                }
            }
        }
        let upd_body = json!({
            "hashes": chunk,
            "algorithm": "sha1",
            "loaders": [ld],
            "game_versions": [mc]
        });
        let latest = post_json(&format!("{MODRINTH_API}/version_files/update"), &upd_body)
            .map_err(|e| format!("Não consegui consultar atualizações no Modrinth: {e}"))?;
        if let Some(obj) = latest.as_object() {
            for (k, val) in obj {
                latest_map.insert(k.to_lowercase(), val.clone());
            }
        }
    }

    Ok(build_update_plan(mc, &ld, &hash_to_file, &current_map, &latest_map))
}

/// The first run of digits and dots in a version label ("v4.0.8+mc1.20.1" -> [4, 0, 8]),
/// for comparing two releases of the same mod. None when it has no number.
fn version_key(v: &str) -> Option<Vec<u64>> {
    let start = v.find(|c: char| c.is_ascii_digit())?;
    let run: String = v[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let parts: Vec<u64> = run.split('.').filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect();
    (!parts.is_empty()).then_some(parts)
}

fn build_update_plan(
    mc: &str,
    ld: &str,
    hash_to_file: &HashMap<String, String>,
    current_map: &HashMap<String, Value>,
    latest_map: &HashMap<String, Value>,
) -> UpdatePlan {
    let mut available = Vec::new();
    let mut up_to_date_count = 0usize;
    let mut unrecognized_count = 0usize;

    for (old_hash, old_filename) in hash_to_file {
        let old_h_low = old_hash.to_lowercase();
        let Some(latest_ver) = latest_map.get(&old_h_low) else {
            if current_map.contains_key(&old_h_low) {
                up_to_date_count += 1;
            } else {
                unrecognized_count += 1;
            }
            continue;
        };
        let Some(pf) = primary_file(latest_ver) else {
            up_to_date_count += 1;
            continue;
        };
        let new_sha1 = pf["hashes"]["sha1"].as_str().unwrap_or("").to_lowercase();
        let new_filename = pf["filename"].as_str().unwrap_or("").to_string();
        let download_url = pf["url"].as_str().unwrap_or("").to_string();
        let size_bytes = pf["size"].as_u64().unwrap_or(0);

        if new_sha1.is_empty() || new_sha1 == old_h_low || !crate::minecraft::safe_basename(&new_filename) || !allowed_url(&download_url) {
            up_to_date_count += 1;
            continue;
        }
        let current_ver = current_map.get(&old_h_low);
        let old_version = current_ver
            .and_then(|v| v["version_number"].as_str())
            .unwrap_or("atual")
            .to_string();
        let new_version = latest_ver["version_number"].as_str().unwrap_or("nova").to_string();
        // Modrinth's "latest" is the newest *published* file, which is sometimes an older
        // release line (e.g. 4.0.8 installed, 4.0.1 re-uploaded later). Never offer a downgrade.
        let older_number = matches!(
            (version_key(&old_version), version_key(&new_version)),
            (Some(o), Some(n)) if n < o
        );
        let older_date = match (current_ver.and_then(|v| v["date_published"].as_str()), latest_ver["date_published"].as_str()) {
            (Some(o), Some(n)) => n < o, // RFC 3339 timestamps sort as text
            _ => false,
        };
        if older_number || older_date {
            up_to_date_count += 1;
            continue;
        }

        available.push(ModUpdate {
            old_filename: old_filename.clone(),
            old_version,
            new_filename,
            new_version,
            download_url,
            expected_sha1: new_sha1,
            size_bytes,
        });
    }
    available.sort_by(|a, b| a.old_filename.to_lowercase().cmp(&b.old_filename.to_lowercase()));

    UpdatePlan {
        mc_version: mc.to_string(),
        loader: ld.to_string(),
        checked_count: hash_to_file.len(),
        up_to_date_count,
        unrecognized_count,
        available,
    }
}

/// Create an automatic snapshot backup and safely apply every update in `updates`.
pub fn apply_updates(game_dir: &Path, mods_dir: &Path, updates: &[ModUpdate]) -> Result<UpdateApplyResult, String> {
    if updates.is_empty() {
        return Ok(UpdateApplyResult {
            backup_label: None,
            updated_count: 0,
            failed: vec![],
        });
    }
    let backup_label = crate::backup::create_snapshot(game_dir, "Antes de atualizar mods")
        .ok()
        .map(|s| s.label);

    let mut updated_count = 0usize;
    let mut failed = Vec::new();
    for u in updates {
        if !allowed_url(&u.download_url) || !crate::minecraft::safe_basename(&u.new_filename) {
            failed.push((u.old_filename.clone(), "URL ou nome inválido.".into()));
            continue;
        }
        let tmp_dst: PathBuf = mods_dir.join(format!("{}.modbot-tmp", u.new_filename));
        let final_dst: PathBuf = mods_dir.join(&u.new_filename);
        let old_path: PathBuf = mods_dir.join(&u.old_filename);

        match download_verified(&u.download_url, &tmp_dst, &u.expected_sha1) {
            Ok(()) => {
                if let Err(e) = std::fs::rename(&tmp_dst, &final_dst) {
                    let _ = std::fs::remove_file(&tmp_dst);
                    failed.push((u.old_filename.clone(), format!("Erro ao salvar: {e}")));
                    continue;
                }
                if u.old_filename.to_lowercase() != u.new_filename.to_lowercase() {
                    let _ = std::fs::remove_file(&old_path);
                }
                updated_count += 1;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_dst);
                failed.push((u.old_filename.clone(), e));
            }
        }
    }

    Ok(UpdateApplyResult {
        backup_label,
        updated_count,
        failed,
    })
}

fn download_verified(url: &str, dst: &Path, expected_sha1: &str) -> Result<(), String> {
    use std::io::Read;
    let resp = http::agent(45)
        .get(url)
        .call()
        .map_err(|e| format!("Falha ao baixar: {e}"))?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(200 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Erro lendo download: {e}"))?;
    let mut h = Sha1::new();
    h.update(&bytes);
    let actual = h.digest().to_string().to_lowercase();
    if !expected_sha1.is_empty() && actual != expected_sha1.to_lowercase() {
        return Err("Falha na verificação de integridade (SHA-1).".into());
    }
    std::fs::write(dst, &bytes).map_err(|e| format!("Erro gravando arquivo: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_offers_a_downgrade() {
        assert_eq!(version_key("v4.0.8+mc1.20.1"), Some(vec![4, 0, 8]));
        assert_eq!(version_key("beta"), None);
        let mut h2f = HashMap::new();
        h2f.insert("old1".into(), "bcc-4.0.8.jar".into());
        let mut cur = HashMap::new();
        cur.insert("old1".into(), json!({"version_number": "4.0.8", "date_published": "2024-05-01T00:00:00Z"}));
        let mut latest = HashMap::new();
        latest.insert(
            "old1".into(),
            json!({
                "version_number": "4.0.1+mc1.20.1",
                "date_published": "2024-06-01T00:00:00Z",
                "files": [{"primary": true, "filename": "bcc-4.0.1.jar", "url": "https://cdn.modrinth.com/data/x/versions/y/bcc-4.0.1.jar", "size": 1, "hashes": {"sha1": "new1"}}]
            }),
        );
        let plan = build_update_plan("1.20.1", "fabric", &h2f, &cur, &latest);
        assert!(plan.available.is_empty());
        assert_eq!(plan.up_to_date_count, 1);
    }

    #[test]
    fn computes_update_diff_accurately() {
        let mut h2f = HashMap::new();
        h2f.insert("aaa111".into(), "sodium-0.5.jar".into());
        h2f.insert("bbb222".into(), "lithium-0.13.jar".into());
        h2f.insert("ccc333".into(), "custom-local.jar".into());

        let mut cur = HashMap::new();
        cur.insert("aaa111".into(), json!({"version_number": "0.5.0"}));
        cur.insert("bbb222".into(), json!({"version_number": "0.13.0"}));

        let mut latest = HashMap::new();
        latest.insert(
            "aaa111".into(),
            json!({
                "version_number": "0.6.1",
                "files": [{
                    "primary": true,
                    "filename": "sodium-0.6.1.jar",
                    "url": "https://cdn.modrinth.com/data/AANobbMI/versions/1/sodium-0.6.1.jar",
                    "size": 123456,
                    "hashes": {"sha1": "zzz999"}
                }]
            }),
        );
        latest.insert(
            "bbb222".into(),
            json!({
                "version_number": "0.13.0",
                "files": [{
                    "primary": true,
                    "filename": "lithium-0.13.jar",
                    "url": "https://cdn.modrinth.com/data/gvQqBUqZ/versions/1/lithium-0.13.jar",
                    "size": 99999,
                    "hashes": {"sha1": "bbb222"}
                }]
            }),
        );

        let plan = build_update_plan("1.21.1", "fabric", &h2f, &cur, &latest);
        assert_eq!(plan.checked_count, 3);
        assert_eq!(plan.available.len(), 1);
        assert_eq!(plan.available[0].old_filename, "sodium-0.5.jar");
        assert_eq!(plan.available[0].new_filename, "sodium-0.6.1.jar");
        assert_eq!(plan.up_to_date_count, 1);
        assert_eq!(plan.unrecognized_count, 1);
    }
}
