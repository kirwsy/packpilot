use super::*;

/// Check whether a given launcher process (`"prism"`, `"official"`, `"modrinth"`, `"curseforge"`)
/// is currently running on this computer (fast, non-blocking, zero window flash).
pub fn is_launcher_running(launcher_id: &str) -> bool {
    let targets: &[&str] = match launcher_id {
        "prism" => &["prismlauncher.exe", "prismlauncher"],
        "official" => &["minecraft.exe", "minecraftlauncher.exe", "minecraft-launcher"],
        "modrinth" => &["modrinth app.exe", "modrinth app", "theseus.exe"],
        "curseforge" => &["curseforge.exe", "curseforge"],
        _ => return false,
    };
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return false;
            }
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut found = false;
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..len]).to_ascii_lowercase();
                    if targets.iter().any(|t| name == *t) {
                        found = true;
                        break;
                    }
                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            found
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        for t in targets {
            if let Ok(st) = std::process::Command::new("pgrep").args(["-ix", t]).status() {
                if st.success() {
                    return true;
                }
            }
        }
        false
    }
}

// ---------- Launching a modpack through the user's chosen launcher ----------

#[derive(Clone, Debug)]
pub struct DetectedLauncher {
    pub id: &'static str,
    pub label: &'static str,
    pub installed: bool,
    pub target: String,
}

#[cfg(not(target_os = "macos"))]
fn find_in_path(bin: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn find_official_launcher_target() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let mut cands: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files (x86)\Minecraft Launcher\MinecraftLauncher.exe"),
            PathBuf::from(r"C:\Program Files\Minecraft Launcher\MinecraftLauncher.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            cands.push(PathBuf::from(&local).join(r"Microsoft\WindowsApps\Minecraft.exe"));
        }
        for c in cands {
            if c.is_file() {
                return Some(c.to_string_lossy().to_string());
            }
        }
        // Modern Microsoft Store Minecraft Launcher (UWP AppUserModelId)
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let pkgs = PathBuf::from(local).join("Packages");
            if let Ok(rd) = std::fs::read_dir(&pkgs) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with("Microsoft.4297127D64EC6_") {
                        return Some(format!("shell:AppsFolder\\{name}!Minecraft"));
                    }
                }
            }
        }
        if default_official_dir().join("launcher_profiles.json").is_file() {
            return Some("shell:AppsFolder\\Microsoft.4297127D64EC6_8wekyb3d8bbwe!Minecraft".into());
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Minecraft.app").exists() {
            return Some("/Applications/Minecraft.app".into());
        }
        None
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        find_in_path("minecraft-launcher").map(|p| p.to_string_lossy().to_string())
    }
}

fn find_prism_launcher_target() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let mut cands: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\PrismLauncher\prismlauncher.exe"),
            PathBuf::from(r"C:\Program Files (x86)\PrismLauncher\prismlauncher.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            cands.push(PathBuf::from(local).join(r"Programs\PrismLauncher\prismlauncher.exe"));
        }
        for c in cands {
            if c.is_file() {
                return Some(c.to_string_lossy().to_string());
            }
        }
        find_in_path("prismlauncher.exe").map(|p| p.to_string_lossy().to_string())
    }
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Prism Launcher.app").exists() {
            return Some("/Applications/Prism Launcher.app/Contents/MacOS/prismlauncher".into());
        }
        None
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        find_in_path("prismlauncher").map(|p| p.to_string_lossy().to_string())
    }
}

fn find_modrinth_launcher_target() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let mut cands: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\Modrinth App\Modrinth App.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            cands.push(PathBuf::from(&local).join(r"Modrinth App\Modrinth App.exe"));
            cands.push(PathBuf::from(&local).join(r"Programs\Modrinth App\Modrinth App.exe"));
        }
        for c in cands {
            if c.is_file() {
                return Some(c.to_string_lossy().to_string());
            }
        }
        if default_modrinth_profiles_dir().is_dir() {
            return Some("shell:AppsFolder\\ModrinthApp".into());
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Modrinth App.app").exists() {
            return Some("/Applications/Modrinth App.app".into());
        }
        None
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        find_in_path("modrinth-app").map(|p| p.to_string_lossy().to_string())
    }
}

fn find_curseforge_launcher_target() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let mut standalone_cands: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\CurseForge Windows\CurseForge.exe"),
            PathBuf::from(r"C:\Program Files (x86)\CurseForge Windows\CurseForge.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            standalone_cands.insert(0, PathBuf::from(&local).join(r"Programs\CurseForge Windows\CurseForge.exe"));
        }
        for c in standalone_cands {
            if c.is_file() {
                return Some(c.to_string_lossy().to_string());
            }
        }
        let ow = PathBuf::from(r"C:\Program Files (x86)\Overwolf\OverwolfLauncher.exe");
        if ow.is_file() {
            return Some("overwolf:cchhcaiapeikjbdbpfplgmpobbcdkdaphclbmkbj".into());
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            let lnk = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Overwolf\CurseForge.lnk");
            if lnk.is_file() {
                return Some(lnk.to_string_lossy().to_string());
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/CurseForge.app").exists() {
            return Some("/Applications/CurseForge.app".into());
        }
        None
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        find_in_path("curseforge").map(|p| p.to_string_lossy().to_string())
    }
}

/// Detect which Minecraft launchers are installed on this computer.
pub fn detect_installed_launchers() -> Vec<DetectedLauncher> {
    let entries: [(&'static str, &'static str, Option<String>); 4] = [
        ("official", "Launcher oficial", find_official_launcher_target()),
        ("prism", "Prism Launcher", find_prism_launcher_target()),
        ("modrinth", "Modrinth App", find_modrinth_launcher_target()),
        ("curseforge", "CurseForge", find_curseforge_launcher_target()),
    ];
    entries
        .into_iter()
        .map(|(id, label, target)| DetectedLauncher {
            id,
            label,
            installed: target.is_some(),
            target: target.unwrap_or_default(),
        })
        .collect()
}

pub fn launcher_display_name(id: &str) -> &'static str {
    match id {
        "official" => "Launcher oficial",
        "prism" => "Prism Launcher",
        "modrinth" => "Modrinth App",
        "curseforge" => "CurseForge",
        _ => "Auto (do pack)",
    }
}

pub fn owner_launcher_of(env: &Env, game_dir: &Path) -> String {
    read_profile_ram_mb(env, game_dir).0
}

/// Bump `lastUsed` on the matching profile in `launcher_profiles.json` so the Official Launcher
/// opens with that modpack pre-selected. Returns the selected profile's display name if found.
pub fn select_official_profile_for_launch(mc_dir: &Path, game_dir: &Path) -> Option<String> {
    let lp_path = mc_dir.join("launcher_profiles.json");
    let raw = std::fs::read_to_string(&lp_path).ok()?;
    let mut lp: Value = serde_json::from_str(&raw).ok()?;
    let target_norm = norm_path_str(game_dir);
    let mc_norm = norm_path_str(mc_dir);
    let profiles = lp["profiles"].as_object_mut()?;
    let mut matched_name: Option<String> = None;
    for (_key, entry) in profiles.iter_mut() {
        let gd = entry["gameDir"].as_str().unwrap_or("").trim();
        let matches = if !gd.is_empty() {
            norm_path_str(Path::new(gd)) == target_norm
        } else {
            target_norm == mc_norm
        };
        if matches {
            entry["lastUsed"] = json!(now_iso());
            matched_name = Some(entry["name"].as_str().unwrap_or("Perfil").to_string());
            break;
        }
    }
    if matched_name.is_some() {
        let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
        let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
        let _ = atomic_write(&lp_path, &text);
    }
    matched_name
}

fn spawn_detached(target: &str, args: &[&str]) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if target.starts_with("shell:") || target.to_ascii_lowercase().ends_with(".lnk") {
            std::process::Command::new("explorer.exe")
                .arg(target)
                .spawn()
                .map_err(|e| format!("Não consegui abrir o launcher: {e}"))?;
            return Ok(());
        }
        if let Some(app_id) = target.strip_prefix("overwolf:") {
            std::process::Command::new(r"C:\Program Files (x86)\Overwolf\OverwolfLauncher.exe")
                .args(["-launchapp", app_id])
                .spawn()
                .map_err(|e| format!("Não consegui abrir o CurseForge pelo Overwolf: {e}"))?;
            return Ok(());
        }
        std::process::Command::new(target)
            .args(args)
            .spawn()
            .map_err(|e| format!("Não consegui iniciar \"{target}\": {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        if target.ends_with(".app") {
            let mut cmd = std::process::Command::new("open");
            cmd.arg("-a").arg(target);
            if !args.is_empty() {
                cmd.arg("--args").args(args);
            }
            cmd.spawn().map_err(|e| format!("Não consegui abrir \"{target}\": {e}"))?;
            return Ok(());
        }
        std::process::Command::new(target)
            .args(args)
            .spawn()
            .map_err(|e| format!("Não consegui iniciar \"{target}\": {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new(target)
            .args(args)
            .spawn()
            .map_err(|e| format!("Não consegui iniciar \"{target}\": {e}"))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct LaunchHints {
    pub name: Option<String>,
    pub mc_version: Option<String>,
    pub loader: Option<String>,
    pub loader_version: Option<String>,
}

pub(super) fn clean_pack_display_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip trailing "(Fabric 1.21.1)" / "(NeoForge 1.21.1)" added by Profile::title()
    if let Some(pos) = s.rfind(" (") {
        let tail = &s[pos..];
        let low = tail.to_ascii_lowercase();
        if tail.ends_with(')') && (low.contains("fabric") || low.contains("forge") || low.contains("quilt") || low.contains("vanilla")) {
            s = s[..pos].trim().to_string();
        }
    }
    for suffix in [" · Modrinth", " · CurseForge", " · Prism", " · Oficial"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    if s.is_empty() { "Modpack".into() } else { s }
}

pub(super) fn resolve_pack_metadata(env: &Env, game_dir: &Path, hints: &LaunchHints) -> (String, Option<String>, Option<String>, Option<String>) {
    let target_norm = norm_path_str(game_dir);
    let mut name = hints.name.clone().filter(|s| !s.trim().is_empty()).map(|s| clean_pack_display_name(&s));
    let mut mc = hints.mc_version.clone().filter(|s| !s.trim().is_empty());
    let mut loader = hints.loader.clone().filter(|s| !s.trim().is_empty());
    let mut lv = hints.loader_version.clone().filter(|s| !s.trim().is_empty());

    // Match against all detected profiles across Official, Prism, Modrinth App, and CurseForge.
    let det = detect_profiles(env);
    if let Some(pr) = det.profiles.iter().find(|p| {
        let gd_match = p.game_dir.as_deref().map(|g| norm_path_str(Path::new(g)) == target_norm).unwrap_or(false);
        let mods_match = norm_path_str(Path::new(&p.mods_dir)) == norm_path_str(&game_dir.join("mods"));
        gd_match || mods_match
    }) {
        if name.is_none() {
            name = Some(clean_pack_display_name(pr.display_name.as_deref().unwrap_or(&pr.profile_name)));
        }
        if mc.is_none() {
            mc = pr.mc_version.clone();
        }
        if loader.is_none() {
            loader = Some(pr.loader.clone());
        }
        if lv.is_none() {
            lv = pr.loader_version.clone();
        }
    }

    // Fallback: inspect folder metadata directly (profile.json / minecraftinstance.json / mmc-pack.json).
    if mc.is_none() || loader.is_none() || name.is_none() {
        if let Ok(txt) = std::fs::read_to_string(game_dir.join("profile.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if name.is_none() {
                    name = v["name"].as_str().map(clean_pack_display_name);
                }
                if mc.is_none() {
                    mc = v["game_version"].as_str().map(|s| s.to_string());
                }
                if loader.is_none() {
                    loader = v["loader"].as_str().map(|s| s.to_ascii_lowercase());
                }
                if lv.is_none() {
                    lv = v["loader_version"].as_str().map(|s| s.to_string());
                }
            }
        }
        if let Ok(txt) = std::fs::read_to_string(game_dir.join("minecraftinstance.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if name.is_none() {
                    name = v["name"].as_str().map(clean_pack_display_name);
                }
                if mc.is_none() {
                    mc = v["gameVersion"].as_str().map(|s| s.to_string());
                }
                if loader.is_none() {
                    let ml = v["baseModLoader"]["name"].as_str().unwrap_or("").to_ascii_lowercase();
                    if ml.contains("neoforge") {
                        loader = Some("neoforge".into());
                    } else if ml.contains("forge") {
                        loader = Some("forge".into());
                    } else if ml.contains("fabric") {
                        loader = Some("fabric".into());
                    } else if ml.contains("quilt") {
                        loader = Some("quilt".into());
                    }
                }
                if lv.is_none() {
                    lv = v["baseModLoader"]["forgeVersion"].as_str().map(|s| s.to_string());
                }
            }
        }
    }

    // Last fallback for loader: sniff mods/ jars (fabric.mod.json vs neoforge.mods.toml vs mods.toml).
    if loader.is_none() {
        let (_, jars) = list_files(&game_dir.join("mods").to_string_lossy(), ".jar");
        for f in jars.iter().take(20) {
            if let Ok(file) = std::fs::File::open(game_dir.join("mods").join(&f.name)) {
                if let Ok(mut za) = zip::ZipArchive::new(file) {
                    if za.by_name("META-INF/neoforge.mods.toml").is_ok() {
                        loader = Some("neoforge".into());
                        break;
                    }
                    if za.by_name("fabric.mod.json").is_ok() {
                        loader = Some("fabric".into());
                        break;
                    }
                    if za.by_name("META-INF/mods.toml").is_ok() {
                        loader = Some("forge".into());
                        break;
                    }
                }
            }
        }
    }

    let final_name = name
        .filter(|s| !s.is_empty())
        .or_else(|| game_dir.file_name().and_then(|n| n.to_str()).map(clean_pack_display_name))
        .unwrap_or_else(|| "Modpack".into());
    (final_name, mc, loader, lv)
}

fn should_skip_sync_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == "session.lock" || low == ".packpilot-backups" || low.ends_with(".modbot-backup")
}

fn file_needs_copy(src: &Path, dst: &Path) -> bool {
    let Ok(sm) = std::fs::metadata(src) else { return false };
    let Ok(dm) = std::fs::metadata(dst) else { return true };
    if sm.len() != dm.len() {
        return true;
    }
    match (sm.modified().ok(), dm.modified().ok()) {
        (Some(st), Some(dt)) => st > dt,
        _ => false,
    }
}

/// Incrementally copy `src` into `dst`. When `remove_stale` is true, files in `dst` that no longer
/// exist in `src` are removed (keeps `mods/` exact). When `skip_existing_top_dirs` is true, existing
/// top-level subdirectories in `dst` (e.g. worlds in `saves/`) are left untouched to protect progress.
fn sync_dir_incremental(src: &Path, dst: &Path, remove_stale: bool, skip_existing_top_dirs: bool, depth: usize) -> usize {
    if !src.is_dir() {
        return 0;
    }
    if std::fs::create_dir_all(dst).is_err() {
        return 0;
    }
    let mut copied = 0usize;
    let mut src_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Ok(rd) = std::fs::read_dir(src) {
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if should_skip_sync_name(&fname) {
                continue;
            }
            src_names.insert(fname.to_ascii_lowercase());
            let sp = entry.path();
            let dp = dst.join(&fname);
            if sp.is_dir() {
                if skip_existing_top_dirs && depth == 0 && dp.is_dir() {
                    continue;
                }
                copied += sync_dir_incremental(&sp, &dp, remove_stale, false, depth + 1);
            } else if sp.is_file() && file_needs_copy(&sp, &dp) {
                if std::fs::copy(&sp, &dp).is_ok() {
                    copied += 1;
                }
            }
        }
    }
    if remove_stale {
        if let Ok(rd) = std::fs::read_dir(dst) {
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if !src_names.contains(&fname.to_ascii_lowercase()) {
                    let dp = entry.path();
                    if dp.is_file() {
                        let _ = std::fs::remove_file(dp);
                    }
                }
            }
        }
    }
    copied
}

fn mod_files_by_lower(dir: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                let n = e.file_name().to_string_lossy().to_string();
                if !should_skip_sync_name(&n) {
                    out.insert(n.to_ascii_lowercase(), n);
                }
            }
        }
    }
    out
}

/// Sync a pack's `mods/` into its Prism copy without undoing what was changed in the copy:
/// a record of the last sync tells a mod removed in Prism (it is set aside in the source as
/// `.disabled`, so it isn't copied back) from a mod new in the source, and a mod added in Prism
/// is copied back to the source. Then the source is mirrored as before.
fn sync_mods_keeping_copy_changes(src: &Path, dst: &Path) -> usize {
    let record = dst.parent().map(|p| p.join(".packpilot-mods-sync.json")).unwrap_or_else(|| dst.join("..").join(".packpilot-mods-sync.json"));
    let last: Option<std::collections::HashSet<String>> = std::fs::read_to_string(&record)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .map(|v| v.into_iter().collect());
    if let Some(last) = &last {
        let src_now = mod_files_by_lower(src);
        let dst_now = mod_files_by_lower(dst);
        for low in last {
            if !dst_now.contains_key(low) {
                if let Some(real) = src_now.get(low) {
                    let from = src.join(real);
                    let _ = std::fs::rename(&from, src.join(format!("{real}.disabled")));
                }
            }
        }
        for (low, real) in &dst_now {
            if !last.contains(low) && !src_now.contains_key(low) {
                let _ = std::fs::copy(dst.join(real), src.join(real));
            }
        }
    }
    let copied = sync_dir_incremental(src, dst, true, false, 0);
    let names: Vec<String> = mod_files_by_lower(src).into_keys().collect();
    let _ = atomic_write(&record, &serde_json::to_string(&names).unwrap_or_else(|_| "[]".into()));
    copied
}

fn write_prism_instance_cfg(inst_dir: &Path, display_name: &str, ram_mb: u64) -> Result<(), String> {
    update_prism_instance_cfg_memory(&inst_dir.join("instance.cfg"), Some(display_name), ram_mb)
}

/// Create or sync a full Prism Launcher instance from any modpack folder (`game_dir`), writing
/// `mmc-pack.json`, `instance.cfg` (with memory allocation), and syncing mods, shaders, resource
/// packs, configs, KubeJS, datapacks, `options.txt`, and worlds into `.minecraft/`.
pub fn provision_prism_instance(
    prism_instances: &Path,
    source_game_dir: &Path,
    pack_name: &str,
    mc_version: &str,
    loader: &str,
    loader_version: Option<&str>,
    ram_mb: u64,
    progress: &dyn Fn(String),
) -> Result<(String, usize, bool), String> {
    let mc = mc_version.trim();
    if mc.is_empty() {
        return Err("Não consegui descobrir qual versão do Minecraft este modpack usa para criar a instância no Prism.".into());
    }
    let ld = loader.trim().to_ascii_lowercase();
    let resolved_lv = match loader_version.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => match ld.as_str() {
            "fabric" => {
                progress(format!("Consultando a versão estável do Fabric para {mc}…"));
                latest_stable_fabric(mc)?
            }
            "forge" | "neoforge" => {
                progress(format!("Consultando a versão recomendada do {ld} para {mc}…"));
                loader_release(&ld, mc)?
            }
            _ => String::new(),
        },
    };

    let base_slug = slug(pack_name);
    let folder = if base_slug.is_empty() {
        format!("{}-{mc}", if ld.is_empty() { "minecraft" } else { &ld })
    } else if base_slug.contains(mc) {
        base_slug
    } else {
        format!("{base_slug}-{mc}")
    };
    let inst = prism_instances.join(&folder);
    let dst_gd = inst.join(".minecraft");
    let created_new = !inst.join("instance.cfg").is_file();

    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        std::fs::create_dir_all(dst_gd.join(sub)).map_err(|e| format!("Não consegui criar a pasta da instância no Prism: {e}"))?;
    }

    // Sync modpack files BEFORE writing instance.cfg so Prism's watcher only sees a complete instance.
    let mut copied = 0usize;
    if norm_path_str(source_game_dir) != norm_path_str(&dst_gd) {
        progress("Copiando mods, shaders e texturas para o Prism Launcher…".into());
        copied += sync_mods_keeping_copy_changes(&source_game_dir.join("mods"), &dst_gd.join("mods"));
        copied += sync_dir_incremental(&source_game_dir.join("shaderpacks"), &dst_gd.join("shaderpacks"), false, false, 0);
        copied += sync_dir_incremental(&source_game_dir.join("resourcepacks"), &dst_gd.join("resourcepacks"), false, false, 0);
        progress("Copiando configurações e mundos para o Prism Launcher…".into());
        for sub in [
            "config",
            "defaultconfigs",
            "kubejs",
            "datapacks",
            "scripts",
            "global_packs",
            "paxi",
            "openloader",
            "local",
            "patchouli_books",
        ] {
            copied += sync_dir_incremental(&source_game_dir.join(sub), &dst_gd.join(sub), false, false, 0);
        }
        for fname in ["options.txt", "servers.dat"] {
            let src_f = source_game_dir.join(fname);
            let dst_f = dst_gd.join(fname);
            if src_f.is_file() && !dst_f.is_file() && std::fs::copy(&src_f, &dst_f).is_ok() {
                copied += 1;
            }
        }
        copied += sync_dir_incremental(&source_game_dir.join("saves"), &dst_gd.join("saves"), false, true, 0);
    }

    let mut components = vec![json!({"uid": "net.minecraft", "version": mc, "important": true})];
    match ld.as_str() {
        "fabric" => {
            components.push(json!({"uid": "net.fabricmc.intermediary", "version": mc, "dependencyOnly": true}));
            components.push(json!({"uid": "net.fabricmc.fabric-loader", "version": resolved_lv}));
        }
        "forge" => {
            components.push(json!({"uid": "net.minecraftforge", "version": resolved_lv}));
        }
        "neoforge" => {
            components.push(json!({"uid": "net.neoforged", "version": resolved_lv}));
        }
        "quilt" => {
            if !resolved_lv.is_empty() {
                components.push(json!({"uid": "org.quiltmc.quilt-loader", "version": resolved_lv}));
            }
        }
        _ => {}
    }
    let mmc_pack = json!({"components": components, "formatVersion": 1});
    atomic_write(
        &inst.join("mmc-pack.json"),
        &(serde_json::to_string_pretty(&mmc_pack).unwrap_or_default() + "\n"),
    )?;
    write_prism_instance_cfg(&inst, pack_name, ram_mb.max(2048))?;
    Ok((folder, copied, created_new))
}

/// Ensure a profile entry pointing directly to `game_dir` exists in the Official Launcher's
/// `launcher_profiles.json` (installing its loader metadata in `versions/` if missing) and bump
/// `lastUsed` so the Official Launcher opens with it pre-selected.
fn ensure_official_profile_for_launch(
    mc_dir: &Path,
    game_dir: &Path,
    pack_name: &str,
    mc_version: Option<&str>,
    loader: Option<&str>,
    loader_version: Option<&str>,
    ram_gb: u64,
    progress: &dyn Fn(String),
) -> Result<(String, bool), String> {
    if let Some(existing_name) = select_official_profile_for_launch(mc_dir, game_dir) {
        // Keep the Official Launcher profile's -Xmx aligned with the pack's configured RAM.
        let lp_path = mc_dir.join("launcher_profiles.json");
        if let Ok(raw) = std::fs::read_to_string(&lp_path) {
            if let Ok(mut lp) = serde_json::from_str::<Value>(&raw) {
                let target_norm = norm_path_str(game_dir);
                let mc_norm = norm_path_str(mc_dir);
                let mut touched = false;
                if let Some(profiles) = lp["profiles"].as_object_mut() {
                    for (_key, entry) in profiles.iter_mut() {
                        let gd = entry["gameDir"].as_str().unwrap_or("").trim();
                        let matches = if !gd.is_empty() {
                            norm_path_str(Path::new(gd)) == target_norm
                        } else {
                            target_norm == mc_norm
                        };
                        if matches {
                            let next = update_jvm_xmx(entry["javaArgs"].as_str(), ram_gb.clamp(2, 64));
                            if entry["javaArgs"].as_str() != Some(next.as_str()) {
                                entry["javaArgs"] = json!(next);
                                touched = true;
                            }
                        }
                    }
                }
                if touched {
                    let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
                    let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
                    let _ = atomic_write(&lp_path, &text);
                }
            }
        }
        return Ok((existing_name, false));
    }
    let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("Não consegui identificar a versão do Minecraft deste modpack para registrar no Launcher oficial.".into());
    };
    let ld = loader.unwrap_or("vanilla").trim().to_ascii_lowercase();
    let version_id = match ld.as_str() {
        "vanilla" | "" => mc.to_string(),
        "fabric" => {
            let det = detect_official(mc_dir);
            if let Some(p) = det.profiles.iter().find(|p| p.loader == "fabric" && p.mc_version.as_deref() == Some(mc)) {
                p.profile_name.clone()
            } else {
                progress(format!("Preparando o Fabric {mc} no Launcher oficial…"));
                let lv = match loader_version.map(str::trim).filter(|s| !s.is_empty()) {
                    Some(v) => v.to_string(),
                    None => latest_stable_fabric(mc)?,
                };
                let url = format!("{FABRIC_META}/versions/loader/{}/{}/profile/json", http::url_encode(mc), http::url_encode(&lv));
                let body = http::get_text(&url).map_err(|e| format!("Servidor do Fabric respondeu: {e}"))?;
                let vid = format!("fabric-loader-{lv}-{mc}");
                let vdir = mc_dir.join("versions").join(&vid);
                std::fs::create_dir_all(&vdir).map_err(|e| e.to_string())?;
                atomic_write(&vdir.join(format!("{vid}.json")), &body)?;
                vid
            }
        }
        "forge" | "neoforge" => {
            let det = detect_official(mc_dir);
            let want_lv = loader_version.map(str::trim).filter(|s| !s.is_empty());
            if let Some(p) = det.profiles.iter().find(|p| {
                p.loader == ld
                    && p.mc_version.as_deref() == Some(mc)
                    && want_lv.map(|req| p.loader_version.as_deref() == Some(req)).unwrap_or(true)
            }) {
                p.profile_name.clone()
            } else {
                let env_off = Env::Official { mc_dir: mc_dir.to_path_buf() };
                let res = install_forge_or_neoforge(&env_off, &ld, mc, Some(pack_name), want_lv, progress);
                if res["success"].as_bool() != Some(true) {
                    return Err(res["error"].as_str().unwrap_or("Falha ao preparar loader no Launcher oficial.").to_string());
                }
                res["profileName"].as_str().unwrap_or(mc).to_string()
            }
        }
        _ => mc.to_string(),
    };

    let lp_path = mc_dir.join("launcher_profiles.json");
    let raw = std::fs::read_to_string(&lp_path).map_err(|_| "launcher_profiles.json não encontrado. Abra o Minecraft Launcher oficial uma vez primeiro.".to_string())?;
    let mut lp: Value = serde_json::from_str(&raw).map_err(|e| format!("launcher_profiles.json inválido: {e}"))?;
    let Some(profiles) = lp["profiles"].as_object_mut() else {
        return Err("launcher_profiles.json sem lista de perfis.".into());
    };
    let key = format!("packpilot-{}-{}", slug(pack_name), slug(mc));
    profiles.insert(
        key,
        json!({
            "name": pack_name,
            "type": "custom",
            "created": now_iso(),
            "lastUsed": now_iso(),
            "lastVersionId": version_id,
            "icon": "Furnace",
            "gameDir": s(game_dir),
            "javaArgs": update_jvm_xmx(None, ram_gb.clamp(2, 64)),
        }),
    );
    let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
    let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
    atomic_write(&lp_path, &text)?;
    Ok((pack_name.to_string(), true))
}

/// Launch a modpack through the user's chosen launcher (`"auto"`, `"official"`, `"prism"`,
/// `"modrinth"`, or `"curseforge"`). Automatically provisions the instance in Prism Launcher
/// (writing `mmc-pack.json`, `instance.cfg` with RAM, and syncing mods/shaders/configs/worlds)
/// or registers the profile in Official Launcher when the modpack comes from another launcher!
pub fn launch_profile_with_hints(
    env: &Env,
    game_dir: &Path,
    chosen_launcher: &str,
    hints: &LaunchHints,
    progress: &dyn Fn(String),
) -> Result<Value, String> {
    let owner = owner_launcher_of(env, game_dir);
    let installed = detect_installed_launchers();
    let pick_id = match chosen_launcher.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => {
            if owner != "unknown" && installed.iter().any(|l| l.id == owner && l.installed) {
                owner.as_str()
            } else {
                installed
                    .iter()
                    .find(|l| l.installed)
                    .map(|l| l.id)
                    .ok_or("Nenhum launcher do Minecraft (Oficial, Prism, Modrinth ou CurseForge) foi encontrado neste computador.")?
            }
        }
        "official" | "normal" | "oficial" => "official",
        "prism" | "prismlauncher" => "prism",
        "modrinth" => "modrinth",
        "curseforge" | "cf" => "curseforge",
        other => return Err(format!("Launcher desconhecido: \"{other}\". Escolha official, prism, modrinth ou curseforge.")),
    };

    let launcher_info = installed
        .iter()
        .find(|l| l.id == pick_id && l.installed)
        .ok_or_else(|| format!("O {} não foi encontrado instalado neste computador.", launcher_display_name(pick_id)))?;

    let (pack_label, mc_ver, loader, mut loader_ver) = resolve_pack_metadata(env, game_dir, hints);
    // Auto-repair NeoForge 21.1.262+ + Forgified Fabric API < 0.116.15 custom_payload crash before launching!
    let mut compat_fix_note: Option<String> = None;
    if let Ok(Some((old_v, new_v))) = repair_neoforge_ffapi_compat(env, game_dir, loader.as_deref(), loader_ver.as_deref(), progress) {
        loader_ver = Some(new_v.clone());
        compat_fix_note = Some(format!(" (NeoForge ajustado automaticamente de {old_v} → {new_v} para corrigir o erro de custom_payload!)"));
    } else if detect_neoforge_ffapi_issue(game_dir, loader.as_deref(), loader_ver.as_deref()).is_some() {
        // Source pack from another launcher (e.g. Official/CurseForge) being provisioned into Prism/Official:
        // use the safe NeoForge version directly for the new instance.
        let safe_v = read_pinned_loader_version(game_dir)
            .filter(|v| !is_neoforge_ffapi_broken(v))
            .unwrap_or_else(|| SAFE_NEOFORGE_1_21_1_FFAPI.to_string());
        let old_v = loader_ver.clone().unwrap_or_default();
        loader_ver = Some(safe_v.clone());
        compat_fix_note = Some(format!(" (NeoForge ajustado automaticamente de {old_v} → {safe_v} para evitar o erro de custom_payload!)"));
    }
    let fix_suffix = compat_fix_note.as_deref().unwrap_or("");
    let ram_plan = recommend_profile_ram(env, game_dir, None, ShaderRamTier::Auto, None);
    let target_ram_gb = ram_plan.current_ram_gb().unwrap_or(ram_plan.recommended_gb);
    let target_ram_mb = target_ram_gb * 1024;

    match pick_id {
        "prism" => {
            // If this folder is already a Prism instance, launch it directly!
            if let Some(inst_dir) = find_prism_instance_dir(game_dir) {
                let inst = inst_dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                if !inst.is_empty() {
                    if compat_fix_note.is_some() {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    spawn_detached(&launcher_info.target, &["--launch", &inst])?;
                    return Ok(json!({
                        "success": true,
                        "launcher": "prism",
                        "launcherLabel": launcher_info.label,
                        "directLaunch": true,
                        "provisioned": false,
                        "loaderFixed": compat_fix_note.is_some(),
                        "instance": inst,
                        "message": format!("Iniciando \"{pack_label}\" direto pelo Prism Launcher!{fix_suffix}"),
                    }));
                }
            }
            // Otherwise, automatically create & sync a real Prism instance with loader, RAM, mods, shaders, configs and worlds!
            let prism_root = match env {
                Env::Prism { instances_dir, .. } => instances_dir.clone(),
                _ => prism_instances_dir(&default_prism_dir()),
            };
            std::fs::create_dir_all(&prism_root).map_err(|e| format!("Não consegui acessar a pasta de instâncias do Prism Launcher: {e}"))?;
            let mc_s = mc_ver.as_deref().ok_or_else(|| {
                format!("Não consegui identificar a versão do Minecraft de \"{pack_label}\" para criar a instância no Prism Launcher.")
            })?;
            let ld_s = loader.as_deref().unwrap_or("fabric");
            let (inst_folder, copied, created_new) = provision_prism_instance(
                &prism_root,
                game_dir,
                &pack_label,
                mc_s,
                ld_s,
                loader_ver.as_deref(),
                target_ram_mb,
                progress,
            )?;
            // Give a running Prism Launcher a brief moment to notice the new instance.cfg via QFileSystemWatcher.
            std::thread::sleep(std::time::Duration::from_millis(400));
            spawn_detached(&launcher_info.target, &["--launch", &inst_folder])?;
            let msg = if created_new {
                format!("Instância \"{pack_label}\" ({mc_s} {ld_s}, {target_ram_gb} GB de RAM, {copied} arquivo(s)) criada no Prism Launcher e iniciando agora!{fix_suffix}")
            } else if copied > 0 {
                format!("Instância \"{pack_label}\" sincronizada no Prism Launcher ({copied} arquivo(s) atualizado(s), {target_ram_gb} GB de RAM) e iniciando agora!{fix_suffix}")
            } else {
                format!("Iniciando \"{pack_label}\" direto pelo Prism Launcher ({target_ram_gb} GB de RAM)!{fix_suffix}")
            };
            Ok(json!({
                "success": true,
                "launcher": "prism",
                "launcherLabel": launcher_info.label,
                "directLaunch": true,
                "provisioned": created_new,
                "loaderFixed": compat_fix_note.is_some(),
                "filesSynced": copied,
                "instance": inst_folder,
                "ramGb": target_ram_gb,
                "message": msg,
            }))
        }
        "official" => {
            let mut provisioned = false;
            let selected = if let Some(mc_dir) = find_official_mc_dir(env, game_dir) {
                match ensure_official_profile_for_launch(
                    &mc_dir,
                    game_dir,
                    &pack_label,
                    mc_ver.as_deref(),
                    loader.as_deref(),
                    loader_ver.as_deref(),
                    target_ram_gb,
                    progress,
                ) {
                    Ok((name, created)) => {
                        provisioned = created;
                        Some(name)
                    }
                    Err(_) => select_official_profile_for_launch(&mc_dir, game_dir),
                }
            } else {
                None
            };
            spawn_detached(&launcher_info.target, &[])?;
            let msg = match (selected.as_deref(), provisioned) {
                (Some(name), true) => format!("Perfil \"{name}\" criado no Minecraft Launcher oficial ({target_ram_gb} GB de RAM) e já selecionado — se o launcher já estava aberto, reinicie-o e clique em Jogar!{fix_suffix}"),
                (Some(name), false) => format!("Abrindo o Minecraft Launcher oficial com o perfil \"{name}\" selecionado — é só clicar em Jogar!{fix_suffix}"),
                (None, _) => format!("Minecraft Launcher oficial aberto! (\"{pack_label}\" está na pasta de outro launcher: {}.){fix_suffix}", launcher_display_name(&owner)),
            };
            Ok(json!({
                "success": true,
                "launcher": "official",
                "launcherLabel": launcher_info.label,
                "directLaunch": false,
                "provisioned": provisioned,
                "loaderFixed": compat_fix_note.is_some(),
                "selectedProfile": selected,
                "message": msg,
            }))
        }
        "modrinth" => {
            spawn_detached(&launcher_info.target, &[])?;
            Ok(json!({
                "success": true,
                "launcher": "modrinth",
                "launcherLabel": launcher_info.label,
                "directLaunch": false,
                "message": format!("Abrindo o Modrinth App! Clique em Jogar no perfil \"{pack_label}\"."),
            }))
        }
        "curseforge" => {
            spawn_detached(&launcher_info.target, &[])?;
            let prism_tip = if installed.iter().any(|l| l.id == "prism" && l.installed) {
                " (Dica: se preferir iniciar o jogo direto em 1 clique sem abrir o CurseForge, escolha Prism Launcher ao lado de Jogar.)"
            } else {
                ""
            };
            Ok(json!({
                "success": true,
                "launcher": "curseforge",
                "launcherLabel": launcher_info.label,
                "directLaunch": false,
                "message": format!("Abrindo o CurseForge App! Clique em Jogar no perfil \"{pack_label}\".{prism_tip}"),
            }))
        }
        _ => unreachable!(),
    }
}

/// Resolve a Prism Launcher `Env` directly (ignoring whether Official is the default).
pub fn prism_env_for_prefs(p: &LauncherPrefs) -> Option<Env> {
    let prism = if p.prism_dir.trim().is_empty() {
        default_prism_dir()
    } else {
        PathBuf::from(p.prism_dir.trim())
    };
    let inst = prism_instances_dir(&prism);
    if prism.is_dir() || inst.is_dir() || find_prism_launcher_target().is_some() {
        Some(Env::Prism { data_dir: prism, instances_dir: inst })
    } else {
        None
    }
}
