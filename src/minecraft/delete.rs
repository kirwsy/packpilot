use super::*;

// ---------- Safe modpack deletion ----------

#[derive(Clone, Debug)]
pub struct DeleteModpackSurvey {
    pub name: String,
    pub game_dir: String,
    pub delete_root: String,
    pub launcher: String,
    pub size_bytes: u64,
    pub mod_count: usize,
    pub worlds: Vec<String>,
    pub can_delete: bool,
    pub block_reason: Option<String>,
}

impl DeleteModpackSurvey {
    pub fn size_mb(&self) -> f64 {
        (self.size_bytes as f64) / 1_048_576.0
    }

    pub fn to_json(&self) -> Value {
        json!({
            "success": self.can_delete,
            "survey": true,
            "name": self.name,
            "gameDir": self.game_dir,
            "deleteRoot": self.delete_root,
            "launcher": self.launcher,
            "launcherLabel": launcher_display_name(&self.launcher),
            "sizeBytes": self.size_bytes,
            "sizeMb": (self.size_mb() * 10.0).round() / 10.0,
            "modCount": self.mod_count,
            "worlds": self.worlds,
            "canDelete": self.can_delete,
            "blockReason": self.block_reason,
        })
    }
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(md) = entry.metadata() {
            if md.is_file() {
                total = total.saturating_add(md.len());
            } else if md.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            }
        }
    }
    total
}

fn list_world_names(game_dir: &Path) -> Vec<String> {
    let saves = game_dir.join("saves");
    let Ok(rd) = std::fs::read_dir(&saves) else { return Vec::new() };
    let mut out: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    out.sort();
    out
}

fn is_protected_root_dir(env: &Env, candidate: &Path) -> bool {
    let norm = norm_path_str(candidate);
    if norm.is_empty() || norm.len() <= 3 {
        return true;
    }
    let mut forbidden: Vec<PathBuf> = vec![
        default_official_dir(),
        default_prism_dir(),
        prism_instances_dir(&default_prism_dir()),
        default_modrinth_profiles_dir(),
        default_curseforge_instances_dir(),
    ];
    if let Some(mr_root) = default_modrinth_profiles_dir().parent() {
        forbidden.push(mr_root.to_path_buf());
    }
    if let Some(home) = dirs::home_dir() {
        forbidden.push(home);
    }
    match env {
        Env::Official { mc_dir } => {
            forbidden.push(mc_dir.clone());
            forbidden.push(mc_dir.join(MANAGED_DIRNAME));
        }
        Env::Prism { data_dir, instances_dir } => {
            forbidden.push(data_dir.clone());
            forbidden.push(instances_dir.clone());
        }
    }
    forbidden.into_iter().any(|f| norm_path_str(&f) == norm)
}

/// The folder's real location for the delete checks: `.`/`..` resolved and links followed when it
/// exists, without Windows' `\\?\` prefix.
fn real_path(p: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| {
        let mut out = PathBuf::new();
        for c in p.components() {
            match c {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other.as_os_str()),
            }
        }
        out
    });
    let s = resolved.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    resolved
}

fn real_path_key(p: &Path) -> String {
    norm_path_str(&real_path(p))
}

/// `inner` is `outer` itself or somewhere inside it (both from `real_path_key`).
fn path_within(inner: &str, outer: &str) -> bool {
    !outer.is_empty() && (inner == outer || inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/')))
}

/// Where the launchers keep their modpacks: a folder directly inside one of these is a modpack.
fn modpack_parent_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v = vec![
        default_official_dir().join(MANAGED_DIRNAME),
        prism_instances_dir(&default_prism_dir()),
        default_modrinth_profiles_dir(),
        default_curseforge_instances_dir(),
    ];
    match env {
        Env::Official { mc_dir } => v.push(mc_dir.join(MANAGED_DIRNAME)),
        Env::Prism { instances_dir, .. } => v.push(instances_dir.clone()),
    }
    v
}

/// Folders that are never deleted, and neither is any folder that holds one of them: the
/// person's own folders, the system's, the launchers' and Packpilot's.
fn never_delete_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        dirs::home_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::download_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
        dirs::audio_dir(),
        dirs::public_dir(),
        dirs::data_dir(),
        dirs::data_local_dir(),
        dirs::config_dir(),
        dirs::cache_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial", "SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "TEMP", "TMP"] {
        if let Some(p) = std::env::var_os(var).filter(|p| !p.is_empty()) {
            v.push(PathBuf::from(p));
        }
    }
    v.extend([default_official_dir(), default_prism_dir(), crate::storage::data_dir()]);
    for root in [default_modrinth_profiles_dir(), default_curseforge_instances_dir()] {
        if let Some(parent) = root.parent() {
            v.push(parent.to_path_buf());
        }
    }
    v.extend(modpack_parent_dirs(env));
    match env {
        Env::Official { mc_dir } => v.push(mc_dir.clone()),
        Env::Prism { data_dir, .. } => v.push(data_dir.clone()),
    }
    v
}

/// Clear signs of a Minecraft instance anywhere on disk: a Prism/MultiMC or CurseForge instance
/// file, or a game folder with mods next to its options, configs or worlds.
fn looks_like_instance(dir: &Path) -> bool {
    dir.join("instance.cfg").is_file()
        || dir.join("minecraftinstance.json").is_file()
        || (dir.join("mods").is_dir() && (dir.join("options.txt").is_file() || dir.join("config").is_dir() || dir.join("saves").is_dir()))
}

/// Anything Minecraft keeps in a game folder: enough for a folder already inside a launcher's
/// modpack folder.
fn has_minecraft_content(dir: &Path) -> bool {
    ["mods", "saves", "config", "resourcepacks", "shaderpacks", ".minecraft", "minecraft"].iter().any(|d| dir.join(d).is_dir())
        || ["options.txt", "instance.cfg", "minecraftinstance.json", "mmc-pack.json", "profile.json"].iter().any(|f| dir.join(f).is_file())
}

fn is_empty_dir(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut r| r.next().is_none()).unwrap_or(false)
}

/// Why `delete_root` must not be deleted as a modpack, or None when it really is one. The folder
/// comes from the AI, so it is checked here and not trusted: only a modpack folder passes.
fn delete_block_reason(env: &Env, delete_root: &Path) -> Option<String> {
    if !delete_root.is_absolute()
        || delete_root.components().any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir))
    {
        return Some("O caminho precisa ser a pasta exata do modpack (completo e sem \"..\").".into());
    }
    let real = real_path(delete_root);
    let target = norm_path_str(&real);
    if target.len() <= 3 || never_delete_dirs(env).iter().any(|d| path_within(&real_path_key(d), &target)) {
        return Some(
            "Por segurança, o Packpilot não exclui esta pasta: ela é (ou guarda) uma pasta importante do computador, do Minecraft ou de um launcher. Só a pasta de um modpack pode ser excluída.".into(),
        );
    }
    let parent = target.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
    let in_launcher_folder = modpack_parent_dirs(env).iter().any(|d| real_path_key(d) == parent) || find_modrinth_app_db(&real).is_some();
    if (in_launcher_folder && (has_minecraft_content(&real) || is_empty_dir(&real))) || looks_like_instance(&real) {
        return None;
    }
    Some("Esta pasta não parece ser um modpack (não achei mods, configurações nem mundos do Minecraft nela), então o Packpilot não vai excluí-la.".into())
}

/// Why the AI must not remove files from `dir`, or None when it is the `folder` ("mods",
/// "shaderpacks" or "resourcepacks") of a Minecraft game or server. The path comes from the AI, so
/// it is checked here and not trusted.
pub fn removal_block_reason(env: &Env, dir: &Path, folder: &str) -> Option<String> {
    let named_right = dir.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(folder));
    let game_dir = dir.parent().filter(|_| named_right);
    if game_dir.is_some_and(|g| is_game_folder(env, g)) {
        return None;
    }
    Some(format!(
        "Por segurança, o Packpilot só remove arquivos da pasta \"{folder}\" de um modpack, do Minecraft ou de um servidor, e \"{}\" não é uma delas. Nada foi removido.",
        dir.display()
    ))
}

/// A folder Minecraft runs from: a modpack of any launcher, the shared `.minecraft` or a server.
pub fn is_game_folder(env: &Env, dir: &Path) -> bool {
    if !dir.is_absolute() || dir.components().any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir)) {
        return false;
    }
    let real = real_path(dir);
    let has = |f: &str| real.join(f).is_file();
    if has("launcher_profiles.json") || has("server.properties") || has(crate::hosting::CFG_FILE) {
        return true;
    }
    if looks_like_instance(&real) || find_prism_instance_dir(&real).is_some() || find_modrinth_app_db(&real).is_some() {
        return true;
    }
    let target = norm_path_str(&real);
    let parent = target.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
    if modpack_parent_dirs(env).iter().any(|d| real_path_key(d) == parent) {
        return true;
    }
    // A new pack can have nothing but an empty mods folder: ask the launchers' own lists.
    let det = detect_profiles(env);
    let mut mods_dirs = det.profiles.iter().map(|p| &p.mods_dir).chain([&det.shared_mods_dir]);
    mods_dirs.any(|m| Path::new(m).parent().is_some_and(|g| real_path_key(g) == target))
}

/// Inspect a modpack before deleting it: calculates exact disk space, counts mods, lists worlds
/// inside `saves/`, detects the owning launcher, and blocks deleting shared `.minecraft`, root dirs
/// and any folder that isn't a modpack (`delete_block_reason`).
pub fn survey_delete_modpack(env: &Env, game_dir: &Path) -> DeleteModpackSurvey {
    let (pack_name, _, _, _) = resolve_pack_metadata(env, game_dir, &LaunchHints::default());
    let mut launcher = owner_launcher_of(env, game_dir);
    if launcher == "unknown" {
        let norm = norm_path_str(game_dir);
        if norm.contains("/curseforge/") {
            launcher = "curseforge".into();
        } else if norm.contains("/modrinthapp/profiles/") {
            launcher = "modrinth".into();
        } else if norm.contains("/modbot-profiles/") {
            launcher = "official".into();
        }
    }
    let delete_root = if let Some(inst) = find_prism_instance_dir(game_dir) {
        launcher = "prism".into();
        inst
    } else {
        game_dir.to_path_buf()
    };

    let mut can_delete = true;
    let mut block_reason = None;
    if !delete_root.is_dir() {
        can_delete = false;
        block_reason = Some("A pasta deste modpack não existe mais neste computador.".into());
    } else if is_protected_root_dir(env, game_dir)
        || is_protected_root_dir(env, &delete_root)
        || game_dir.join("launcher_profiles.json").is_file()
    {
        can_delete = false;
        block_reason = Some(
            "Por segurança, não é possível excluir a pasta compartilhada principal do Minecraft (.minecraft). Apenas modpacks isolados podem ser excluídos.".into(),
        );
    } else if let Some(reason) = delete_block_reason(env, &delete_root) {
        can_delete = false;
        block_reason = Some(reason);
    }

    let size_bytes = if can_delete { dir_size_bytes(&delete_root) } else { 0 };
    let (_, mods) = list_files(&game_dir.join("mods").to_string_lossy(), ".jar");
    let worlds = list_world_names(game_dir);

    DeleteModpackSurvey {
        name: pack_name,
        game_dir: s(game_dir),
        delete_root: s(&delete_root),
        launcher,
        size_bytes,
        mod_count: mods.len(),
        worlds,
        can_delete,
        block_reason,
    }
}

fn remove_official_launcher_entries(mc_dir: &Path, game_dir: &Path) -> usize {
    let lp_path = mc_dir.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read_to_string(&lp_path) else { return 0 };
    let Ok(mut lp) = serde_json::from_str::<Value>(&raw) else { return 0 };
    let target_norm = norm_path_str(game_dir);
    let Some(profiles) = lp["profiles"].as_object_mut() else { return 0 };
    let keys_to_remove: Vec<String> = profiles
        .iter()
        .filter_map(|(k, e)| {
            let gd = e["gameDir"].as_str().unwrap_or("").trim();
            if !gd.is_empty() && norm_path_str(Path::new(gd)) == target_norm {
                Some(k.clone())
            } else {
                None
            }
        })
        .collect();
    if keys_to_remove.is_empty() {
        return 0;
    }
    for k in &keys_to_remove {
        profiles.remove(k);
    }
    let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
    let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
    let _ = atomic_write(&lp_path, &text);
    keys_to_remove.len()
}

pub(super) fn remove_curseforge_registry_entry(registry_path: &Path, game_dir: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(registry_path) else { return false };
    let Ok(mut val) = serde_json::from_str::<Value>(&raw) else { return false };
    let Some(arr) = val.as_array_mut() else { return false };
    let target_norm = norm_path_str(game_dir);
    let before = arr.len();
    arr.retain(|e| {
        let p = e["installPath"].as_str().unwrap_or("").trim();
        p.is_empty() || norm_path_str(Path::new(p)) != target_norm
    });
    if arr.len() == before {
        return false;
    }
    let bak = registry_path.with_extension("json.bak");
    let _ = std::fs::copy(registry_path, bak);
    let text = serde_json::to_string_pretty(&val).unwrap_or_default() + "\n";
    atomic_write(registry_path, &text).is_ok()
}

fn remove_modrinth_db_entry(game_dir: &Path) -> bool {
    let Some(db) = find_modrinth_app_db(game_dir) else { return false };
    let Some(folder) = game_dir.file_name().and_then(|n| n.to_str()) else { return false };
    let Ok(conn) = rusqlite::Connection::open(&db) else { return false };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
    conn.execute("DELETE FROM instances WHERE path = ?1", [folder]).is_ok()
}

/// Safely delete an unused isolated modpack (across Official, Prism, CurseForge, or Modrinth App).
/// When `confirmed` is false, returns the survey (disk space + worlds in `saves/`) without touching disk.
pub fn delete_modpack(env: &Env, game_dir: &Path, confirmed: bool) -> Result<Value, String> {
    let survey = survey_delete_modpack(env, game_dir);
    if !survey.can_delete {
        return Err(survey.block_reason.unwrap_or_else(|| "Não é possível excluir esta pasta.".into()));
    }
    if !confirmed {
        let mut v = survey.to_json();
        v["confirmed"] = json!(false);
        v["next"] = json!("Tell the user the pack name, size to free, and ANY worlds in saves/ that would be lost; call again with confirmed:true only after they explicitly confirm.");
        return Ok(v);
    }

    // Remove launcher registry references first (with .bak backups).
    if let Some(mc_dir) = find_official_mc_dir(env, game_dir) {
        let _ = remove_official_launcher_entries(&mc_dir, game_dir);
    }
    if survey.launcher == "curseforge" {
        for reg in curseforge_registry_paths() {
            if reg.is_file() {
                let _ = remove_curseforge_registry_entry(&reg, game_dir);
            }
        }
    }
    if survey.launcher == "modrinth" {
        let _ = remove_modrinth_db_entry(game_dir);
    }

    let root = PathBuf::from(&survey.delete_root);
    std::fs::remove_dir_all(&root).map_err(|e| {
        format!(
            "Não consegui excluir a pasta do modpack ({e}). Feche o Minecraft e o {} se estiverem abertos e tente novamente.",
            launcher_display_name(&survey.launcher)
        )
    })?;

    let freed_mb = (survey.size_mb() * 10.0).round() / 10.0;
    let size_txt = if freed_mb >= 1024.0 {
        format!("{:.2} GB", freed_mb / 1024.0)
    } else {
        format!("{:.0} MB", freed_mb)
    };
    Ok(json!({
        "success": true,
        "confirmed": true,
        "deletedName": survey.name,
        "launcher": survey.launcher,
        "launcherLabel": launcher_display_name(&survey.launcher),
        "freedMb": freed_mb,
        "worldsDeleted": survey.worlds,
        "message": format!("Modpack \"{}\" excluído com sucesso! ({size_txt} liberados no disco.)", survey.name),
    }))
}
