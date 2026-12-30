//! Fast profile snapshot backups & 1-click restore for Packpilot.
//!
//! Saves `mods/`, `config/`, `defaultconfigs/`, `options.txt`, and `shaderpacks/*.txt`
//! into `<game_dir>/.packpilot-backups/<id>.zip` so big changes (like updating mods or
//! trying new packs) can be undone with 1 click — without ever touching `saves/` worlds.
//!
//! Files the app removes (mods, shaders, textures) aren't deleted either: they move to
//! `<game_dir>/.packpilot-backups/removed/<id>/` and can be put back (`set_aside`, `restore_removal`).

use serde::{Deserialize, Serialize};
use std::fs::File;
#[cfg(test)]
use std::io::Write;
mod staging;
mod import;
pub(crate) use import::Import;
pub(crate) use staging::{interrupted, lock as lock_profile, recover, Stage};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const BACKUP_DIR_NAME: &str = ".packpilot-backups";
const MAX_SNAPSHOTS: usize = 8;
const REMOVED_DIR_NAME: &str = "removed";
const REMOVED_MANIFEST: &str = "removed.json";
const MAX_REMOVALS: usize = 20;
const REMOVAL_MIN_AGE_SECS: u64 = 7 * 24 * 60 * 60;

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
    let _lock = staging::lock(game_dir)?;
    create_locked(game_dir, label)
}

fn paths(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = std::fs::read_dir(dir)
        .and_then(|rd| rd.map(|e| e.map(|entry| entry.path())).collect::<std::io::Result<Vec<_>>>())
        .map_err(|e| format!("Não consegui listar {}: {e}", dir.display()))?;
    paths.sort();
    Ok(paths)
}

fn mods(game_dir: &Path) -> Result<Vec<String>, String> {
    let dir = game_dir.join("mods");
    let mut out = Vec::new();
    if dir.try_exists().map_err(|e| e.to_string())? {
        for p in paths(&dir)? {
            let name = p.file_name().and_then(|n| n.to_str()).ok_or("Nome de mod inválido.")?;
            let low = name.to_lowercase();
            if low.ends_with(".jar") || low.ends_with(".jar.disabled") {
                if !p.is_file() {
                    return Err(format!("Não consegui ler {name}."));
                }
                out.push(format!("mods/{name}"));
            }
        }
    }
    Ok(out)
}

fn create_locked(game_dir: &Path, label: &str) -> Result<SnapshotInfo, String> {
    let dir = backups_dir(game_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Não consegui criar a pasta de backups: {e}"))?;

    let now = crate::storage::now_secs();
    let label_clean = if label.trim().is_empty() {
        "Backup manual".to_string()
    } else {
        label.trim().to_string()
    };
    let base = format!("{now}-{}", safe_slug(&label_clean));
    let mut id = base.clone();
    let mut suffix = 0;
    while ["zip", "zip.tmp", "json"].iter().any(|ext| dir.join(format!("{id}.{ext}")).exists()) {
        suffix += 1;
        id = format!("{base}-{suffix}");
    }
    let zip_path = dir.join(format!("{id}.zip"));
    let tmp_path = dir.join(format!("{id}.zip.tmp"));
    let file = File::create_new(&tmp_path).map_err(|e| format!("Não consegui criar o arquivo de backup: {e}"))?;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
    }
    let _temp = Temp(tmp_path.clone());
    let mut zip = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let files = mods(game_dir)?;
    let mod_count = files.len();
    for rel in files {
        add_file_to_zip(&mut zip, &game_dir.join(&rel), &rel, stored)?;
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
    if sp_dir.try_exists().map_err(|e| e.to_string())? {
        for p in paths(&sp_dir)? {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.to_lowercase().ends_with(".txt") && p.is_file() {
                    add_file_to_zip(&mut zip, &p, &format!("shaderpacks/{name}"), deflated)?;
                }
            }
        }
    }

    zip.finish().map_err(|e| format!("Erro ao finalizar o backup: {e}"))?
        .sync_all().map_err(|e| format!("Erro ao gravar o backup: {e}"))?;
    std::fs::rename(&tmp_path, &zip_path).map_err(|e| format!("Não consegui salvar o backup: {e}"))?;

    let size_bytes = std::fs::metadata(&zip_path).map_err(|e| format!("Erro conferindo backup: {e}"))?.len();
    let info = SnapshotInfo {
        id: id.clone(),
        label: label_clean,
        created_unix: now,
        mod_count,
        size_bytes,
    };
    let meta_txt = serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?;
    crate::storage::atomic_write(&dir.join(format!("{id}.json")), meta_txt.as_bytes())
        .map_err(|e| format!("Não consegui registrar o backup: {e}"))?;

    prune_old_snapshots(game_dir);
    Ok(info)
}

fn add_file_to_zip(zip: &mut ZipWriter<File>, src: &Path, zip_name: &str, opts: SimpleFileOptions) -> Result<(), String> {
    let mut f = File::open(src).map_err(|e| format!("Erro lendo {}: {e}", src.display()))?;
    zip.start_file(zip_name, opts).map_err(|e| format!("Erro gravando {zip_name} no backup: {e}"))?;
    std::io::copy(&mut f, zip).map_err(|e| format!("Erro copiando {zip_name}: {e}"))?;
    Ok(())
}

fn add_tree_to_zip(zip: &mut ZipWriter<File>, dir: &Path, prefix: &str, opts: SimpleFileOptions) -> Result<(), String> {
    for p in paths(dir)? {
        if p.is_symlink() { continue; }
        let name = p.file_name().and_then(|n| n.to_str()).ok_or("Nome de configuração inválido.")?;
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
    let Ok(notes) = crate::packs::load(game_dir) else { return };
    for old in snaps.into_iter().skip(MAX_SNAPSHOTS).filter(|s| s.id != notes.good) {
        let _ = delete_locked(game_dir, &old.id);
    }
}

pub fn delete_snapshot(game_dir: &Path, snapshot_id: &str) -> Result<(), String> {
    let _lock = lock_profile(game_dir)?;
    if crate::packs::load(game_dir)?.good == snapshot_id {
        return Err("Marque outra sessão funcional antes de apagar esta.".into());
    }
    delete_locked(game_dir, snapshot_id)
}

fn delete_locked(game_dir: &Path, snapshot_id: &str) -> Result<(), String> {
    if !crate::minecraft::safe_basename(snapshot_id) {
        return Err("ID de backup inválido.".into());
    }
    let dir = backups_dir(game_dir);
    std::fs::remove_file(dir.join(format!("{snapshot_id}.zip"))).map_err(|e| format!("Erro excluindo backup: {e}"))?;
    std::fs::remove_file(dir.join(format!("{snapshot_id}.json"))).map_err(|e| format!("Erro excluindo registro: {e}"))
}

#[derive(Default)]
pub struct SnapshotDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

impl SnapshotDiff {
    pub fn summary(&self) -> String {
        if self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty() {
            return "Nenhuma mudança nos mods.".into();
        }
        format!("Mods a restaurar: {} · a remover: {} · a alterar: {}",
            self.added.len(), self.removed.len(), self.changed.len())
    }
}

pub fn diff_snapshot(game_dir: &Path, snapshot_id: &str) -> Result<SnapshotDiff, String> {
    use std::collections::BTreeMap;
    use std::io::Read;
    if !crate::minecraft::safe_basename(snapshot_id) {
        return Err("ID de backup inválido.".into());
    }
    let path = backups_dir(game_dir).join(format!("{snapshot_id}.zip"));
    let mut zip = ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut saved = BTreeMap::new();
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        if entry.is_dir() { continue; }
        let rel = entry.name().replace('\\', "/");
        let Some(name) = rel.strip_prefix("mods/") else { continue };
        let low = name.to_lowercase();
        if !crate::minecraft::safe_basename(name) || !(low.ends_with(".jar") || low.ends_with(".jar.disabled"))
            || saved.insert(name.to_owned(), (entry.size(), entry.crc32())).is_some() {
            return Err(format!("Entrada de mod inválida: {name}"));
        }
    }
    let mut diff = SnapshotDiff::default();
    let mut buf = vec![0; 128 * 1024];
    for rel in mods(game_dir)? {
        let name = &rel["mods/".len()..];
        if let Some((size, crc)) = saved.remove(name) {
            let mut f = File::open(game_dir.join(&rel)).map_err(|e| e.to_string())?;
            if f.metadata().map_err(|e| e.to_string())?.len() == size {
                let mut hash = crc32fast::Hasher::new();
                loop {
                    let n = f.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 { break; }
                    hash.update(&buf[..n]);
                }
                if hash.finalize() == crc { continue; }
            }
            diff.changed.push(format!("{name} (conteúdo)"));
        } else {
            diff.removed.push(name.to_owned());
        }
    }
    // Match exact names first, even when a pack has both enabled and disabled copies.
    diff.removed.retain(|name| {
        let other = if name.to_ascii_lowercase().ends_with(".disabled") {
            name[..name.len() - ".disabled".len()].to_owned()
        } else { format!("{name}.disabled") };
        if saved.remove(&other).is_none() { return true; }
        diff.changed.push(format!("{name} → {other}"));
        false
    });
    diff.added = saved.into_keys().collect();
    Ok(diff)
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
    let stage = Stage::new(game_dir)?;
    let meta = std::fs::read(dir.join(format!("{snapshot_id}.json")))
        .map_err(|e| format!("Registro do backup indisponível: {e}"))?;
    let info: SnapshotInfo = serde_json::from_slice(&meta).map_err(|e| format!("Registro inválido: {e}"))?;
    if info.id != snapshot_id || zip_path.metadata().map_err(|e| e.to_string())?.len() != info.size_bytes {
        return Err("O arquivo não corresponde ao registro do backup.".into());
    }
    let label = info.label;
    let file = File::open(&zip_path).map_err(|e| format!("Não consegui abrir o backup: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Backup corrompido: {e}"))?;

    let mut restored_mods = 0;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Erro lendo entrada do backup: {e}"))?;
        if entry.is_dir() { continue; }
        let rel = entry.name().replace('\\', "/");
        let low = rel.to_lowercase();
        if let Some(name) = rel.strip_prefix("mods/") {
            if name.contains('/') || !(low.ends_with(".jar") || low.ends_with(".jar.disabled")) {
                return Err(format!("Mod inválido no backup: {rel}"));
            }
            restored_mods += 1;
        } else if rel != "options.txt" && !rel.starts_with("config/") && !rel.starts_with("defaultconfigs/")
            && !(rel.starts_with("shaderpacks/") && low.ends_with(".txt")) {
            return Err(format!("Arquivo inesperado no backup: {rel}"));
        }
        let mut dst = File::create_new(stage.prepare(&rel)?).map_err(|e| format!("Erro preparando {rel}: {e}"))?;
        let bytes = std::io::copy(&mut entry, &mut dst).map_err(|e| format!("Erro extraindo {rel}: {e}"))?;
        if bytes != entry.size() { return Err(format!("Arquivo incompleto: {rel}")); }
        dst.sync_all().map_err(|e| format!("Erro gravando {rel}: {e}"))?;
        files.push(rel);
    }
    if restored_mods != info.mod_count || files.is_empty() {
        return Err("Backup vazio ou com quantidade de mods incorreta.".into());
    }
    let restored_files = files.len();
    stage.commit(&mods(game_dir)?, &files, true)?;
    crate::packs::note(game_dir, format!("Restaurou {label}"))?;

    Ok(RestoreResult {
        label,
        restored_mods,
        restored_files,
    })
}

// ---------- removed files (can be brought back) ----------

/// What is known about one removal: written before the files move, so nothing is lost if the app
/// closes halfway.
#[derive(Serialize, Deserialize)]
struct RemovalManifest {
    created_unix: u64,
    /// The game folder the files came from: "mods", "shaderpacks" or "resourcepacks".
    folder: String,
}

/// Files taken out of a modpack in one go, still kept in its `.packpilot-backups/removed/`.
#[derive(Clone, Debug)]
pub struct RemovalInfo {
    pub id: String,
    pub created_unix: u64,
    pub folder: String,
    pub files: Vec<String>,
    pub size_bytes: u64,
}

impl RemovalInfo {
    /// "3 mods removidos", "1 textura removida".
    pub fn title(&self) -> String {
        let n = self.files.len();
        let (one, many) = match self.folder.as_str() {
            "mods" => ("mod removido", "mods removidos"),
            "shaderpacks" => ("shader removido", "shaders removidos"),
            _ => ("textura removida", "texturas removidas"),
        };
        format!("{n} {}", if n == 1 { one } else { many })
    }
}

#[derive(Clone, Debug, Default)]
pub struct RemovalOutcome {
    /// Where the files went; None when nothing was moved.
    pub id: Option<String>,
    pub removed: Vec<String>,
    /// (file, why it stayed)
    pub errors: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct RemovalRestore {
    pub restored: Vec<String>,
    /// (file, why it wasn't put back); these stay kept.
    pub skipped: Vec<(String, String)>,
}

impl RemovalRestore {
    /// What to tell the person after a restore; an error when nothing came back.
    pub fn message(&self) -> Result<String, String> {
        let kept: Vec<String> = self.skipped.iter().map(|(f, why)| format!("{f}: {why}")).collect();
        match (self.restored.len(), kept.is_empty()) {
            (0, _) => Err(format!("Nada foi restaurado. {}", kept.join("; "))),
            (n, true) => Ok(format!("{n} arquivo(s) de volta no modpack.")),
            (n, false) => Ok(format!("{n} arquivo(s) de volta no modpack. Continuam guardados: {}", kept.join("; "))),
        }
    }
}

fn removed_dir(game_dir: &Path) -> PathBuf {
    backups_dir(game_dir).join(REMOVED_DIR_NAME)
}

/// The game folders whose files the app removes, with the file type of each.
pub fn removable_ext(folder: &str) -> Option<&'static str> {
    match folder {
        "mods" => Some(".jar"),
        "shaderpacks" | "resourcepacks" => Some(".zip"),
        _ => None,
    }
}

fn is_removable_file(name: &str, ext: &str) -> bool {
    let low = name.to_lowercase();
    crate::minecraft::safe_basename(name) && (low.ends_with(ext) || (ext == ".jar" && low.ends_with(".jar.disabled")))
}

/// Move a file, also when the destination is on another drive (a linked mods folder).
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if let Err(e) = std::fs::copy(from, to) {
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    // Still in use (the game is open): keep the original and drop the copy.
    std::fs::remove_file(from).inspect_err(|_| {
        let _ = std::fs::remove_file(to);
    })
}

/// Take `files` out of `<game_dir>/<folder>` and keep them in the profile's backups, so a removal
/// can always be undone. Nothing is deleted here except removals past the retention limit.
pub fn set_aside(game_dir: &Path, folder: &str, files: &[String]) -> Result<RemovalOutcome, String> {
    let ext = removable_ext(folder).ok_or("Só dá para remover arquivos das pastas mods, shaderpacks e resourcepacks.")?;
    let _lock = lock_profile(game_dir)?;
    let pins=crate::packs::load(game_dir)?.pins;
    let root = removed_dir(game_dir);
    std::fs::create_dir_all(&root).map_err(|e| format!("Não consegui criar a pasta de arquivos removidos, então nada foi removido: {e}"))?;

    let (id, dir) = new_removal_dir(&root)?;
    let manifest = RemovalManifest { created_unix: crate::storage::now_secs(), folder: folder.to_string() };
    let saved = serde_json::to_string_pretty(&manifest)
        .map_err(|e| e.to_string())
        .and_then(|t| std::fs::write(dir.join(REMOVED_MANIFEST), t).map_err(|e| e.to_string()));
    if let Err(e) = saved {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("Não consegui preparar a cópia dos arquivos, então nada foi removido: {e}"));
    }

    let mut out = RemovalOutcome::default();
    for name in files {
        if folder=="mods" && pins.contains(name) {
            out.errors.push((name.clone(),"Mod fixado. Desfixe em Memória e ajustes.".into()));
            continue;
        }
        if !is_removable_file(name, ext) {
            out.errors.push((name.clone(), format!("not a plain {ext} file name")));
            continue;
        }
        match move_file(&game_dir.join(folder).join(name), &dir.join(name)) {
            Ok(()) => out.removed.push(name.clone()),
            Err(e) => out.errors.push((name.clone(), e.to_string())),
        }
    }
    if out.removed.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        out.id = Some(id);
        crate::packs::note(game_dir,format!("Removeu de {folder} · {}",out.removed.join(", ")))?;
        prune_old_removals(game_dir);
    }
    Ok(out)
}

fn new_removal_dir(root: &Path) -> Result<(String, PathBuf), String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    for n in 0..1000u32 {
        let id = format!("{}-{:09}", now.as_secs(), now.subsec_nanos() + n);
        let dir = root.join(&id);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Não consegui criar a pasta de arquivos removidos, então nada foi removido: {e}")),
        }
    }
    Err("Não consegui criar a pasta de arquivos removidos, então nada foi removido.".into())
}

/// Removals that can still be undone, newest first.
pub fn list_removals(game_dir: &Path) -> Vec<RemovalInfo> {
    let Ok(rd) = std::fs::read_dir(removed_dir(game_dir)) else { return vec![] };
    let mut out: Vec<RemovalInfo> = rd.flatten().filter_map(|e| read_removal(&e.path())).collect();
    out.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then_with(|| b.id.cmp(&a.id)));
    out
}

fn read_removal(dir: &Path) -> Option<RemovalInfo> {
    let manifest: RemovalManifest = serde_json::from_str(&std::fs::read_to_string(dir.join(REMOVED_MANIFEST)).ok()?).ok()?;
    let ext = removable_ext(&manifest.folder)?;
    let mut size_bytes = 0u64;
    let mut files: Vec<String> = vec![];
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if is_removable_file(&name, ext) && e.path().is_file() {
            size_bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            files.push(name);
        }
    }
    if files.is_empty() {
        return None;
    }
    files.sort_by_key(|f| f.to_lowercase());
    Some(RemovalInfo { id: dir.file_name()?.to_string_lossy().to_string(), created_unix: manifest.created_unix, folder: manifest.folder, files, size_bytes })
}

/// Old removals leave for good only when they are both past the count and older than a week, so a
/// burst of removals never pushes out a recent one.
fn prune_old_removals(game_dir: &Path) {
    let now = crate::storage::now_secs();
    for old in list_removals(game_dir).into_iter().skip(MAX_REMOVALS) {
        if now.saturating_sub(old.created_unix) > REMOVAL_MIN_AGE_SECS {
            let _ = delete_removal(game_dir, &old.id);
        }
    }
}

/// Delete one removal's kept files for good.
pub fn delete_removal(game_dir: &Path, id: &str) -> Result<(), String> {
    let dir = removal_path(game_dir, id)?;
    std::fs::remove_dir_all(&dir).map_err(|e| format!("Não consegui apagar os arquivos removidos: {e}"))
}

fn removal_path(game_dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !crate::minecraft::safe_basename(id) {
        return Err("ID de remoção inválido.".into());
    }
    let dir = removed_dir(game_dir).join(id);
    if !dir.join(REMOVED_MANIFEST).is_file() {
        return Err("Não achei essa remoção neste modpack: ela já foi restaurada ou apagada.".into());
    }
    Ok(dir)
}

/// Put a removal's files back where they were (all of them, or only `only`). Never overwrites a
/// file, never brings back a second copy of a mod the pack has now, nor a jar with malware signs.
pub fn restore_removal(game_dir: &Path, id: &str, only: &[String]) -> Result<RemovalRestore, String> {
    let _lock = lock_profile(game_dir)?;
    let dir = removal_path(game_dir, id)?;
    let info = read_removal(&dir).ok_or("Não há mais arquivos guardados nessa remoção.")?;
    let target_dir = game_dir.join(&info.folder);
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("Não consegui abrir a pasta {}: {e}", info.folder))?;

    let mut out = RemovalRestore::default();
    for name in only.iter().filter(|o| !info.files.iter().any(|f| f.eq_ignore_ascii_case(o))) {
        out.skipped.push((name.clone(), "não faz parte desta remoção".into()));
    }
    for name in info.files.iter().filter(|f| only.is_empty() || only.iter().any(|o| f.eq_ignore_ascii_case(o))) {
        let kept = dir.join(name);
        if let Some(why) = restore_block_reason(&kept, name, &target_dir) {
            out.skipped.push((name.clone(), why));
            continue;
        }
        match move_file(&kept, &target_dir.join(name)) {
            Ok(()) => out.restored.push(name.clone()),
            Err(e) => out.skipped.push((name.clone(), e.to_string())),
        }
    }
    if !out.restored.is_empty(){crate::packs::note(game_dir,format!("Recuperou · {}",out.restored.join(", ")))?;}
    if read_removal(&dir).is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok(out)
}

fn restore_block_reason(kept: &Path, name: &str, target_dir: &Path) -> Option<String> {
    if target_dir.join(name).exists() {
        return Some("já existe um arquivo com esse nome na pasta".into());
    }
    let low = name.to_lowercase();
    if low.ends_with(".jar") {
        if let Some((other, _)) = crate::modrinth::same_mod_already_there(target_dir, kept).into_iter().next() {
            return Some(format!("este mod já está instalado em {other}, e duas cópias impedem o jogo de abrir"));
        }
    }
    let is_jar = low.ends_with(".jar") || low.ends_with(".jar.disabled");
    if is_jar && crate::security::scan_jar(kept).level == crate::security::RiskLevel::Critical {
        return Some("tem sinais de malware, então continua fora do jogo".into());
    }
    None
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

    #[test]
    fn corrupt_entry_leaves_live_mods_intact() {
        let root = test_pack("corrupt");
        let path = root.join("mods/live.jar");
        std::fs::write(&path, b"stored-damaged").unwrap();
        let info = create_snapshot(&root, "corrupt").unwrap();
        let zip = backups_dir(&root).join(format!("{}.zip", info.id));
        let mut data = std::fs::read(&zip).unwrap();
        let offset = data.windows(14).position(|w| w == b"stored-damaged").unwrap();
        data[offset] ^= 1;
        std::fs::write(&zip, data).unwrap();
        std::fs::write(&path, b"live").unwrap();
        assert!(restore_snapshot(&root, &info.id).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"live");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rollback_restores_mods_after_a_late_install_error() {
        let root = test_pack("rollback");
        let path = root.join("mods/a.jar");
        std::fs::write(&path, b"live").unwrap();
        let stage = Stage::new(&root).unwrap();
        assert!(create_snapshot(&root, "concurrent").is_err());
        std::fs::write(stage.prepare("mods/a.jar").unwrap(), b"new").unwrap();
        assert!(stage.prepare("config/../saves/level.dat").is_err());
        let err = stage.commit(&names(&["mods/a.jar"]), &names(&["mods/a.jar", "mods/missing.jar"]), true);
        assert!(err.is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"live");
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn profile_lock_excludes_competitors_and_releases_immediately() {
        let root = test_pack("lock");
        for _ in 0..50 {
            let guard = lock_profile(&root).unwrap();
            assert!(lock_profile(&root).is_err());
            drop(guard);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn snapshot_preview_checks_content_state_and_presence() {
        let root = test_pack("preview");
        let dir = root.join("mods");
        for name in ["gone.jar", "same.jar", "size.jar", "state.jar", "content.jar"] {
            std::fs::write(dir.join(name), b"abc").unwrap();
        }
        let id = create_snapshot(&root, "antes").unwrap().id;
        assert_eq!(diff_snapshot(&root, &id).unwrap().summary(), "Nenhuma mudança nos mods.");
        std::fs::rename(dir.join("gone.jar"), dir.join("new.jar")).unwrap();
        std::fs::rename(dir.join("state.jar"), dir.join("state.jar.disabled")).unwrap();
        std::fs::write(dir.join("content.jar"), b"xyz").unwrap();
        std::fs::write(dir.join("size.jar"), b"x").unwrap();
        let d = diff_snapshot(&root, &id).unwrap();
        assert_eq!(d.added, ["gone.jar"]);
        assert_eq!(d.removed, ["new.jar"]);
        assert_eq!(d.changed.len(), 3);
        assert!(d.changed.iter().any(|s| s.contains("disabled → state.jar")));
        assert!(diff_snapshot(&root, "../outside").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    fn test_pack(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pp-removed-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["mods", "shaderpacks"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        root
    }

    /// A real (tiny) Fabric mod jar.
    fn fabric_jar(path: &Path, id: &str, version: &str) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        zip.start_file("fabric.mod.json", SimpleFileOptions::default()).unwrap();
        zip.write_all(format!(r#"{{"schemaVersion":1,"id":"{id}","version":"{version}"}}"#).as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn removed_files_are_kept_and_come_back_identical() {
        let root = test_pack("roundtrip");
        std::fs::write(root.join("mods").join("a.jar"), b"mod a").unwrap();
        std::fs::write(root.join("mods").join("b.jar.disabled"), b"mod b").unwrap();
        std::fs::write(root.join("shaderpacks").join("s.zip"), b"shader").unwrap();

        let out = set_aside(&root, "mods", &names(&["a.jar", "b.jar.disabled"])).unwrap();
        assert_eq!(out.removed, names(&["a.jar", "b.jar.disabled"]));
        assert!(out.errors.is_empty());
        assert!(!root.join("mods").join("a.jar").exists());
        let shader = set_aside(&root, "shaderpacks", &names(&["s.zip"])).unwrap();

        let list = list_removals(&root);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].folder.as_str(), list[0].title().as_str()), ("shaderpacks", "1 shader removido"));
        assert_eq!((list[1].title().as_str(), list[1].size_bytes), ("2 mods removidos", 10));

        // One file first: the rest of that removal stays available.
        let id = out.id.unwrap();
        let one = restore_removal(&root, &id, &names(&["a.jar", "outro.jar"])).unwrap();
        assert_eq!(one.restored, names(&["a.jar"]));
        assert_eq!(one.skipped.len(), 1);
        assert_eq!(std::fs::read(root.join("mods").join("a.jar")).unwrap(), b"mod a");
        restore_removal(&root, &id, &[]).unwrap();
        assert_eq!(std::fs::read(root.join("mods").join("b.jar.disabled")).unwrap(), b"mod b");
        restore_removal(&root, &shader.id.unwrap(), &[]).unwrap();
        assert_eq!(std::fs::read(root.join("shaderpacks").join("s.zip")).unwrap(), b"shader");

        assert!(list_removals(&root).is_empty());
        assert!(restore_removal(&root, &id, &[]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_never_overwrites_or_duplicates_a_mod() {
        let root = test_pack("dup");
        let mods = root.join("mods");
        fabric_jar(&mods.join("sodium-0.5.jar"), "sodium", "0.5");
        std::fs::write(mods.join("config-lib.jar"), b"old").unwrap();
        let id = set_aside(&root, "mods", &names(&["sodium-0.5.jar", "config-lib.jar"])).unwrap().id.unwrap();

        // Since then: a newer Sodium, and another file with the old name.
        fabric_jar(&mods.join("sodium-0.6.jar"), "sodium", "0.6");
        std::fs::write(mods.join("config-lib.jar"), b"new").unwrap();
        let res = restore_removal(&root, &id, &[]).unwrap();
        assert!(res.restored.is_empty() && res.message().is_err());
        assert_eq!(res.skipped.len(), 2);
        assert!(res.skipped.iter().any(|(f, why)| f == "sodium-0.5.jar" && why.contains("sodium-0.6.jar")));
        assert_eq!(std::fs::read(mods.join("config-lib.jar")).unwrap(), b"new");
        // Nothing was lost: both are still kept.
        assert_eq!(list_removals(&root)[0].files.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removal_rejects_paths_and_other_folders() {
        let root = test_pack("paths");
        std::fs::create_dir_all(root.join("saves")).unwrap();
        std::fs::write(root.join("options.txt"), b"x").unwrap();
        std::fs::write(root.join("mods").join("readme.txt"), b"x").unwrap();
        std::fs::write(root.join("fora.jar"), b"x").unwrap();

        assert!(set_aside(&root, "saves", &names(&["x.jar"])).is_err());
        let out = set_aside(&root, "mods", &names(&["../fora.jar", "..\\fora.jar", "readme.txt", "sumiu.jar"])).unwrap();
        assert!(out.id.is_none() && out.removed.is_empty());
        assert_eq!(out.errors.len(), 4);
        assert!(root.join("fora.jar").is_file() && root.join("mods").join("readme.txt").is_file());
        assert!(list_removals(&root).is_empty());

        std::fs::write(root.join("mods").join("a.jar"), b"x").unwrap();
        set_aside(&root, "mods", &names(&["a.jar"])).unwrap();
        for bad in ["..", "../removed", "", "nada"] {
            assert!(restore_removal(&root, bad, &[]).is_err() && delete_removal(&root, bad).is_err(), "{bad}");
        }
        assert_eq!(list_removals(&root).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_old_removals_past_the_limit_leave() {
        let root = test_pack("prune");
        let make = |n: usize| {
            let name = format!("m{n}.jar");
            std::fs::write(root.join("mods").join(&name), b"x").unwrap();
            set_aside(&root, "mods", &[name]).unwrap().id.unwrap()
        };
        let ids: Vec<String> = (0..MAX_REMOVALS + 5).map(make).collect();
        // A burst of recent removals keeps them all.
        assert_eq!(list_removals(&root).len(), MAX_REMOVALS + 5);

        let old = RemovalManifest { created_unix: crate::storage::now_secs() - REMOVAL_MIN_AGE_SECS - 60, folder: "mods".into() };
        std::fs::write(removed_dir(&root).join(&ids[7]).join(REMOVED_MANIFEST), serde_json::to_string(&old).unwrap()).unwrap();
        make(99);
        let left = list_removals(&root);
        assert_eq!(left.len(), MAX_REMOVALS + 5);
        assert!(!left.iter().any(|r| r.id == ids[7]));
        let _ = std::fs::remove_dir_all(&root);
    }
}
