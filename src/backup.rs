//! Fast profile snapshot backups & 1-click restore for Packpilot.
//!
//! Saves `mods/`, `config/`, `defaultconfigs/`, `options.txt`, and `shaderpacks/*.txt`
//! into `<game_dir>/.packpilot-backups/<id>.zip` so big changes (like updating mods or
//! trying new packs) can be undone with 1 click — without ever touching `saves/` worlds.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const BACKUP_DIR_NAME: &str = ".packpilot-backups";
const MAX_SNAPSHOTS: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: String,
    pub label: String,
    pub created_unix: u64,
    pub mod_count: usize,
    pub size_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct RestoreResult {
    pub label: String,
    pub restored_mods: usize,
    pub restored_files: usize,
}

fn backups_dir(game_dir: &Path) -> PathBuf {
    game_dir.join(BACKUP_DIR_NAME)
}

fn safe_slug(label: &str) -> String {
    let s: String = label
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "ponto".into()
    } else {
        trimmed.chars().take(28).collect()
    }
}

/// Create a snapshot zip of mods + configs for `game_dir`. Leaves `saves/` completely untouched.
pub fn create_snapshot(game_dir: &Path, label: &str) -> Result<SnapshotInfo, String> {
    if !game_dir.is_dir() {
        return Err("Pasta do perfil não encontrada.".into());
    }
    let dir = backups_dir(game_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Não consegui criar a pasta de backups: {e}"))?;

    let now = crate::storage::now_secs();
    let label_clean = if label.trim().is_empty() {
        "Backup manual".to_string()
    } else {
        label.trim().to_string()
    };
    let mut id = format!("{now}-{}", safe_slug(&label_clean));
    if dir.join(format!("{id}.zip")).exists() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_millis())
            .unwrap_or(0);
        id = format!("{id}-{nanos}");
    }
    let zip_path = dir.join(format!("{id}.zip"));
    let tmp_path = dir.join(format!("{id}.zip.tmp"));

    let file = File::create(&tmp_path).map_err(|e| format!("Não consegui criar o arquivo de backup: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut mod_count = 0usize;
    let mods_dir = game_dir.join("mods");
    if mods_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&mods_dir) {
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            entries.sort();
            for p in entries {
                let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
                let low = name.to_lowercase();
                if low.ends_with(".jar") || low.ends_with(".jar.disabled") {
                    add_file_to_zip(&mut zip, &p, &format!("mods/{name}"), stored)?;
                    mod_count += 1;
                }
            }
        }
    }

    for sub in ["config", "defaultconfigs"] {
        let sub_dir = game_dir.join(sub);
        if sub_dir.is_dir() {
            add_tree_to_zip(&mut zip, &sub_dir, sub, deflated)?;
        }
    }

    let options_txt = game_dir.join("options.txt");
    if options_txt.is_file() {
        add_file_to_zip(&mut zip, &options_txt, "options.txt", deflated)?;
    }

    let sp_dir = game_dir.join("shaderpacks");
    if sp_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&sp_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        if name.to_lowercase().ends_with(".txt") && !name.ends_with(".modbot-backup") {
                            add_file_to_zip(&mut zip, &p, &format!("shaderpacks/{name}"), deflated)?;
                        }
                    }
                }
            }
        }
    }

    zip.finish().map_err(|e| format!("Erro ao finalizar o backup: {e}"))?;
    std::fs::rename(&tmp_path, &zip_path).map_err(|e| format!("Não consegui salvar o backup: {e}"))?;

    let size_bytes = std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
    let info = SnapshotInfo {
        id: id.clone(),
        label: label_clean,
        created_unix: now,
        mod_count,
        size_bytes,
    };
    if let Ok(meta_txt) = serde_json::to_string_pretty(&info) {
        let _ = std::fs::write(dir.join(format!("{id}.json")), meta_txt);
    }

    prune_old_snapshots(game_dir);
    Ok(info)
}

fn add_file_to_zip(zip: &mut ZipWriter<File>, src: &Path, zip_name: &str, opts: SimpleFileOptions) -> Result<(), String> {
    let mut f = File::open(src).map_err(|e| format!("Erro lendo {}: {e}", src.display()))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| format!("Erro lendo {}: {e}", src.display()))?;
    zip.start_file(zip_name, opts).map_err(|e| format!("Erro gravando {zip_name} no backup: {e}"))?;
    zip.write_all(&buf).map_err(|e| format!("Erro gravando {zip_name} no backup: {e}"))?;
    Ok(())
}

fn add_tree_to_zip(zip: &mut ZipWriter<File>, dir: &Path, prefix: &str, opts: SimpleFileOptions) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else { continue };
        if name.ends_with(".modbot-tmp") {
            continue;
        }
        let rel = format!("{prefix}/{name}");
        if p.is_dir() {
            add_tree_to_zip(zip, &p, &rel, opts)?;
        } else if p.is_file() {
            // Skip unexpectedly huge binary files in config/ (>20 MB)
            if p.metadata().map(|m| m.len()).unwrap_or(0) <= 20 * 1024 * 1024 {
                add_file_to_zip(zip, &p, &rel, opts)?;
            }
        }
    }
    Ok(())
}

/// List available snapshots for `game_dir`, newest first.
pub fn list_snapshots(game_dir: &Path) -> Vec<SnapshotInfo> {
    let dir = backups_dir(game_dir);
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(txt) = std::fs::read_to_string(&p) else { continue };
        let Ok(info) = serde_json::from_str::<SnapshotInfo>(&txt) else { continue };
        if dir.join(format!("{}.zip", info.id)).is_file() {
            out.push(info);
        }
    }
    out.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then_with(|| b.id.cmp(&a.id)));
    out
}

fn prune_old_snapshots(game_dir: &Path) {
    let snaps = list_snapshots(game_dir);
    for old in snaps.into_iter().skip(MAX_SNAPSHOTS) {
        let _ = delete_snapshot(game_dir, &old.id);
    }
}

pub fn delete_snapshot(game_dir: &Path, snapshot_id: &str) -> Result<(), String> {
    if !crate::minecraft::safe_basename(snapshot_id) {
        return Err("ID de backup inválido.".into());
    }
    let dir = backups_dir(game_dir);
    let _ = std::fs::remove_file(dir.join(format!("{snapshot_id}.zip")));
    let _ = std::fs::remove_file(dir.join(format!("{snapshot_id}.json")));
    Ok(())
}

/// Restore a saved snapshot (`mods/` + `config/` + `options.txt`), leaving `saves/` worlds completely untouched.
pub fn restore_snapshot(game_dir: &Path, snapshot_id: &str) -> Result<RestoreResult, String> {
    if !crate::minecraft::safe_basename(snapshot_id) {
        return Err("ID de backup inválido.".into());
    }
    let dir = backups_dir(game_dir);
    let zip_path = dir.join(format!("{snapshot_id}.zip"));
    if !zip_path.is_file() {
        return Err("Arquivo do backup não foi encontrado.".into());
    }
    let label = std::fs::read_to_string(dir.join(format!("{snapshot_id}.json")))
        .ok()
        .and_then(|t| serde_json::from_str::<SnapshotInfo>(&t).ok())
        .map(|s| s.label)
        .unwrap_or_else(|| snapshot_id.to_string());

    let file = File::open(&zip_path).map_err(|e| format!("Não consegui abrir o backup: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Backup corrompido: {e}"))?;

    // Clear existing mods (.jar / .jar.disabled) before restoring the snapshot's exact mod set
    let mods_dir = game_dir.join("mods");
    if mods_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&mods_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
                        let low = n.to_lowercase();
                        if low.ends_with(".jar") || low.ends_with(".jar.disabled") {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }

    let mut restored_mods = 0usize;
    let mut restored_files = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Erro lendo entrada do backup: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let rel = entry.name().replace('\\', "/");
        // Strictly allow only safe relative paths under mods/, config/, defaultconfigs/, shaderpacks/, or options.txt
        let allowed = rel == "options.txt"
            || rel.starts_with("mods/")
            || rel.starts_with("config/")
            || rel.starts_with("defaultconfigs/")
            || rel.starts_with("shaderpacks/");
        if !allowed || rel.contains("..") || rel.starts_with('/') {
            continue;
        }
        let dst = game_dir.join(&rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Erro criando pasta: {e}"))?;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(|e| format!("Erro extraindo {rel}: {e}"))?;
        std::fs::write(&dst, &buf).map_err(|e| format!("Erro gravando {rel}: {e}"))?;
        if rel.starts_with("mods/") {
            restored_mods += 1;
        }
        restored_files += 1;
    }

    Ok(RestoreResult {
        label,
        restored_mods,
        restored_files,
    })
}

/// Format a unix timestamp into a clean human-readable relative age in Portuguese.
pub fn format_age(created_unix: u64) -> String {
    let now = crate::storage::now_secs();
    let diff = now.saturating_sub(created_unix);
    if diff < 60 {
        "agora mesmo".into()
    } else if diff < 3600 {
        format!("há {} min", diff / 60)
    } else if diff < 86400 {
        format!("há {} h", diff / 3600)
    } else {
        format!("há {} dia(s)", diff / 86400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_create_list_and_restore_preserves_worlds() {
        let root = std::env::temp_dir().join(format!("pp-backup-test-{}", crate::storage::now_secs()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::create_dir_all(root.join("saves").join("MeuMundo")).unwrap();

        std::fs::write(root.join("mods").join("sodium-0.5.jar"), b"old-sodium").unwrap();
        std::fs::write(root.join("config").join("test.toml"), "fov = 90\n").unwrap();
        std::fs::write(root.join("saves").join("MeuMundo").join("level.dat"), b"world-data").unwrap();

        let snap = create_snapshot(&root, "Antes de testar").unwrap();
        assert_eq!(snap.mod_count, 1);
        assert_eq!(list_snapshots(&root).len(), 1);

        // Mutate profile: remove sodium, add a broken mod, change config, modify world
        std::fs::remove_file(root.join("mods").join("sodium-0.5.jar")).unwrap();
        std::fs::write(root.join("mods").join("broken-mod.jar"), b"crash").unwrap();
        std::fs::write(root.join("config").join("test.toml"), "fov = 30\n").unwrap();
        std::fs::write(root.join("saves").join("MeuMundo").join("level.dat"), b"world-progress-newer").unwrap();

        let res = restore_snapshot(&root, &snap.id).unwrap();
        assert_eq!(res.restored_mods, 1);
        assert!(root.join("mods").join("sodium-0.5.jar").is_file());
        assert!(!root.join("mods").join("broken-mod.jar").exists());
        assert_eq!(std::fs::read_to_string(root.join("config").join("test.toml")).unwrap(), "fov = 90\n");
        // Crucial: world progress is NEVER rolled back or touched!
        assert_eq!(std::fs::read(root.join("saves").join("MeuMundo").join("level.dat")).unwrap(), b"world-progress-newer");

        let _ = std::fs::remove_dir_all(&root);
    }
}
