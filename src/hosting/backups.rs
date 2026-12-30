use super::*;
use std::fs::{self, File};
use tempfile::{tempdir_in, NamedTempFile};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const ROOT: &str = ".packpilot-server-backups";
const FILES: [&str; 4] = [
    "server.properties",
    "whitelist.json",
    "ops.json",
    "banned-players.json",
];
pub(super) fn default_keep() -> usize {
    8
}
pub(super) fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}
pub(super) fn plain(p: &Path) -> Result<bool, String> {
    match p.symlink_metadata() {
        Ok(m) if linked(&m) => Err("Não é seguro mexer em links ou junções.".into()),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}
pub(super) fn basename(s: &str) -> bool {
    minecraft::safe_basename(s)
        && !s.contains([':', '\0', '*', '?', '<', '>', '|', '"'])
        && !s.ends_with([' ', '.'])
        && !s.chars().any(char::is_control)
}
pub(super) fn offline(c: &ServerCfg) -> Result<(), String> {
    if handle(&c.dir).is_running()
        || (c.is_docker()
            && !docker(c, &["ps", "--status", "running", "-q"])?
                .trim()
                .is_empty())
    {
        return Err("Desligue o servidor antes de continuar.".into());
    }
    Ok(())
}
pub(super) fn worlds(dir: &Path) -> Result<Vec<String>, String> {
    plain(&dir.join(FILES[0]))?;
    let name = get_property(dir, "level-name").unwrap_or_else(|| "world".into());
    if !basename(&name)
        || name.starts_with('.')
        || [
            "mods",
            "config",
            "defaultconfigs",
            "scripts",
            "kubejs",
            "server-overrides",
            "plugins",
            "libraries",
            "versions",
            CFG_FILE,
            "eula.txt",
        ]
        .into_iter()
        .chain(FILES)
        .any(|x| x.eq_ignore_ascii_case(&name))
    {
        return Err("Confira o nome do mundo em level-name.".into());
    }
    Ok(vec![
        name.clone(),
        format!("{name}_nether"),
        format!("{name}_the_end"),
    ])
}
fn archive(z: &mut ZipWriter<File>, dir: &Path, rel: &Path) -> std::io::Result<()> {
    let p = dir.join(rel);
    let m = match p.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if linked(&m)
        || rel
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("session.lock"))
    {
        return Ok(());
    }
    let key = rel
        .to_str()
        .ok_or(std::io::ErrorKind::InvalidData)?
        .replace('\\', "/");
    let opt = SimpleFileOptions::default().large_file(m.len() >= u32::MAX as u64);
    if m.is_dir() {
        z.add_directory(format!("{key}/"), opt)?;
        for e in fs::read_dir(p)? {
            archive(z, dir, &rel.join(e?.file_name()))?;
        }
    } else if m.is_file() {
        z.start_file(key, opt)?;
        std::io::copy(&mut File::open(p)?, z)?;
    }
    Ok(())
}
pub fn list(c: &ServerCfg) -> Result<Vec<String>, String> {
    let root = c.dir.join(ROOT);
    if !plain(&root)? {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for e in fs::read_dir(root).map_err(err)? {
        let e = e.map_err(err)?;
        let n = e.file_name().to_string_lossy().into_owned();
        if n.ends_with(".zip")
            && basename(&n)
            && n.split_once('-')
                .is_some_and(|(t, _)| t.parse::<u128>().is_ok())
            && plain(&e.path())?
            && e.path().is_file()
        {
            out.push(n)
        }
    }
    out.sort_unstable_by(|a, b| b.cmp(a));
    Ok(out)
}
pub(super) fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(super) fn snapshot(c: &ServerCfg, slug: &str) -> Result<String, String> {
    let root = c.dir.join(ROOT);
    plain(&root)?;
    fs::create_dir_all(&root).map_err(err)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(err)?
        .as_nanos();
    let name = format!("{stamp}-{slug}.zip");
    let tmp = NamedTempFile::new_in(&root).map_err(err)?;
    let mut z = ZipWriter::new(tmp.reopen().map_err(err)?);
    for k in worlds(&c.dir)?.into_iter().chain(FILES.map(String::from)) {
        archive(&mut z, &c.dir, Path::new(&k)).map_err(err)?;
    }
    z.finish().map_err(err)?.sync_all().map_err(err)?;
    tmp.persist_noclobber(root.join(&name)).map_err(err)?;
    for old in list(c)?.into_iter().skip(c.backup_keep.max(1)) {
        fs::remove_file(root.join(old)).map_err(err)?;
    }
    Ok(name)
}
fn live(c: &ServerCfg, slug: &str) -> Result<String, String> {
    let result = send_command(&c.dir, "save-off")
        .and_then(|_| send_command(&c.dir, "save-all flush"))
        .and_then(|_| {
            std::thread::sleep(Duration::from_secs(2));
            snapshot(c, slug)
        });
    send_command(&c.dir, "save-on")
        .map_err(|e| format!("Confira o salvamento automático! Falha no save-on: {e}"))?;
    result
}
pub fn manual(c: &ServerCfg) -> Result<String, String> {
    let h = handle(&c.dir);
    let _lock = h
        .maintenance
        .try_lock()
        .map_err(|_| "Já há uma operação em andamento.")?;
    if matches!(h.state(), State::Online) {
        live(c, "manual")
    } else {
        offline(c)?;
        snapshot(c, "manual")
    }
}
pub(super) fn automatic(c: &ServerCfg, h: &Handle, online: bool) {
    let _lock = h.maintenance.lock().unwrap();
    let result = if online {
        live(c, "agendado")
    } else {
        snapshot(c, "desligamento")
    };
    match result {
        Ok(n) => h.note(&format!("Backup salvo: {n}")),
        Err(e) => h.note(&format!("Falha no backup: {e}")),
    }
}

// Keep originals on the same volume until all renames succeed.
pub(super) fn swap(dir: &Path, stage: &Path, names: &[String]) -> Result<(), String> {
    let old = tempdir_in(dir).map_err(err)?;
    let mut done = vec![];
    let result = (|| -> Result<(), String> {
        for n in names {
            let dest = dir.join(n);
            if !basename(n) {
                return Err("Caminho inválido.".into());
            }
            if plain(&dest)? {
                fs::rename(&dest, old.path().join(n)).map_err(err)?;
            }
            done.push(n);
            if plain(&stage.join(n))? {
                fs::rename(stage.join(n), dest).map_err(err)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        let mut failed = false;
        for n in done.into_iter().rev() {
            let dest = dir.join(n);
            let orig = old.path().join(n);
            if dest.exists() && fs::rename(&dest, stage.join(n)).is_err() {
                failed = true;
            }
            if orig.exists() && fs::rename(orig, dest).is_err() {
                failed = true;
            }
        }
        if failed {
            return Err(format!(
                "{e}. Os originais estão em {}",
                old.keep().display()
            ));
        }
        return Err(e);
    }
    Ok(())
}
pub fn restore_server_backup(c: &ServerCfg, name: &str) -> Result<String, String> {
    let h = handle(&c.dir);
    let _lock = h.maintenance.lock().unwrap();
    offline(c)?;
    if !list(c)?.iter().any(|n| n == name) {
        return Err("Backup não encontrado.".into());
    }
    let stage = tempdir_in(&c.dir).map_err(err)?;
    let dir = stage.path();
    let mut z =
        ZipArchive::new(File::open(c.dir.join(ROOT).join(name)).map_err(err)?).map_err(err)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(err)?;
        let rel = f.enclosed_name().ok_or("Caminho inválido no backup.")?;
        if !f.name().trim_end_matches('/').split('/').all(basename) || f.is_symlink() {
            return Err("Entrada insegura no backup.".into());
        }
        let dst = dir.join(rel);
        if f.is_dir() {
            fs::create_dir_all(dst).map_err(err)?;
        } else {
            fs::create_dir_all(dst.parent().unwrap()).map_err(err)?;
            std::io::copy(&mut f, &mut File::create_new(dst).map_err(err)?).map_err(err)?;
        }
    }
    drop(z);
    let mut names = worlds(dir)?;
    if !dir.join(&names[0]).is_dir() {
        return Err("O backup não contém o mundo principal.".into());
    }
    if names != worlds(&c.dir)? && names.iter().any(|n| c.dir.join(n).exists()) {
        return Err(
            "Já existe outro mundo com o nome deste backup. Confira level-name antes de restaurar."
                .into(),
        );
    }
    for entry in fs::read_dir(dir).map_err(err)? {
        let path = entry.map_err(err)?.path();
        let key = path.file_name().unwrap().to_string_lossy();
        if !(path.is_dir() && names.iter().any(|n| n == &key))
            && !(path.is_file() && FILES.contains(&key.as_ref()))
        {
            return Err("O backup contém arquivos inesperados.".into());
        }
    }
    names.extend(FILES.map(String::from));
    for n in &names {
        plain(&c.dir.join(n))?;
    }
    snapshot(c, "antes-de-restaurar")?;
    swap(&c.dir, dir, &names)?;
    Ok("Backup restaurado.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotate_and_restore() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let c = ServerCfg {
            dir: d.into(),
            backup_keep: 1,
            ..Default::default()
        };
        fs::write(d.join("server.properties"), "level-name=Ilha\n").unwrap();
        fs::create_dir(d.join("Ilha")).unwrap();
        for n in ["level.dat", "session.lock"] {
            fs::write(d.join("Ilha").join(n), "inicial").unwrap();
        }
        for suffix in ["_nether", "_the_end"] {
            fs::create_dir(d.join(format!("Ilha{suffix}"))).unwrap();
            fs::write(d.join(format!("Ilha{suffix}/data")), "dimensão").unwrap();
        }
        manual(&c).unwrap();
        let n = manual(&c).unwrap();
        assert_eq!(list(&c).unwrap(), [n.clone()]);
        fs::write(d.join("Ilha/level.dat"), "novo").unwrap();
        fs::remove_file(d.join("Ilha_nether/data")).unwrap();
        fs::remove_file(d.join("Ilha_the_end/data")).unwrap();
        handle(d).running.store(true, Ordering::SeqCst);
        assert!(restore_server_backup(&c, &n).is_err());
        handle(d).running.store(false, Ordering::SeqCst);
        restore_server_backup(&c, &n).unwrap();
        assert_eq!(
            fs::read_to_string(d.join("Ilha/level.dat")).unwrap(),
            "inicial"
        );
        assert!(!d.join("Ilha/session.lock").exists());
        assert!(d.join("Ilha_nether/data").exists());
        assert!(d.join("Ilha_the_end/data").exists());
        assert!(list(&c).unwrap()[0].contains("antes-de-restaurar"));
    }
    #[test]
    fn rejects_traversal_and_rolls_back() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        fs::write(d.join("server.properties"), "level-name=../fora").unwrap();
        assert!(worlds(d).is_err());
        let stage = tempdir_in(d).unwrap();
        fs::write(d.join("ops.json"), "original").unwrap();
        fs::write(stage.path().join("ops.json"), "alterado").unwrap();
        assert!(swap(d, stage.path(), &["ops.json".into(), "../fora".into()]).is_err());
        assert_eq!(fs::read_to_string(d.join("ops.json")).unwrap(), "original");
    }
    #[test]
    fn legacy_defaults() {
        let c: ServerCfg = serde_json::from_str("{}").unwrap();
        assert_eq!(c.backup_keep, 8);
        assert_eq!(c.backup_interval_mins, 0);
    }
}
