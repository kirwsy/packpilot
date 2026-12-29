//! 1-click Modrinth mod updater for Packpilot.
//!
//! Hashes installed `.jar` files in `mods/` (SHA-1), asks Modrinth for the newest
//! compatible build for the SAME Minecraft version & loader, and updates them safely
//! after taking an automatic snapshot backup.

use crate::http;
use serde_json::{json, Value};
use sha1_smol::Sha1;
use std::collections::HashMap;
use std::path::Path;

const MODRINTH_API: &str = "https://api.modrinth.com/v2";
const ALLOWED_HOSTS: &[&str] = &["cdn.modrinth.com", "github.com", "raw.githubusercontent.com", "gitlab.com"];

#[derive(Clone, Debug)]
pub struct ModUpdate {
    pub old_filename: String,
    old_hash: String,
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
    pub fixed_count: usize,
    pub available: Vec<ModUpdate>,
}

#[derive(Clone, Debug)]
pub struct UpdateApplyResult {
    pub backup_label: Option<String>,
    pub updated_count: usize,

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
    for entry in std::fs::read_dir(mods_dir).map_err(|e| format!("Erro listando mods: {e}"))? {
        let entry = entry.map_err(|e| format!("Erro lendo pasta de mods: {e}"))?;
        let name = entry.file_name().into_string().map_err(|_| "Nome de mod inválido.")?;
        if !name.to_lowercase().ends_with(".jar") { continue; }
        let h = sha1_file(&entry.path())?;
        if let Some(other) = hash_to_file.insert(h.clone(), name.clone()) {
            return Err(format!("Mods idênticos: {other} e {name}. Resolva a duplicata antes de atualizar."));
        }
        hashes.push(h);
    }
    if hashes.is_empty() {
        return Ok(UpdatePlan {
            mc_version: mc.to_string(),
            loader: ld,
            checked_count: 0,
            up_to_date_count: 0,
            unrecognized_count: 0,
            fixed_count: 0,
            available: vec![],
        });
    }

    let mut current_map: HashMap<String, Value> = HashMap::new();
    let mut latest_map: HashMap<String, Value> = HashMap::new();
    for chunk in hashes.chunks(180) {
        let cur_body = json!({"hashes": chunk, "algorithm": "sha1"});
        let current = post_json(&format!("{MODRINTH_API}/version_files"), &cur_body)
            .map_err(|e| format!("Não consegui identificar os mods no Modrinth: {e}"))?;
        for (k, val) in current.as_object().ok_or("Resposta inválida ao identificar mods.")? {
            current_map.insert(k.to_lowercase(), val.clone());
        }
        let upd_body = json!({
            "hashes": chunk,
            "algorithm": "sha1",
            "loaders": [ld],
            "game_versions": [mc]
        });
        let latest = post_json(&format!("{MODRINTH_API}/version_files/update"), &upd_body)
            .map_err(|e| format!("Não consegui consultar atualizações no Modrinth: {e}"))?;
        for (k, val) in latest.as_object().ok_or("Resposta inválida ao verificar atualizações.")? {
            latest_map.insert(k.to_lowercase(), val.clone());
        }
    }

    let mut plan=build_update_plan(mc, &ld, &hash_to_file, &current_map, &latest_map);
    if let Some(root)=mods_dir.parent(){
        let notes=crate::packs::load(root)?;
        let old=plan.available.len();
        plan.available.retain(|u|!notes.pins.contains(&u.old_filename));
        plan.fixed_count=old-plan.available.len();
    }
    Ok(plan)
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
        let (Some(current), Some(latest_ver)) = (current_map.get(&old_h_low), latest_map.get(&old_h_low)) else {
            unrecognized_count += 1;
            continue;
        };
        let Some(pf) = primary_file(latest_ver) else {
            unrecognized_count += 1;
            continue;
        };
        let new_sha1 = pf["hashes"]["sha1"].as_str().unwrap_or("").to_lowercase();
        let new_filename = pf["filename"].as_str().unwrap_or("").to_string();
        let download_url = pf["url"].as_str().unwrap_or("").to_string();
        let size_bytes = pf["size"].as_u64().unwrap_or(0);

        if new_sha1 == old_h_low {
            up_to_date_count += 1;
            continue;
        }
        let (Some(old_version), Some(new_version)) = (current["version_number"].as_str(), latest_ver["version_number"].as_str()) else {
            unrecognized_count += 1;
            continue;
        };
        if !valid_jar(&new_filename) || !allowed_url(&download_url)
            || new_sha1.len() != 40 || !new_sha1.bytes().all(|c| c.is_ascii_hexdigit()) {
            unrecognized_count += 1;
            continue;
        }
        let old_version = old_version.to_string();
        let new_version = new_version.to_string();
        // Modrinth's "latest" is the newest *published* file, which is sometimes an older
        // release line (e.g. 4.0.8 installed, 4.0.1 re-uploaded later). Never offer a downgrade.
        let older_number = matches!(
            (version_key(&old_version), version_key(&new_version)),
            (Some(o), Some(n)) if n < o
        );
        let older_date = match (current["date_published"].as_str(), latest_ver["date_published"].as_str()) {
            (Some(o), Some(n)) => n < o, // RFC 3339 timestamps sort as text
            _ => false,
        };
        if older_number || older_date {
            up_to_date_count += 1;
            continue;
        }

        available.push(ModUpdate {
            old_filename: old_filename.clone(),
            old_hash: old_h_low,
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
        fixed_count: 0,
        available,
    }
}

fn valid_jar(name: &str) -> bool {
    crate::minecraft::safe_basename(name) && !name.contains(':') && name.to_lowercase().ends_with(".jar")
}

impl UpdatePlan {
    pub fn notice(&self) -> Option<(bool, String)> {
        if self.checked_count == 0 {
            Some((true, "Nenhum mod ativo para verificar.".into()))
        } else if self.fixed_count>0 {
            Some((true,format!("{} em dia, {} com atualização, {} fixados e {} sem confirmação.",self.up_to_date_count,self.available.len(),self.fixed_count,self.unrecognized_count)))
        } else if self.unrecognized_count > 0 {
            Some((false, format!("Verificação parcial. {} em dia, {} com atualização e {} sem confirmação no Modrinth.",
                self.up_to_date_count, self.available.len(), self.unrecognized_count)))
        } else if self.available.is_empty() {
            Some((true, format!("Tudo atualizado! {} mod(s) verificados para {} {}.", self.checked_count, self.loader, self.mc_version)))
        } else {
            None
        }
    }
}

pub fn apply_updates(game_dir: &Path, mods_dir: &Path, updates: &[ModUpdate]) -> Result<UpdateApplyResult, String> {
    apply_with(game_dir, mods_dir, updates, download_verified)
}

fn apply_with(game_dir: &Path, mods_dir: &Path, updates: &[ModUpdate],
              download: impl Fn(&str, &Path, &str) -> Result<(), String>) -> Result<UpdateApplyResult, String> {
    if updates.is_empty() {
        return Ok(UpdateApplyResult { backup_label: None, updated_count: 0 });
    }
    let root = game_dir.canonicalize().map_err(|e| e.to_string())?;
    if mods_dir.canonicalize().map_err(|e| e.to_string())? != root.join("mods") {
        return Err("A pasta de mods não pertence ao perfil selecionado.".into());
    }
    let stage = crate::backup::Stage::new(game_dir)?;
    let notes = crate::packs::load(game_dir)?;
    if let Some(u) = updates.iter().find(|u| notes.pins.contains(&u.old_filename)) {
        return Err(format!("{} está fixado. Desfixe antes de atualizar.", u.old_filename));
    }
    let mut remove = Vec::new();
    let mut install = Vec::new();
    let mut targets = std::collections::HashSet::new();
    let validate = |u: &ModUpdate| -> Result<(), String> {
        if !valid_jar(&u.old_filename) || !valid_jar(&u.new_filename) || !allowed_url(&u.download_url) {
            return Err("Nome ou endereço de mod inválido.".into());
        }
        if sha1_file(&mods_dir.join(&u.old_filename))? != u.old_hash {
            return Err(format!("{} mudou. Verifique as atualizações novamente.", u.old_filename));
        }
        if u.new_filename != u.old_filename && mods_dir.join(&u.new_filename).try_exists().map_err(|e| e.to_string())? {
            return Err(format!("{} já existe. Atualização cancelada.", u.new_filename));
        }
        Ok(())
    };
    for u in updates {
        validate(u)?;
        if !targets.insert(u.new_filename.to_lowercase()) {
            return Err(format!("Mais de uma atualização para {}.", u.new_filename));
        }
        remove.push(format!("mods/{}", u.old_filename));
        install.push(format!("mods/{}", u.new_filename));
    }
    let snapshot = stage.snapshot("Antes de atualizar mods")
        .map_err(|e| format!("Atualização cancelada. Falha no backup automático: {e}"))?;
    for (u, rel) in updates.iter().zip(&install) {
        download(&u.download_url, &stage.prepare(rel)?, &u.expected_sha1)
            .map_err(|e| format!("Atualização cancelada em {}. {e}", u.old_filename))?;
    }
    // The user or the launcher might have changed the pack during the downloads.
    for u in updates { validate(u)?; }
    let mut actions = Vec::new();
    for (old,new) in remove.iter().zip(&install) {
        actions.push(crate::packs::Change {
            title: format!("Atualizou {old} → {new}"), old: old.clone(), new:new.clone(),
            snapshot: snapshot.id.clone(), hash: crate::packs::hash(&stage.prepare(new)?)?, ..Default::default()
        });
    }
    stage.commit(&remove, &install, false)?;
    crate::packs::record(game_dir, actions)?;
    Ok(UpdateApplyResult { backup_label: Some(snapshot.label), updated_count: updates.len() })
}

fn download_verified(url: &str, dst: &Path, expected_sha1: &str) -> Result<(), String> {
    use std::io::Read;
    let resp = http::agent(45)
        .get(url)
        .call()
        .map_err(|e| format!("Falha ao baixar: {e}"))?;
    let mut bytes = Vec::new();
    let total=resp.header("Content-Length").and_then(|n|n.parse().ok()).unwrap_or(0);
    http::track(&dst.file_name().unwrap_or_default().to_string_lossy(),total,resp.into_reader().take(200*1024*1024),&mut bytes)?;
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
    fn bad_backup_stale_plan_and_failed_download_stop_the_batch() {
        let root = std::env::temp_dir().join(format!("packpilot-update-{}-{}", std::process::id(), crate::storage::now_secs()));
        std::fs::create_dir(&root).unwrap();
        let dir = root.join("mods");
        std::fs::create_dir(&dir).unwrap();
        let mut list = vec![];
        for name in ["a.jar", "b.jar"] {
            std::fs::write(dir.join(name), name).unwrap();
            list.push(ModUpdate {
                old_filename: name.into(), old_hash: sha1_file(&dir.join(name)).unwrap(), old_version: "1".into(),
                new_filename: format!("new-{name}"), new_version: "2".into(), size_bytes: 3,
                expected_sha1: String::new(), download_url: "https://cdn.modrinth.com/test.jar".into(),
            });
        }
        std::fs::create_dir(dir.join("bad.jar")).unwrap();
        let err = apply_with(&root, &dir, &list, |_,_,_| panic!("unexpected download")).unwrap_err();
        assert!(err.contains("backup automático"), "{err}");
        std::fs::remove_dir(dir.join("bad.jar")).unwrap();
        let err = apply_with(&root, &dir, &list, |_,dst,_| {
            if dst.ends_with("new-b.jar") { return Err("offline".into()); }
            std::fs::write(dst, b"new").map_err(|e| e.to_string())
        }).unwrap_err();
        assert!(err.contains("offline"), "{err}");
        assert!(!dir.join("new-a.jar").exists());
        assert_eq!(std::fs::read(dir.join("a.jar")).unwrap(), b"a.jar");
        std::fs::write(dir.join("b.jar"), b"changed").unwrap();
        assert!(apply_with(&root, &dir, &list, |_,_,_| panic!("unexpected download")).is_err());
        std::fs::write(dir.join("b.jar"), "b.jar").unwrap();
        let result = apply_with(&root, &dir, &list, |_,dst,_| std::fs::write(dst, b"new").map_err(|e| e.to_string())).unwrap();
        assert_eq!(result.updated_count, 2);
        assert!(!dir.join("a.jar").exists());
        assert_eq!(std::fs::read(dir.join("new-a.jar")).unwrap(), b"new");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn incomplete_checks_do_not_claim_success() {
        let files = HashMap::from([("abc".into(), "local.jar".into())]);
        let plan = build_update_plan("1.21", "fabric", &files, &HashMap::new(), &HashMap::new());
        assert_eq!(plan.up_to_date_count, 0);
        assert!(!plan.notice().unwrap().0);
    }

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
                "files": [{"primary": true, "filename": "bcc-4.0.1.jar", "url": "https://cdn.modrinth.com/data/x/versions/y/bcc-4.0.1.jar", "size": 1, "hashes": {"sha1": "1111111111111111111111111111111111111111"}}]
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
                    "hashes": {"sha1": "2222222222222222222222222222222222222222"}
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
