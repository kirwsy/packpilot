use super::{hash_file, JarSecurityReport, PackSecurityReport, SecurityFinding};
use crate::{backup::lock_profile, packs::plain, storage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Debug)]
pub struct Isolated {
    pub id: String,
    pub filename: String,
    timestamp: u64,
    sha256: String,
    pub findings: Vec<SecurityFinding>,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("Erro na quarentena: {e}")
}
fn valid_name(name: &str) -> bool {
    crate::minecraft::safe_basename(name)
        && !name.contains(':')
        && (name.ends_with(".jar") || name.ends_with(".jar.disabled"))
}

fn root(game: &Path, create: bool) -> Result<PathBuf, String> {
    plain(game)?;
    let mut dir = game.to_owned();
    for part in [".packpilot-backups", "quarantine"] {
        dir.push(part);
        if create && !dir.try_exists().map_err(err)? {
            fs::create_dir(&dir).map_err(err)?;
        }
        if !plain(&dir)?.is_dir() {
            return Err("Pasta de quarentena inválida.".into());
        }
    }
    Ok(dir)
}

fn load(root: &Path, id: &str) -> Result<(Isolated, PathBuf), String> {
    if !id.starts_with("q-") || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("Identificador inválido.".into());
    }
    let dir = root.join(id);
    plain(&dir)?;
    let meta = dir.join("quarantine.json");
    if plain(&meta)?.len() > 4 * 1024 * 1024 {
        return Err("Registro grande demais.".into());
    }
    let item: Isolated = serde_json::from_slice(&fs::read(meta).map_err(err)?).map_err(err)?;
    if item.id != id || !valid_name(&item.filename) {
        return Err("Registro de quarentena inválido.".into());
    }
    let file = dir.join(format!("{}.quarantine", item.filename));
    if !plain(&file)?.is_file() {
        return Err("Arquivo de quarentena inválido.".into());
    }
    Ok((item, file))
}

pub fn list_quarantine(game: &Path) -> Result<Vec<Isolated>, String> {
    if !game
        .join(".packpilot-backups/quarantine")
        .try_exists()
        .map_err(err)?
    {
        return Ok(Vec::new());
    }
    let dir = root(game, false)?;
    let mut items = vec![];
    for e in fs::read_dir(&dir).map_err(err)? {
        let id = e.map_err(err)?.file_name();
        let id = id.to_string_lossy();
        if id.starts_with("q-") {
            items.push(load(&dir, &id)?.0)
        }
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.timestamp));
    Ok(items)
}

pub fn quarantine_mod(game: &Path, report: &JarSecurityReport) -> Result<(), String> {
    if !valid_name(&report.filename) || report.findings.is_empty() {
        return Err("Escolha um mod com alertas.".into());
    }
    let root = root(game, true)?;
    let _lock = lock_profile(game)?;
    let mods = game.join("mods");
    plain(&mods)?;
    let src = mods.join(&report.filename);
    plain(&src)?;
    if hash_file(&src)?.1 != report.sha256 {
        return Err("O mod mudou. Verifique de novo.".into());
    }
    let dir = tempfile::Builder::new()
        .prefix("q-")
        .tempdir_in(root)
        .map_err(err)?;
    let item = Isolated {
        id: dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        timestamp: storage::now_secs(),
        filename: report.filename.clone(),
        sha256: report.sha256.clone(),
        findings: report.findings.clone(),
    };
    storage::atomic_write(
        &dir.path().join("quarantine.json"),
        &serde_json::to_vec_pretty(&item).map_err(err)?,
    )
    .map_err(err)?;
    fs::rename(
        src,
        dir.path().join(format!("{}.quarantine", item.filename)),
    )
    .map_err(err)?;
    let _ = dir.keep();
    Ok(())
}

fn remove_entry(file: &Path) -> Result<(), String> {
    let dir = file.parent().ok_or("Pasta inválida.")?;
    fs::remove_file(file).map_err(err)?;
    fs::remove_file(dir.join("quarantine.json")).map_err(err)?;
    fs::remove_dir(dir).map_err(err)
}

pub fn restore_quarantined_mod(game: &Path, id: &str) -> Result<(), String> {
    let root = root(game, false)?;
    let _lock = lock_profile(game)?;
    let (item, file) = load(&root, id)?;
    let mods = game.join("mods");
    if !mods.try_exists().map_err(err)? {
        fs::create_dir(&mods).map_err(err)?
    }
    plain(&mods)?;
    let target = mods.join(&item.filename);
    let mut tmp = tempfile::NamedTempFile::new_in(&mods).map_err(err)?;
    std::io::copy(&mut fs::File::open(&file).map_err(err)?, &mut tmp).map_err(err)?;
    tmp.as_file().sync_all().map_err(err)?;
    if hash_file(tmp.path())?.1 != item.sha256 {
        return Err("O SHA-256 mudou. Restauração bloqueada.".into());
    }
    tmp.persist_noclobber(target).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            "Já existe um mod com esse nome. Nada foi substituído.".to_owned()
        } else {
            err(e)
        }
    })?;
    remove_entry(&file)
}

pub fn delete_quarantined_mod(game: &Path, id: &str) -> Result<(), String> {
    let root = root(game, false)?;
    let _lock = lock_profile(game)?;
    let (_, file) = load(&root, id)?;
    remove_entry(&file)
}

fn clean(text: &str) -> String {
    let mut text = text.replace(['\r', '\n', '\t', '\x60', '<', '>'], " ");
    for key in ["USERNAME", "USER"] {
        if let Ok(user) = std::env::var(key) {
            if !user.is_empty() {
                text = text.replace(&user, "[usuário]");
            }
        }
    }
    text
}

fn label(text: &str) -> String {
    clean(
        text.trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(""),
    )
}

fn audit_data(name: &str, report: &PackSecurityReport) -> Value {
    let files=report.items.iter().map(|item|{
        let findings=item.findings.iter().map(|f|{
            let message=if f.message.contains(['\\','/']) {
                let detail=f.message.rsplit_once(": ").map(|(_,s)|s).unwrap_or("");
                if detail.is_empty()||detail.contains(['\\','/']){"Alerta de segurança. Detalhes locais omitidos."}else{detail}
            }else{&f.message};
            json!({"risk":f.level.label_pt(),"message":clean(message)})
        }).collect::<Vec<_>>();
        json!({"filename":label(&item.filename),"sha256":item.sha256,"risk":item.level.label_pt(),
            "official":item.verified_modrinth,"findings":findings})
    }).collect::<Vec<_>>();
    json!({"pack":label(name),"date":crate::calendar::today_ymd(),"scanned":report.scanned_count,
        "official":report.verified_modrinth_count,"files":files})
}

pub fn render_audit_markdown(name: &str, report: &PackSecurityReport) -> String {
    use std::fmt::Write;
    let data = audit_data(name, report);
    let mut out=format!("# Auditoria de segurança · {}\n\n{} · {} arquivos verificados · {} idênticos ao oficial do Modrinth\n",
        data["pack"].as_str().unwrap(),data["date"].as_str().unwrap(),data["scanned"],data["official"]);
    for f in data["files"].as_array().unwrap() {
        writeln!(
            out,
            "\n## {} · {}\n\nSHA-256 \x60{}\x60\n",
            f["filename"].as_str().unwrap(),
            f["risk"].as_str().unwrap(),
            f["sha256"].as_str().unwrap()
        )
        .unwrap();
        for finding in f["findings"].as_array().unwrap() {
            writeln!(
                out,
                "- {} · {}",
                finding["risk"].as_str().unwrap(),
                finding["message"].as_str().unwrap()
            )
            .unwrap();
        }
    }
    out
}

pub fn export_audit_report(
    path: &Path,
    name: &str,
    report: &PackSecurityReport,
) -> Result<(), String> {
    let bytes = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        serde_json::to_vec_pretty(&audit_data(name, report)).map_err(|e| e.to_string())?
    } else {
        render_audit_markdown(name, report).into_bytes()
    };
    storage::atomic_write(path, &bytes).map_err(|e| format!("Não consegui salvar o relatório. {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> (tempfile::TempDir, JarSecurityReport) {
        let tmp = tempfile::tempdir().unwrap();
        let mods = tmp.path().join("mods");
        fs::create_dir(&mods).unwrap();
        let p = mods.join("sample.jar");
        fs::write(&p, b"invalid").unwrap();
        (tmp, crate::security::scan_jar(&p))
    }

    #[test]
    fn quarantine_round_trip_and_delete() {
        let (tmp, r) = sample();
        let game = tmp.path();
        let src = game.join("mods/sample.jar");
        quarantine_mod(game, &r).unwrap();
        assert!(!src.exists());
        let item = list_quarantine(game).unwrap().remove(0);
        let dir = game.join(".packpilot-backups/quarantine").join(&item.id);
        assert!(dir.join("sample.jar.quarantine").is_file());
        assert_eq!(item.sha256, r.sha256);
        fs::write(&src, b"new").unwrap();
        assert!(restore_quarantined_mod(game, &item.id).is_err());
        assert_eq!(fs::read(&src).unwrap(), b"new");
        fs::remove_file(&src).unwrap();
        restore_quarantined_mod(game, &item.id).unwrap();
        assert_eq!(fs::read(&src).unwrap(), b"invalid");
        quarantine_mod(game, &r).unwrap();
        let id = list_quarantine(game).unwrap().remove(0).id;
        assert!(delete_quarantined_mod(game, "../").is_err());
        delete_quarantined_mod(game, &id).unwrap();
        assert!(list_quarantine(game).unwrap().is_empty());
    }

    #[test]
    fn refuses_changed_bytes() {
        let (tmp, r) = sample();
        let game = tmp.path();
        quarantine_mod(game, &r).unwrap();
        let item = list_quarantine(game).unwrap().remove(0);
        let file = game
            .join(".packpilot-backups/quarantine")
            .join(&item.id)
            .join("sample.jar.quarantine");
        fs::write(file, b"changed").unwrap();
        assert!(restore_quarantined_mod(game, &item.id).is_err());
        assert!(!game.join("mods/sample.jar").exists());
    }

    #[test]
    fn portable_reports() {
        let (tmp, mut r) = sample();
        r.filename = r"C:\Users\PrivateName\sample.jar".into();
        r.findings[0].message = "Erro em /home/PrivateName/secrets".into();
        let hash = r.sha256.clone();
        let report = PackSecurityReport {
            scanned_count: 1,
            safe_count: 0,
            warning_count: 1,
            critical_count: 0,
            verified_modrinth_count: 0,
            items: vec![r],
            summary: "PrivateName".into(),
        };
        for name in ["report.md", "report.json"] {
            let path = tmp.path().join(name);
            export_audit_report(&path, "/Users/PrivateName/Meu pack", &report).unwrap();
            let text = fs::read_to_string(path).unwrap();
            assert!(!text.contains("PrivateName"));
            assert!(
                text.contains(&hash) && text.contains("Meu pack") && text.contains("sample.jar")
            );
        }
    }
}
