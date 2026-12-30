use super::*;

#[derive(Clone, Debug, Default)]
pub struct LauncherPrefs {
    /// "auto", "official" or "prism".
    pub launcher: String,
    pub minecraft_dir: String,
    pub prism_dir: String,
}

#[derive(Clone, Debug)]
pub enum Env {
    Official { mc_dir: PathBuf },
    Prism { data_dir: PathBuf, instances_dir: PathBuf },
}

pub fn default_official_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join(".minecraft");
        }
    }
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    {
        return home.join("Library").join("Application Support").join("minecraft");
    }
    #[allow(unreachable_code)]
    {
        let a = home.join(".minecraft");
        let b = home.join(".var").join("app").join("com.mojang.Minecraft").join(".minecraft");
        if a.join("launcher_profiles.json").exists() || !b.exists() {
            a
        } else {
            b
        }
    }
}

pub fn default_prism_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("PrismLauncher");
        }
    }
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("PrismLauncher")
}

pub(super) fn prism_instances_dir(data_dir: &Path) -> PathBuf {
    if let Ok(cfg) = std::fs::read_to_string(data_dir.join("prismlauncher.cfg")) {
        for line in cfg.lines() {
            if let Some(v) = line.strip_prefix("InstanceDir=") {
                let v = v.trim();
                if !v.is_empty() {
                    let p = PathBuf::from(v);
                    return if p.is_absolute() { p } else { data_dir.join(p) };
                }
            }
        }
    }
    data_dir.join("instances")
}

pub fn resolve_env(p: &LauncherPrefs) -> Env {
    let official = if p.minecraft_dir.trim().is_empty() { default_official_dir() } else { PathBuf::from(p.minecraft_dir.trim()) };
    let prism = if p.prism_dir.trim().is_empty() { default_prism_dir() } else { PathBuf::from(p.prism_dir.trim()) };
    let prism_env = || Env::Prism { instances_dir: prism_instances_dir(&prism), data_dir: prism.clone() };
    match p.launcher.as_str() {
        "prism" => prism_env(),
        "official" => Env::Official { mc_dir: official },
        _ => {
            if official.join("launcher_profiles.json").exists() || !prism.exists() {
                Env::Official { mc_dir: official }
            } else {
                prism_env()
            }
        }
    }
}

pub(super) fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

pub fn detect_minecraft_path(env: &Env) -> Value {
    match env {
        Env::Official { mc_dir } => json!({
            "launcher": "official",
            "minecraftDir": s(mc_dir),
            "modsDir": s(&mc_dir.join("mods")),
            "exists": mc_dir.exists(),
            "launcherProfilesExists": mc_dir.join("launcher_profiles.json").exists(),
        }),
        Env::Prism { data_dir, instances_dir } => json!({
            "launcher": "prism",
            "minecraftDir": s(data_dir),
            "instancesDir": s(instances_dir),
            "exists": data_dir.exists(),
            "launcherProfilesExists": instances_dir.exists(),
        }),
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub loader: String,
    pub profile_name: String,
    pub mc_version: Option<String>,
    pub loader_version: Option<String>,
    pub display_name: Option<String>,
    pub launcher_entry_key: Option<String>,
    pub game_dir: Option<String>,
    pub mods_dir: String,
    pub shaderpacks_dir: String,
    pub resourcepacks_dir: String,
    pub isolated: bool,
    pub managed_by_modbot: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub fn launcher_id(p: &Profile) -> &'static str {
    for id in ["modrinth", "curseforge", "atlauncher"] {
        if p.profile_name.starts_with(&format!("{id}-")) {
            return id;
        }
    }
    if Path::new(&p.mods_dir)
        .ancestors()
        .take(4)
        .any(|p| p.join("mmc-pack.json").is_file())
    {
        "prism"
    } else {
        "official"
    }
}

impl Profile {
    pub fn title(&self) -> String {
        let loader = match self.loader.as_str() {
            "fabric" => "Fabric",
            "forge" => "Forge",
            "neoforge" => "NeoForge",
            "quilt" => "Quilt",
            other => other,
        };
        let mc = self.mc_version.clone().unwrap_or_else(|| "?".into());
        match &self.display_name {
            Some(d) if !d.is_empty() && !d.starts_with("fabric-loader-") => format!("{d} ({loader} {mc})"),
            _ => format!("{loader} {mc}"),
        }
    }
}

pub struct Detection {
    pub profiles: Vec<Profile>,
    pub shared_mods_dir: String,
    pub shared_shaderpacks_dir: String,
    pub shared_resourcepacks_dir: String,
}

impl Detection {
    pub fn to_json(&self) -> Value {
        json!({
            "profiles": self.profiles,
            "sharedModsDir": self.shared_mods_dir,
            "sharedShaderpacksDir": self.shared_shaderpacks_dir,
            "sharedResourcepacksDir": self.shared_resourcepacks_dir,
        })
    }
}

/// Loader and versions from a versions/ folder name (main.js:2064-2110).
pub(super) fn classify(name: &str) -> Option<(String, Option<String>, Option<String>)> {
    if let Some(rest) = name.strip_prefix("fabric-loader-") {
        let dash = rest.find('-')?;
        let lv = &rest[..dash];
        let mc = &rest[dash + 1..];
        if mc.is_empty() {
            return None;
        }
        return Some(("fabric".into(), Some(mc.into()), (!lv.is_empty()).then(|| lv.to_string())));
    }
    if let Some(rest) = name.strip_prefix("quilt-loader-") {
        let dash = rest.find('-')?;
        return Some(("quilt".into(), Some(rest[dash + 1..].to_string()), Some(rest[..dash].to_string())));
    }
    if let Some(idx) = name.find("-forge-") {
        if idx > 0 {
            return Some(("forge".into(), Some(name[..idx].to_string()), Some(name[idx + 7..].to_string()).filter(|s| !s.is_empty())));
        }
    }
    let lower = name.to_lowercase();
    if let Some(v) = lower.strip_prefix("neoforge-") {
        return Some(("neoforge".into(), None, Some(v.to_string())));
    }
    None
}

/// Fallback: read `inheritsFrom` and the id from the version JSON.
fn read_version_json(versions: &Path, name: &str) -> Option<(String, Option<String>, Option<String>)> {
    let text = std::fs::read_to_string(versions.join(name).join(format!("{name}.json"))).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let inherits = v["inheritsFrom"].as_str()?.to_string();
    let blob = text.to_lowercase();
    let loader = if blob.contains("net.neoforged") {
        "neoforge"
    } else if blob.contains("net.minecraftforge") {
        "forge"
    } else if blob.contains("net.fabricmc:fabric-loader") {
        "fabric"
    } else if blob.contains("org.quiltmc") {
        "quilt"
    } else {
        return None;
    };
    Some((loader.into(), Some(inherits), None))
}

pub(super) struct LauncherEntry {
    pub(super) key: String,
    name: Option<String>,
    game_dir: Option<String>,
}

pub(super) fn read_launcher_entries(mc: &Path) -> HashMap<String, Vec<LauncherEntry>> {
    let mut map: HashMap<String, Vec<LauncherEntry>> = HashMap::new();
    let Ok(text) = std::fs::read_to_string(mc.join("launcher_profiles.json")) else { return map };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return map };
    if let Some(obj) = v["profiles"].as_object() {
        for (key, e) in obj {
            if let Some(last) = e["lastVersionId"].as_str() {
                map.entry(last.to_string()).or_default().push(LauncherEntry {
                    key: key.clone(),
                    name: e["name"].as_str().map(|s| s.to_string()),
                    game_dir: e["gameDir"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string()),
                });
            }
        }
    }
    map
}

pub(super) fn usable_game_dir(p: &str) -> bool {
    let path = Path::new(p);
    path.is_absolute() && (path.exists() || path.parent().map(|x| x.exists()).unwrap_or(false))
}

pub fn default_modrinth_profiles_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("ModrinthApp").join("profiles");
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        return home.join("Library").join("Application Support").join("ModrinthApp").join("profiles");
    }
    #[allow(unreachable_code)]
    {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("ModrinthApp").join("profiles")
    }
}

pub fn default_curseforge_instances_dir() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "windows")]
    {
        return home.join("curseforge").join("minecraft").join("Instances");
    }
    #[cfg(target_os = "macos")]
    {
        return home.join("Documents").join("curseforge").join("minecraft").join("Instances");
    }
    #[allow(unreachable_code)]
    home.join("curseforge").join("minecraft").join("Instances")
}

/// Locations where the CurseForge App (Overwolf or standalone) stores its authoritative
/// `MinecraftGameInstance.json` instance registry — including custom install paths on other drives.
pub fn curseforge_registry_paths() -> Vec<PathBuf> {
    #[cfg_attr(not(any(windows, target_os="macos")), allow(unused_mut))]
    let mut out = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            out.push(PathBuf::from(&local).join(r"Overwolf\Curse\GameInstances\MinecraftGameInstance.json"));
            out.push(PathBuf::from(&local).join(r"CurseForge\GameInstances\MinecraftGameInstance.json"));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            out.push(PathBuf::from(&appdata).join(r"CurseForge\GameInstances\MinecraftGameInstance.json"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = dirs::home_dir() {
            out.push(home.join("Library/Application Support/CurseForge/GameInstances/MinecraftGameInstance.json"));
        }
    }
    out
}

pub fn detect_profiles(env: &Env) -> Detection {
    let mut det = match env {
        Env::Official { mc_dir } => detect_official(mc_dir),
        Env::Prism { instances_dir, .. } => detect_prism(instances_dir),
    };
    // Also discover all other launchers automatically (Prism, Official, Modrinth App, CurseForge App).
    let mut extra = Vec::new();
    match env {
        Env::Official { .. } => {
            let prism_root = default_prism_dir();
            let prism_inst = prism_instances_dir(&prism_root);
            if prism_inst.is_dir() {
                for mut pr in detect_prism(&prism_inst).profiles {
                    if let Some(d) = pr.display_name.as_mut() {
                        if !d.contains("Prism") {
                            d.push_str(" · Prism");
                        }
                    }
                    extra.push(pr);
                }
            }
        }
        Env::Prism { .. } => {
            let official_root = default_official_dir();
            if official_root.is_dir() {
                for mut pr in detect_official(&official_root).profiles {
                    if let Some(d) = pr.display_name.as_mut() {
                        if !d.contains("Oficial") {
                            d.push_str(" · Oficial");
                        }
                    }
                    extra.push(pr);
                }
            }
        }
    }
    #[cfg(target_os="linux")]
    if let Some(home) = dirs::home_dir() { extra.extend(linux_profiles(&home)); }
    #[cfg(not(target_os="linux"))]
    if let Some(data) = dirs::data_dir() {
        extra.extend(atlauncher_profiles([data.join("ATLauncher/instances")]));
    }
    let mr_dir = default_modrinth_profiles_dir();
    if mr_dir.is_dir() {
        extra.extend(detect_modrinth_app(&mr_dir));
    }
    // CurseForge registry first (captures custom install folders on any drive with exact metadata),
    // then default CurseForge Instances folder as fallback.
    for reg in curseforge_registry_paths() {
        if reg.is_file() {
            extra.extend(detect_curseforge_from_registry(&reg));
        }
    }
    let cf_dir = default_curseforge_instances_dir();
    if cf_dir.is_dir() {
        extra.extend(detect_curseforge(&cf_dir));
    }
    for pr in extra {
        let key = pr.mods_dir.to_lowercase().replace('\\', "/");
        if !det.profiles.iter().any(|e| e.mods_dir.to_lowercase().replace('\\', "/") == key) {
            det.profiles.push(pr);
        }
    }
    // Put real isolated modpacks (especially ones that actually have mods) first,
    // and empty shared `.minecraft` loader entries last.
    det.profiles.sort_by_key(|pr| {
        let has_mods = std::fs::read_dir(&pr.mods_dir)
            .ok()
            .and_then(|mut rd| rd.find(|e| e.as_ref().map(|x| x.path().is_file()).unwrap_or(false)))
            .is_some();
        match (pr.isolated, has_mods) {
            (true, true) => 0u8,
            (true, false) => 1u8,
            (false, true) => 2u8,
            (false, false) => 3u8,
        }
    });
    det
}

/// Pack facts the current Modrinth App keeps in its own `app.db` (next to `profiles/`),
/// keyed by the instance folder name: (display name, game version, loader, loader version).
/// Opened read-only; any failure (old app, locked file) just yields nothing.
fn modrinth_db_meta(profiles_dir: &Path) -> std::collections::HashMap<String, (String, String, String, String)> {
    let mut out = std::collections::HashMap::new();
    let Some(db) = profiles_dir.parent().map(|p| p.join("app.db")) else { return out };
    if !db.is_file() {
        return out;
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = rusqlite::Connection::open_with_flags(&db, flags) else { return out };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
    let sql = "SELECT i.path, COALESCE(i.name, ''), COALESCE(c.game_version, ''), COALESCE(c.loader, ''), COALESCE(c.loader_version, '') \
               FROM instances i JOIN instance_content_sets c ON c.id = i.applied_content_set_id";
    let Ok(mut stmt) = conn.prepare(sql) else { return out };
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
    });
    if let Ok(rows) = rows {
        for (path, name, gv, loader, lv) in rows.flatten() {
            out.insert(path, (name, gv, loader, lv));
        }
    }
    out
}

/// Detect instances installed by the Modrinth App (`profiles/<name>/profile.json`, or the
/// current app's `app.db`).
pub fn detect_modrinth_app(profiles_dir: &Path) -> Vec<Profile> {
    let db_meta = modrinth_db_meta(profiles_dir);
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(profiles_dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    dirs.sort();
    for dir in dirs {
        let folder = dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        if folder.starts_with('.') {
            continue;
        }
        let meta = std::fs::read_to_string(dir.join("profile.json"))
            .or_else(|_| std::fs::read_to_string(dir.join("metadata.json")))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let has_mods = dir.join("mods").is_dir();
        let db = db_meta.get(&folder);
        if meta.is_none() && db.is_none() && !has_mods {
            continue;
        }
        let nonempty = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        let name = meta
            .as_ref()
            .and_then(|v| v["name"].as_str())
            .and_then(nonempty)
            .or_else(|| db.and_then(|d| nonempty(&d.0)))
            .unwrap_or_else(|| folder.clone());
        let mc_version = meta
            .as_ref()
            .and_then(|v| v["game_version"].as_str().or_else(|| v["metadata"]["game_version"].as_str()))
            .map(|s| s.to_string())
            .or_else(|| db.and_then(|d| nonempty(&d.1)));
        let loader_raw = meta
            .as_ref()
            .and_then(|v| v["loader"].as_str().or_else(|| v["metadata"]["loader"].as_str()))
            .map(|s| s.to_string())
            .or_else(|| db.and_then(|d| nonempty(&d.2)))
            .unwrap_or_else(|| "fabric".into())
            .to_lowercase();
        let loader = match loader_raw.as_str() {
            "fabric" | "forge" | "neoforge" | "quilt" => loader_raw,
            "vanilla" => "vanilla".into(),
            _ => "fabric".into(),
        };
        let loader_version = meta
            .as_ref()
            .and_then(|v| v["loader_version"].as_str().or_else(|| v["metadata"]["loader_version"]["id"].as_str()))
            .map(|s| s.to_string())
            .or_else(|| db.and_then(|d| nonempty(&d.3)));
        out.push(Profile {
            loader,
            profile_name: format!("modrinth-{folder}"),
            mc_version,
            loader_version,
            display_name: Some(format!("{name} · Modrinth")),
            launcher_entry_key: Some(format!("modrinth:{folder}")),
            game_dir: Some(s(&dir)),
            mods_dir: s(&dir.join("mods")),
            shaderpacks_dir: s(&dir.join("shaderpacks")),
            resourcepacks_dir: s(&dir.join("resourcepacks")),
            isolated: true,
            managed_by_modbot: false,
            note: None,
        });
    }
    out
}

fn parse_curseforge_loader(meta: &Value, mc_version: Option<&str>) -> (String, Option<String>) {
    let ml_name = meta["baseModLoader"]["name"].as_str().unwrap_or("").trim();
    let ml_low = ml_name.to_ascii_lowercase();
    let loader = if ml_low.contains("neoforge") {
        "neoforge"
    } else if ml_low.contains("forge") {
        "forge"
    } else if ml_low.contains("fabric") {
        "fabric"
    } else if ml_low.contains("quilt") {
        "quilt"
    } else if ml_low.is_empty() {
        "vanilla"
    } else {
        "forge"
    };
    let explicit_ver = meta["baseModLoader"]["forgeVersion"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let loader_version = explicit_ver.or_else(|| {
        // Parse e.g. "neoforge-21.1.72", "forge-47.4.0", "fabric-0.19.3-1.20.1"
        for prefix in ["neoforge-", "forge-", "fabric-", "quilt-"] {
            if let Some(rest) = ml_low.strip_prefix(prefix) {
                let mut v = rest.to_string();
                if let Some(mc) = mc_version {
                    let suffix = format!("-{}", mc.to_ascii_lowercase());
                    if let Some(stripped) = v.strip_suffix(&suffix) {
                        v = stripped.to_string();
                    }
                }
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
        None
    });
    (loader.into(), loader_version)
}

/// Detect CurseForge instances registered in Overwolf / Standalone CurseForge's
/// `MinecraftGameInstance.json` (works even when the user chose a custom CurseForge folder/drive).
pub fn detect_curseforge_from_registry(registry_path: &Path) -> Vec<Profile> {
    let mut out = Vec::new();
    let Ok(text) = std::fs::read_to_string(registry_path) else { return out };
    let Ok(val) = serde_json::from_str::<Value>(&text) else { return out };
    let Some(arr) = val.as_array() else { return out };
    for entry in arr {
        let Some(raw_path) = entry["installPath"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let clean_path = raw_path.trim_end_matches(['\\', '/']);
        let dir = PathBuf::from(clean_path);
        if !dir.is_dir() {
            continue;
        }
        let folder = dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "curseforge".into());
        let name = entry["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| folder.clone());
        let mc_version = entry["gameVersion"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string());
        let (loader, loader_version) = parse_curseforge_loader(entry, mc_version.as_deref());
        out.push(Profile {
            loader,
            profile_name: format!("curseforge-{folder}"),
            mc_version,
            loader_version,
            display_name: Some(format!("{name} · CurseForge")),
            launcher_entry_key: Some(format!("curseforge:{folder}")),
            game_dir: Some(s(&dir)),
            mods_dir: s(&dir.join("mods")),
            shaderpacks_dir: s(&dir.join("shaderpacks")),
            resourcepacks_dir: s(&dir.join("resourcepacks")),
            isolated: true,
            managed_by_modbot: false,
            note: None,
        });
    }
    out
}

/// Detect instances installed by the CurseForge App (`Instances/<name>/minecraftinstance.json`).
pub fn detect_curseforge(instances_dir: &Path) -> Vec<Profile> {
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(instances_dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    dirs.sort();
    for dir in dirs {
        let folder = dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        if folder.starts_with('.') {
            continue;
        }
        let meta = std::fs::read_to_string(dir.join("minecraftinstance.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let has_mods = dir.join("mods").is_dir();
        if meta.is_none() && !has_mods {
            continue;
        }
        let name = meta
            .as_ref()
            .and_then(|v| v["name"].as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| folder.clone());
        let mc_version = meta
            .as_ref()
            .and_then(|v| v["gameVersion"].as_str())
            .map(|s| s.to_string());
        let (loader, loader_version) = meta
            .as_ref()
            .map(|m| parse_curseforge_loader(m, mc_version.as_deref()))
            .unwrap_or_else(|| ("forge".into(), None));
        out.push(Profile {
            loader,
            profile_name: format!("curseforge-{folder}"),
            mc_version,
            loader_version,
            display_name: Some(format!("{name} · CurseForge")),
            launcher_entry_key: Some(format!("curseforge:{folder}")),
            game_dir: Some(s(&dir)),
            mods_dir: s(&dir.join("mods")),
            shaderpacks_dir: s(&dir.join("shaderpacks")),
            resourcepacks_dir: s(&dir.join("resourcepacks")),
            isolated: true,
            managed_by_modbot: false,
            note: None,
        });
    }
    out
}

pub(super) fn detect_official(mc: &Path) -> Detection {
    let shared_mods = mc.join("mods");
    let shared_shaders = mc.join("shaderpacks");
    let shared_rp = mc.join("resourcepacks");
    let managed_root = mc.join(MANAGED_DIRNAME);
    let versions = mc.join("versions");
    let mut profiles = Vec::new();
    let entries = read_launcher_entries(mc);
    let mut names: Vec<String> = std::fs::read_dir(&versions)
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    names.sort();
    for name in names {
        let classified = match classify(&name) {
            Some((l, None, lv)) => read_version_json(&versions, &name).map(|(_, mc, _)| (l.clone(), mc, lv.clone())).or(Some((l, None, lv))),
            Some(c) => Some(c),
            None => read_version_json(&versions, &name),
        };
        let Some((loader, mc_version, loader_version)) = classified else { continue };
        let matching = entries.get(&name);
        let variants: Vec<Option<&LauncherEntry>> = match matching {
            Some(list) if !list.is_empty() => list.iter().map(Some).collect(),
            _ => vec![None],
        };
        for entry in variants {
            let mut note = None;
            let game_dir = entry.and_then(|e| e.game_dir.clone()).and_then(|g| {
                if usable_game_dir(&g) {
                    Some(g)
                } else {
                    note = Some(format!("The launcher entry points at {g}, a folder that doesn't exist on this computer. Reinstall the loader to repair it."));
                    None
                }
            });
            let isolated = game_dir.as_ref().map(|g| Path::new(g) != mc).unwrap_or(false);
            let base = if isolated { PathBuf::from(game_dir.clone().unwrap()) } else { mc.to_path_buf() };
            let managed = isolated && base.starts_with(&managed_root);
            profiles.push(Profile {
                loader: loader.clone(),
                profile_name: name.clone(),
                mc_version: mc_version.clone(),
                loader_version: loader_version.clone(),
                display_name: entry.and_then(|e| e.name.clone()),
                launcher_entry_key: entry.map(|e| e.key.clone()),
                game_dir: if isolated { game_dir.clone() } else { None },
                mods_dir: s(&if isolated { base.join("mods") } else { shared_mods.clone() }),
                shaderpacks_dir: s(&if isolated { base.join("shaderpacks") } else { shared_shaders.clone() }),
                resourcepacks_dir: s(&if isolated { base.join("resourcepacks") } else { shared_rp.clone() }),
                isolated,
                managed_by_modbot: managed,
                note,
            });
        }
    }
    // Fallback: also surface any isolated modpack folder inside `.minecraft/modbot-profiles/`
    // whose launcher entry was removed or whose version folder isn't linked yet.
    if managed_root.is_dir() {
        let mut mdirs: Vec<PathBuf> = std::fs::read_dir(&managed_root)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
            .unwrap_or_default();
        mdirs.sort();
        for dir in mdirs {
            let key = norm_path_str(&dir.join("mods"));
            if profiles.iter().any(|p| norm_path_str(Path::new(&p.mods_dir)) == key) {
                continue;
            }
            if !dir.join("mods").is_dir() {
                continue;
            }
            let folder = dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            let mc_guess = folder.split('-').next().filter(|p| p.starts_with("1.") || p.starts_with("2")).map(|s| s.to_string());
            let meta=std::fs::read(dir.join(".packpilot-pack.json")).ok()
                .and_then(|v|serde_json::from_slice::<Value>(&v).ok()).unwrap_or_default();
            let loader_guess = meta["loader"].as_str().map(String::from).or_else(||sniff_loader_from_mods(&dir.join("mods"))).unwrap_or_else(|| "fabric".into());
            profiles.push(Profile {
                loader: loader_guess,
                profile_name: folder.clone(),
                mc_version: meta["mcVersion"].as_str().map(String::from).or(mc_guess),
                loader_version: meta["loaderVersion"].as_str().map(String::from),
                display_name: Some(meta["name"].as_str().unwrap_or(&folder).into()),
                launcher_entry_key: None,
                game_dir: Some(s(&dir)),
                mods_dir: s(&dir.join("mods")),
                shaderpacks_dir: s(&dir.join("shaderpacks")),
                resourcepacks_dir: s(&dir.join("resourcepacks")),
                isolated: true,
                managed_by_modbot: true,
                note: None,
            });
        }
    }
    Detection {
        profiles,
        shared_mods_dir: s(&shared_mods),
        shared_shaderpacks_dir: s(&shared_shaders),
        shared_resourcepacks_dir: s(&shared_rp),
    }
}

fn sniff_loader_from_mods(mods_dir: &Path) -> Option<String> {
    let (_, jars) = list_files(&mods_dir.to_string_lossy(), ".jar");
    for f in jars.iter().take(20) {
        if let Ok(file) = std::fs::File::open(mods_dir.join(&f.name)) {
            if let Ok(mut za) = zip::ZipArchive::new(file) {
                if za.by_name("META-INF/neoforge.mods.toml").is_ok() {
                    return Some("neoforge".into());
                }
                if za.by_name("fabric.mod.json").is_ok() {
                    return Some("fabric".into());
                }
                if za.by_name("META-INF/mods.toml").is_ok() {
                    return Some("forge".into());
                }
            }
        }
    }
    None
}

pub(super) fn prism_game_dir(inst: &Path) -> PathBuf {
    let dot = inst.join(".minecraft");
    let plain = inst.join("minecraft");
    if !dot.exists() && plain.exists() {
        plain
    } else {
        dot
    }
}

pub(super) fn detect_prism(instances: &Path) -> Detection {
    let mut profiles = Vec::new();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(instances).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    dirs.sort();
    for inst in dirs {
        let Ok(text) = std::fs::read_to_string(inst.join("mmc-pack.json")) else { continue };
        let Ok(pack) = serde_json::from_str::<Value>(&text) else { continue };
        let mut mc = None;
        let mut loader = None;
        for c in pack["components"].as_array().cloned().unwrap_or_default() {
            let uid = c["uid"].as_str().unwrap_or("");
            let ver = c["version"].as_str().map(|s| s.to_string());
            match uid {
                "net.minecraft" => mc = ver,
                "net.fabricmc.fabric-loader" => loader = Some(("fabric", ver)),
                "net.minecraftforge" => loader = Some(("forge", ver)),
                "net.neoforged" => loader = Some(("neoforge", ver)),
                "org.quiltmc.quilt-loader" => loader = Some(("quilt", ver)),
                _ => {}
            }
        }
        let Some((l, lv)) = loader.or_else(|| {
            let meta: Value=serde_json::from_slice(&std::fs::read(prism_game_dir(&inst).join(".packpilot-pack.json")).ok()?).ok()?;
            (meta["loader"]=="vanilla").then_some(("vanilla",None))
        }) else { continue };
        let name = std::fs::read_to_string(inst.join("instance.cfg"))
            .ok()
            .and_then(|c| c.lines().find_map(|line| line.strip_prefix("name=").map(|v| v.trim().to_string())));
        let gd = prism_game_dir(&inst);
        let folder = inst.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        profiles.push(Profile {
            loader: l.into(),
            profile_name: folder.clone(),
            mc_version: mc,
            loader_version: lv,
            display_name: name.or(Some(folder.clone())),
            launcher_entry_key: Some(folder),
            game_dir: Some(s(&gd)),
            mods_dir: s(&gd.join("mods")),
            shaderpacks_dir: s(&gd.join("shaderpacks")),
            resourcepacks_dir: s(&gd.join("resourcepacks")),
            isolated: true,
            managed_by_modbot: false,
            note: None,
        });
    }
    let shared = instances.join("_none");
    Detection {
        profiles,
        shared_mods_dir: s(&shared.join("mods")),
        shared_shaderpacks_dir: s(&shared.join("shaderpacks")),
        shared_resourcepacks_dir: s(&shared.join("resourcepacks")),
    }
}

#[cfg(any(test, target_os = "linux"))]
fn linux_profiles(home: &Path) -> Vec<Profile> {
    let flat = home.join(".var/app");
    let mut profiles =
        detect_prism(&flat.join("org.prismlauncher.PrismLauncher/data/PrismLauncher/instances")).profiles;
    profiles.extend(detect_modrinth_app(
        &flat.join("com.modrinth.ModrinthApp/data/ModrinthApp/profiles"),
    ));
    profiles.extend(atlauncher_profiles([
        home.join(".local/share/ATLauncher/instances"),
        flat.join("com.atlauncher.ATLauncher/data/ATLauncher/instances"),
    ]));
    profiles
}

fn atlauncher_profiles(roots: impl IntoIterator<Item = PathBuf>) -> Vec<Profile> {
    let mut profiles = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for e in entries.flatten() {
            let dir = e.path();
            let Ok(bytes) = std::fs::read(dir.join("instance.json")) else {
                continue;
            };
            let Ok(meta) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let field = |paths: &[&str]| {
                paths.iter().find_map(|k| {
                    meta.pointer(k)?
                        .as_str()
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                })
            };
            let mc = field(&[
                "/launcher/minecraftVersion",
                "/minecraftVersion",
                "/minecraft/version",
                "/inheritsFrom",
                "/id",
            ]);
            let name = field(&["/launcher/name", "/name"]);
            if mc.is_none() && name.is_none() {
                continue;
            }
            let folder = e.file_name().to_string_lossy().into_owned();
            let kind = field(&[
                "/launcher/loaderVersion/type",
                "/launcher/loaderType",
                "/launcher/loader/type",
                "/loader/type",
                "/loaderType",
                "/loader",
                "/mainClass",
            ])
            .unwrap_or_default()
            .to_lowercase();
            let loader = ["neoforge", "forge", "fabric", "quilt"]
                .into_iter()
                .find(|l| kind.contains(l))
                .map(str::to_owned)
                .or_else(|| sniff_loader_from_mods(&dir.join("mods")))
                .unwrap_or_else(|| "vanilla".into());
            profiles.push(Profile {
                loader,
                profile_name: format!("atlauncher-{folder}"),
                mc_version: mc,
                loader_version: field(&[
                    "/launcher/loaderVersion/version",
                    "/launcher/loaderVersion",
                    "/launcher/loader/version",
                    "/loader/version",
                    "/loaderVersion",
                ]),
                display_name: Some(format!("{} · ATLauncher", name.unwrap_or(folder))),
                launcher_entry_key: None,
                game_dir: Some(s(&dir)),
                mods_dir: s(&dir.join("mods")),
                shaderpacks_dir: s(&dir.join("shaderpacks")),
                resourcepacks_dir: s(&dir.join("resourcepacks")),
                isolated: true,
                managed_by_modbot: false,
                note: None,
            });
        }
    }
    profiles
}

#[test]
fn linux_launcher_layouts() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    for path in [
        ".local/share/ATLauncher/instances/a",
        ".var/app/com.atlauncher.ATLauncher/data/ATLauncher/instances/b",
    ] {
        let dir = home.join(path);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("instance.json"),r#"{"launcher":{"name":"Meu pack","minecraftVersion":"1.21","loaderVersion":{"type":"NeoForge","version":"21.0"}}}"#).unwrap();
    }
    let prism = home.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances/p");
    std::fs::create_dir_all(&prism).unwrap();
    std::fs::write(
        prism.join("mmc-pack.json"),
        r#"{"components":[{"uid":"net.fabricmc.fabric-loader"}]}"#,
    )
    .unwrap();
    let mr = home.join(".var/app/com.modrinth.ModrinthApp/data/ModrinthApp");
    std::fs::create_dir_all(mr.join("profiles/m")).unwrap();
    rusqlite::Connection::open(mr.join("app.db"))
        .unwrap()
        .execute_batch(
            "
        CREATE TABLE instances(path,name,applied_content_set_id);
        CREATE TABLE instance_content_sets(id,game_version,loader,loader_version);
        INSERT INTO instances VALUES('m','Modrinth',1);
        INSERT INTO instance_content_sets VALUES(1,'1.20','quilt','0.1');",
        )
        .unwrap();
    let profiles = linux_profiles(home);
    assert_eq!(profiles.len(), 4);
    assert_eq!(
        profiles
            .iter()
            .filter(|p| p.loader == "neoforge" && p.loader_version.as_deref() == Some("21.0"))
            .count(),
        2
    );
    assert!(profiles.iter().any(|p| p.loader == "quilt"));
    assert!(profiles.iter().any(|p| p.loader == "fabric"));
}
