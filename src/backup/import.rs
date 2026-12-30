//! Isolate all network and ZIP work from the selected launcher profile.
use super::Stage;
use crate::packs::{hash, plain};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct Import(tempfile::TempDir);

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Import {
    pub fn new() -> Result<Self, String> {
        tempfile::Builder::new()
            .prefix("packpilot-import-")
            .tempdir()
            .map(Self)
            .map_err(err)
    }

    pub fn file(&self, rel: &str) -> Result<PathBuf, String> {
        super::staging::validate(rel)?;
        let path = self.0.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
        Ok(path)
    }

    pub fn dir(&self, sub: &str) -> Result<PathBuf, String> {
        let dir = self.0.path().join(sub);
        fs::create_dir_all(&dir).map_err(err)?;
        Ok(dir)
    }

    /// Keep existing user files, including per-world data, on re-import.
    /// A new pack may still supply defaults and a prebuilt world.
    pub fn apply(self, root: &Path) -> Result<(), String> {
        let stage = Stage::new(root)?;
        let mut dirs = vec![self.0.path().to_owned()];
        let mut paths = Vec::new();
        let mut replacing = false;
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).map_err(err)? {
                let src = entry.map_err(err)?.path();
                if plain(&src)?.is_dir() {
                    dirs.push(src);
                    continue;
                }
                let rel = src
                    .strip_prefix(self.0.path())
                    .map_err(err)?
                    .to_str()
                    .ok_or("Nome de arquivo inválido.")?
                    .replace('\\', "/");
                super::staging::validate(&rel)?;
                let mut parts = rel.split('/');
                let top = parts.next().unwrap().to_ascii_lowercase();
                if top == "saves" {
                    let world = parts.next().ok_or("Mundo inválido.")?;
                    if root.join("saves").join(world).try_exists().map_err(err)? {
                        continue;
                    }
                }
                let current = root.join(&rel);
                if current.try_exists().map_err(err)? {
                    // Do not overwrite hand-edited options, scripts, keys or configs.
                    if !matches!(top.as_str(), "mods" | "resourcepacks" | "shaderpacks")
                        || !matches!(
                            src.extension().and_then(|s| s.to_str()),
                            Some("jar" | "zip")
                        )
                        || hash(&src)? == hash(&current)?
                    {
                        continue;
                    }
                    replacing = true;
                }
                let dst = stage.prepare(&rel)?;
                if fs::rename(&src, &dst).is_err() {
                    fs::copy(&src, &dst).map_err(err)?;
                    if hash(&src)? != hash(&dst)? {
                        return Err(format!("Cópia incompleta: {rel}"));
                    }
                }
                paths.push(rel);
            }
        }
        if paths.is_empty() {
            return Ok(());
        }
        if replacing {
            stage.snapshot("Antes da reimportação")?;
        }
        paths.sort();
        stage.commit(&[], &paths, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reimport_preserves_user_data_and_can_restore_a_mod() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let import = Import::new().unwrap();
        for rel in [
            "config/a.toml",
            "options.txt",
            "mods/old.jar",
            "saves/base/level.dat",
        ] {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"original").unwrap();
            fs::write(import.file(rel).unwrap(), b"replacement").unwrap();
        }
        fs::write(import.file("saves/base/region/new.mca").unwrap(), b"region").unwrap();
        fs::write(import.file("config/new.txt").unwrap(), b"default").unwrap();
        assert!(import.file(".packpilot-backups/operation.lock").is_err());
        assert!(import.file("../outside").is_err());
        import.apply(root).unwrap();
        for rel in ["config/a.toml", "options.txt", "saves/base/level.dat"] {
            assert_eq!(fs::read(root.join(rel)).unwrap(), b"original");
        }
        assert!(!root.join("saves/base/region/new.mca").exists());
        assert_eq!(fs::read(root.join("config/new.txt")).unwrap(), b"default");
        assert_eq!(fs::read(root.join("mods/old.jar")).unwrap(), b"replacement");
        let snapshot = crate::backup::list_snapshots(root).remove(0);
        crate::backup::restore_snapshot(root, &snapshot.id).unwrap();
        assert_eq!(fs::read(root.join("mods/old.jar")).unwrap(), b"original");
    }
}
