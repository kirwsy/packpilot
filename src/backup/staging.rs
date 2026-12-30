//! Prepare on the profile's filesystem. No original is discarded until all
//! replacements are in place. Keep recovery files if rollback itself fails.
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

// Release explicitly before close: a concurrent process spawn can temporarily
// retain a descriptor for the same open file description on Unix.
pub(crate) struct ProfileLock(File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn reserve(root: &Path) -> Result<ProfileLock, String> {
    if !root.is_dir() {
        return Err("Pasta do perfil não encontrada.".into());
    }
    let dir = super::backups_dir(root);
    fs::create_dir_all(&dir).map_err(|e| format!("Erro na pasta de backups: {e}"))?;
    crate::packs::plain(&dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(dir.join("operation.lock"))
        .map_err(|e| format!("Erro ao reservar o perfil: {e}"))?;
    file.try_lock()
        .map_err(|e| format!("Perfil ocupado. Tente novamente depois da operação atual. {e}"))?;
    Ok(ProfileLock(file))
}

const PENDING: &str = "pending.json";

pub(super) fn validate(rel: &str) -> Result<(), String> {
    if rel.split('/').any(|p| {
        p.is_empty()
            || p == "."
            || p == ".."
            || p.contains(['\\', ':', '\0'])
            || p.ends_with([' ', '.'])
            || p.eq_ignore_ascii_case(super::BACKUP_DIR_NAME)
    }) {
        return Err(format!("Caminho inválido no pack: {rel}"));
    }
    Ok(())
}

fn pending(root: &Path) -> Result<Option<PathBuf>, String> {
    let base = super::backups_dir(root);
    if !base.try_exists().map_err(err)? {
        return Ok(None);
    }
    crate::packs::plain(&base)?;
    for entry in fs::read_dir(base).map_err(err)? {
        let entry = entry.map_err(err)?;
        if entry.file_name().to_string_lossy().starts_with("work-")
            && crate::packs::plain(&entry.path())?.is_dir()
            && entry.path().join(PENDING).try_exists().map_err(err)?
        {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn interrupted(root: &Path) -> bool {
    matches!(pending(root), Ok(Some(_)))
        && reserve(root).is_ok_and(|_guard| matches!(pending(root), Ok(Some(_))))
}

pub(crate) fn lock(root: &Path) -> Result<ProfileLock, String> {
    let guard = reserve(root)?;
    if let Some(dir) = pending(root)? {
        return Err(format!(
            "Operação interrompida. Recupere o perfil antes de continuar. {}",
            dir.display()
        ));
    }
    Ok(guard)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Entry {
    path: String,
    before: Option<String>,
    after: Option<String>,
}

fn digest(p: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
        Ok(_) => crate::packs::hash(p).map(Some),
    }
}

fn checked(base: &Path, rel: &str) -> Result<PathBuf, String> {
    validate(rel)?;
    let mut path = base.to_owned();
    for part in rel.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                crate::packs::plain(&path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(err(e)),
        }
    }
    Ok(base.join(rel))
}

pub(crate) fn recover(root: &Path) -> Result<(), String> {
    let _guard = reserve(root)?;
    let Some(dir) = pending(root)? else {
        return Ok(());
    };
    let journal = dir.join(PENDING);
    crate::packs::plain(&journal)?;
    let entries: Vec<Entry> =
        serde_json::from_reader(File::open(&journal).map_err(err)?).map_err(err)?;
    let mut moves = Vec::new();
    // Validate the entire plan before moving anything. A user edit after a crash
    // must never be mistaken for a replacement made by this transaction.
    for item in &entries {
        let dest = checked(root, &item.path)?;
        let old = checked(&dir, &format!("old/{}", item.path))?;
        let new = checked(&dir, &format!("new/{}", item.path))?;
        let current = digest(&dest)?;
        if current == item.before {
            continue;
        }
        if digest(&old)? != item.before
            || (current.is_some() && (current != item.after || new.try_exists().map_err(err)?))
        {
            return Err(format!(
                "Arquivo alterado após interrupção: {}. Confira {}",
                item.path,
                dir.display()
            ));
        }
        moves.push((dest, old, new, current.is_some(), item.before.is_some()));
    }
    for (dest, old, new, installed, restore) in moves {
        if installed {
            fs::create_dir_all(new.parent().unwrap()).map_err(err)?;
            fs::rename(&dest, &new).map_err(err)?;
        }
        if restore {
            fs::rename(old, dest).map_err(err)?;
        }
    }
    fs::rename(&journal, dir.join("recovered.json")).map_err(err)?;
    // Preserve displaced files for inspection after a manual recovery.
    Ok(())
}

pub(crate) struct Stage {
    root: PathBuf,
    dir: PathBuf,
    _lock: ProfileLock,
    keep: bool,
}

impl Stage {
    pub(crate) fn new(root: &Path) -> Result<Self, String> {
        let guard = lock(root)?;
        let dir = tempfile::Builder::new()
            .prefix("work-")
            .tempdir_in(super::backups_dir(root))
            .map_err(|e| format!("Erro ao preparar a operação: {e}"))?
            .keep();
        Ok(Self {
            root: root.into(),
            dir,
            _lock: guard,
            keep: false,
        })
    }

    pub(crate) fn snapshot(&self, label: &str) -> Result<super::SnapshotInfo, String> {
        super::create_locked(&self.root, label)
    }

    pub(crate) fn prepare(&self, rel: &str) -> Result<PathBuf, String> {
        validate(rel)?;
        let path = self.dir.join("new").join(rel);
        fs::create_dir_all(path.parent().unwrap())
            .map_err(|e| format!("Erro preparando {rel}: {e}"))?;
        Ok(path)
    }

    // Reject linked directories, including junctions on Windows. Check each
    // parent before creating the next one, never write through a link.
    fn destination(&self, rel: &str) -> io::Result<PathBuf> {
        let mut path = self.root.clone();
        let mut parts = rel.split('/');
        parts.next_back();
        for part in parts {
            path.push(part);
            if !path.try_exists()? {
                fs::create_dir(&path)?;
            }
            let meta = fs::symlink_metadata(&path)?;
            #[cfg(windows)]
            let linked = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
            #[cfg(not(windows))]
            let linked = meta.is_symlink();
            if linked || !meta.is_dir() {
                return Err(io::Error::other(format!(
                    "Pasta inválida: {}",
                    path.display()
                )));
            }
        }
        Ok(self.root.join(rel))
    }

    fn journal(&self, remove: &[String], install: &[String]) -> Result<(), String> {
        use std::collections::BTreeSet;
        let incoming: BTreeSet<_> = install.iter().collect();
        let mut entries = Vec::new();
        for path in remove.iter().chain(install).collect::<BTreeSet<_>>() {
            let before = digest(&checked(&self.root, path)?)?;
            let after = if incoming.contains(path) {
                Some(crate::packs::hash(&self.dir.join("new").join(path))?)
            } else {
                None
            };
            entries.push(Entry {
                path: path.clone(),
                before,
                after,
            });
        }
        let json = serde_json::to_vec(&entries).map_err(err)?;
        crate::storage::atomic_write(&self.dir.join(PENDING), &json).map_err(err)
    }

    pub(crate) fn commit(
        mut self,
        remove: &[String],
        install: &[String],
        overwrite: bool,
    ) -> Result<(), String> {
        let mut saved = Vec::new();
        let mut installed = Vec::new();
        self.journal(remove, install)?;
        self.keep = true;
        let result = (|| -> io::Result<()> {
            for rel in remove.iter().chain(install) {
                let dst = self.destination(rel)?;
                if !dst.try_exists()? {
                    continue;
                }
                if !fs::symlink_metadata(&dst)?.is_file() || (!overwrite && !remove.contains(rel)) {
                    return Err(io::Error::other(format!("Destino ocupado: {rel}")));
                }
                let old = self.dir.join("old").join(rel);
                fs::create_dir_all(old.parent().unwrap())?;
                fs::rename(&dst, &old).map_err(|e| io::Error::other(format!("{rel}: {e}")))?;
                saved.push((dst, old));
            }
            for rel in install {
                let dst = self.destination(rel)?;
                fs::rename(self.dir.join("new").join(rel), &dst)
                    .map_err(|e| io::Error::other(format!("{rel}: {e}")))?;
                installed.push(dst);
            }
            fs::rename(self.dir.join(PENDING), self.dir.join("complete.json"))?;
            Ok(())
        })();
        if let Err(e) = result {
            let mut failed = false;
            for path in installed.iter().rev() {
                failed |= fs::remove_file(path).is_err();
            }
            for (dst, old) in saved.iter().rev() {
                failed |= fs::rename(old, dst).is_err();
            }
            if !failed {
                failed =
                    fs::rename(self.dir.join(PENDING), self.dir.join("rolled-back.json")).is_err();
            }
            self.keep = failed;
            if failed {
                return Err(format!(
                    "Falha ao desfazer a operação. Arquivos para recuperação em {}. {e}",
                    self.dir.display()
                ));
            }
            return Err(format!(
                "Alterações canceladas. Arquivos originais preservados. {e}"
            ));
        }
        self.keep = false;
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Simulate a process exiting after saving two originals, installing a new
    // file and replacing another, but before writing the completion marker.
    fn interrupt(root: &Path) {
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods/a.jar"), b"before").unwrap();
        fs::write(root.join("mods/b.jar"), b"saved").unwrap();
        let mut stage = Stage::new(root).unwrap();
        let names = ["mods/a.jar".into(), "mods/new.jar".into()];
        fs::write(stage.prepare("mods/a.jar").unwrap(), b"replacement").unwrap();
        fs::write(stage.prepare("mods/new.jar").unwrap(), b"new").unwrap();
        stage.journal(&["mods/b.jar".into()], &names).unwrap();
        assert!(!interrupted(root), "live transaction must not prompt");
        fs::create_dir_all(stage.dir.join("old/mods")).unwrap();
        for name in ["mods/a.jar", "mods/b.jar"] {
            fs::rename(root.join(name), stage.dir.join("old").join(name)).unwrap();
        }
        for name in names {
            fs::rename(stage.dir.join("new").join(&name), root.join(&name)).unwrap();
        }
        stage.keep = true;
    }

    #[test]
    fn recovery_is_repeatable_and_blocks_concurrent_changes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        interrupt(root);
        assert!(interrupted(root));
        assert!(Stage::new(root).is_err());
        recover(root).unwrap();
        recover(root).unwrap();
        assert!(!interrupted(root));
        assert_eq!(fs::read(root.join("mods/a.jar")).unwrap(), b"before");
        assert_eq!(fs::read(root.join("mods/b.jar")).unwrap(), b"saved");
        assert!(!root.join("mods/new.jar").exists());
        assert!(Stage::new(root).is_ok());
    }

    #[test]
    fn recovery_stops_before_overwriting_manual_edits() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        interrupt(root);
        fs::write(root.join("mods/new.jar"), b"edited").unwrap();
        assert!(recover(root).is_err());
        assert!(interrupted(root));
        assert_eq!(fs::read(root.join("mods/new.jar")).unwrap(), b"edited");
        assert_eq!(fs::read(root.join("mods/a.jar")).unwrap(), b"replacement");
        assert!(!root.join("mods/b.jar").exists());
    }

    #[test]
    fn invalid_journal_never_modifies_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        interrupt(root);
        let file = pending(root).unwrap().unwrap().join(PENDING);
        for bytes in ["[", r#"[{"path":"../outside","before":null,"after":null}]"#] {
            fs::write(&file, bytes).unwrap();
            assert!(recover(root).is_err());
            assert_eq!(fs::read(root.join("mods/a.jar")).unwrap(), b"replacement");
        }
    }
}
