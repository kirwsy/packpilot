//! Prepare on the profile's filesystem. No original is discarded until all
//! replacements are in place. Keep recovery files if rollback itself fails.
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::io;

// Release explicitly before close: a concurrent process spawn can temporarily
// retain a descriptor for the same open file description on Unix.
pub(crate) struct ProfileLock(File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) fn lock(root: &Path) -> Result<ProfileLock, String> {
    if !root.is_dir() {
        return Err("Pasta do perfil não encontrada.".into());
    }
    let dir = super::backups_dir(root);
    fs::create_dir_all(&dir).map_err(|e| format!("Erro na pasta de backups: {e}"))?;
    let file = File::options().create(true).truncate(false).write(true).read(true)
        .open(dir.join("operation.lock")).map_err(|e| format!("Erro ao reservar o perfil: {e}"))?;
    file.try_lock().map_err(|e| format!("Perfil ocupado. Tente novamente depois da operação atual. {e}"))?;
    Ok(ProfileLock(file))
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
        let dir = super::backups_dir(root).join(format!("work-{}-{}", std::process::id(), crate::storage::now_secs()));
        fs::create_dir(&dir).map_err(|e| format!("Erro ao preparar a operação: {e}"))?;
        Ok(Self { root: root.into(), dir, _lock: guard, keep: false })
    }

    pub(crate) fn snapshot(&self, label: &str) -> Result<super::SnapshotInfo, String> {
        super::create_locked(&self.root, label)
    }

    pub(crate) fn prepare(&self, rel: &str) -> Result<PathBuf, String> {
        if rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.contains(['\\', ':']) || p.ends_with([' ', '.'])) {
            return Err(format!("Caminho inválido no pack: {rel}"));
        }
        let path = self.dir.join("new").join(rel);
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| format!("Erro preparando {rel}: {e}"))?;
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
                return Err(io::Error::other(format!("Pasta inválida: {}", path.display())));
            }
        }
        Ok(self.root.join(rel))
    }

    pub(crate) fn commit(mut self, remove: &[String], install: &[String], overwrite: bool) -> Result<(), String> {
        let mut saved = Vec::new();
        let mut installed = Vec::new();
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
            self.keep = failed;
            if failed {
                return Err(format!("Falha ao desfazer a operação. Arquivos para recuperação em {}. {e}", self.dir.display()));
            }
            return Err(format!("Alterações canceladas. Arquivos originais preservados. {e}"));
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
