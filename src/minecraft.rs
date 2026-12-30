//! The user's Minecraft: where it lives, which loader profiles exist, Fabric
//! setup, the files in mods/shaderpacks/resourcepacks, crash reports, specs.

use crate::http;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const MANAGED_DIRNAME: &str = "modbot-profiles";
pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";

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

fn prism_instances_dir(data_dir: &Path) -> PathBuf {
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

fn s(p: &Path) -> String {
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
fn classify(name: &str) -> Option<(String, Option<String>, Option<String>)> {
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

struct LauncherEntry {
    key: String,
    name: Option<String>,
    game_dir: Option<String>,
}

fn read_launcher_entries(mc: &Path) -> HashMap<String, Vec<LauncherEntry>> {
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

fn usable_game_dir(p: &str) -> bool {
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

fn detect_official(mc: &Path) -> Detection {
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

fn prism_game_dir(inst: &Path) -> PathBuf {
    let dot = inst.join(".minecraft");
    let plain = inst.join("minecraft");
    if !dot.exists() && plain.exists() {
        plain
    } else {
        dot
    }
}

fn detect_prism(instances: &Path) -> Detection {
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

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect()
}

pub fn latest_stable_fabric(mc_version: &str) -> Result<String, String> {
    let v = http::get_json(&format!("{FABRIC_META}/versions/loader/{}", http::url_encode(mc_version))).map_err(|e| format!("Fabric's server answered: {e}"))?;
    v.as_array()
        .and_then(|a| a.iter().find(|e| e["loader"]["stable"].as_bool() == Some(true)))
        .and_then(|e| e["loader"]["version"].as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("No stable Fabric loader is available for Minecraft {mc_version}."))
}

pub fn latest_fabric_installer() -> Result<String, String> {
    let v = http::get_json(&format!("{FABRIC_META}/versions/installer")).map_err(|e| format!("Fabric's server answered: {e}"))?;
    v.as_array()
        .and_then(|a| a.iter().find(|e| e["stable"].as_bool() == Some(true)).or_else(|| a.first()))
        .and_then(|e| e["version"].as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "Could not find a Fabric installer version.".to_string())
}

fn now_iso() -> String {
    // Seconds precision is enough for the launcher's "created" field.
    let secs = crate::storage::now_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("modbot-tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Install Fabric for a Minecraft version (main.js:10414 behaviour).
pub fn install_fabric(env: &Env, mc_version: &str, pack_name: Option<&str>, loader_version: Option<&str>) -> Value {
    let mc_version = mc_version.trim();
    if mc_version.is_empty() {
        return json!({"success": false, "error": "mc_version is required."});
    }
    let tag = pack_name.map(slug).filter(|t| !t.is_empty());
    let loader = match loader_version {
        Some(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => match latest_stable_fabric(mc_version) {
            Ok(v) => v,
            Err(e) => return json!({"success": false, "error": e}),
        },
    };
    match env {
        Env::Official { mc_dir } => install_fabric_official(mc_dir, mc_version, &loader, tag.as_deref(), pack_name),
        Env::Prism { instances_dir, .. } => install_fabric_prism(instances_dir, mc_version, &loader, tag.as_deref(), pack_name),
    }
}

fn install_fabric_official(mc: &Path, mc_version: &str, loader: &str, tag: Option<&str>, pack_name: Option<&str>) -> Value {
    let lp_path = mc.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read_to_string(&lp_path) else {
        return json!({"success": false, "error": "launcher_profiles.json not found. The user needs to open the Minecraft Launcher and play vanilla once first."});
    };
    let mut lp: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => return json!({"success": false, "error": format!("Could not read launcher_profiles.json ({e}). Left it untouched.")}),
    };
    if !lp["profiles"].is_object() {
        return json!({"success": false, "error": "launcher_profiles.json has no 'profiles' object. Left it untouched."});
    }
    let url = format!("{FABRIC_META}/versions/loader/{}/{}/profile/json", http::url_encode(mc_version), http::url_encode(loader));
    let body = match http::get_text(&url) {
        Ok(b) => b,
        Err(e) => return json!({"success": false, "error": format!("Fabric's server answered: {e}")}),
    };
    let id = match serde_json::from_str::<Value>(&body).ok().and_then(|v| v["id"].as_str().map(|s| s.to_string())) {
        Some(id) if !id.is_empty() => id,
        _ => return json!({"success": false, "error": "Fabric's profile had no id."}),
    };
    let game_dir = mc.join(MANAGED_DIRNAME).join(match tag {
        Some(t) => format!("{mc_version}-{t}"),
        None => mc_version.to_string(),
    });
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(game_dir.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the profile folders: {e}")});
        }
    }
    let vdir = mc.join("versions").join(&id);
    if let Err(e) = std::fs::create_dir_all(&vdir).map_err(|e| e.to_string()).and_then(|_| atomic_write(&vdir.join(format!("{id}.json")), &body)) {
        return json!({"success": false, "error": format!("Could not write the Fabric profile: {e}")});
    }
    if let Err(e) = std::fs::copy(&lp_path, mc.join("launcher_profiles.json.bak")) {
        return json!({"success": false, "error": format!("Could not back up launcher_profiles.json: {e}")});
    }
    let key = match tag {
        Some(t) => format!("{id}-{t}"),
        None => id.clone(),
    };
    let profiles = lp["profiles"].as_object_mut().unwrap();
    let already = profiles.contains_key(&key);
    let mut final_game_dir = game_dir.clone();
    if already {
        let existing = profiles.get_mut(&key).unwrap();
        match existing["gameDir"].as_str() {
            Some(g) if usable_game_dir(g) => final_game_dir = PathBuf::from(g),
            _ => existing["gameDir"] = json!(s(&game_dir)),
        }
        existing["lastVersionId"] = json!(id);
    } else {
        profiles.insert(
            key.clone(),
            json!({
                "name": match pack_name { Some(p) if tag.is_some() => p.to_string(), _ => format!("fabric-loader-{mc_version}") },
                "type": "custom",
                "created": now_iso(),
                "lastUsed": "1970-01-01T00:00:00.000Z",
                "lastVersionId": id,
                "icon": "Furnace",
                "gameDir": s(&game_dir),
            }),
        );
    }
    let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
    if let Err(e) = atomic_write(&lp_path, &text) {
        return json!({"success": false, "error": format!("Could not update launcher_profiles.json: {e}")});
    }
    json!({
        "success": true,
        "launcher": "official",
        "profileName": id,
        "launcherEntryKey": key,
        "loaderVersion": loader,
        "gameDir": s(&final_game_dir),
        "modsDir": s(&final_game_dir.join("mods")),
        "shaderpacksDir": s(&final_game_dir.join("shaderpacks")),
        "resourcepacksDir": s(&final_game_dir.join("resourcepacks")),
        "isolated": true,
        "alreadyExisted": already,
        "nextStep": "Tell the user to restart the Minecraft Launcher and pick this profile.",
    })
}

fn install_fabric_prism(instances: &Path, mc_version: &str, loader: &str, tag: Option<&str>, pack_name: Option<&str>) -> Value {
    let folder = match tag {
        Some(t) => format!("{t}-{mc_version}"),
        None => format!("fabric-{mc_version}"),
    };
    let inst = instances.join(&folder);
    let gd = inst.join(".minecraft");
    let already = inst.join("mmc-pack.json").exists();
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(gd.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the instance folders: {e}")});
        }
    }
    if !already {
        let display = pack_name.map(|p| p.to_string()).unwrap_or_else(|| format!("Fabric {mc_version}"));
        let cfg = format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={display}\niconKey=default\n");
        let pack = json!({
            "components": [
                {"uid": "net.minecraft", "version": mc_version, "important": true},
                {"uid": "net.fabricmc.intermediary", "version": mc_version, "dependencyOnly": true},
                {"uid": "net.fabricmc.fabric-loader", "version": loader}
            ],
            "formatVersion": 1
        });
        if let Err(e) = atomic_write(&inst.join("instance.cfg"), &cfg).and_then(|_| atomic_write(&inst.join("mmc-pack.json"), &serde_json::to_string_pretty(&pack).unwrap_or_default())) {
            return json!({"success": false, "error": format!("Could not write the Prism instance: {e}")});
        }
    }
    json!({
        "success": true,
        "launcher": "prism",
        "profileName": folder,
        "loaderVersion": loader,
        "gameDir": s(&gd),
        "modsDir": s(&gd.join("mods")),
        "shaderpacksDir": s(&gd.join("shaderpacks")),
        "resourcepacksDir": s(&gd.join("resourcepacks")),
        "isolated": true,
        "alreadyExisted": already,
        "nextStep": "The instance appears in Prism Launcher (restart Prism if it was open).",
    })
}

/// Find a usable Java executable (preferring Minecraft's own bundled Java 21 / 17 runtime,
/// then JAVA_HOME, then `java` on PATH).
pub fn find_java() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![];
    #[cfg(target_os = "windows")]
    {
        let bin = "bin\\java.exe";
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let rt_root = PathBuf::from(&local)
                .join("Packages\\Microsoft.4297127D64EC6_8wekyb3d8bbwe\\LocalCache\\Local\\runtime");
            for rt in ["java-runtime-delta", "java-runtime-gamma", "java-runtime-beta", "java-runtime-alpha"] {
                candidates.push(rt_root.join(rt).join("windows-x64").join(rt).join(bin));
            }
        }
        for prog in ["C:\\Program Files (x86)\\Minecraft Launcher\\runtime", "C:\\Program Files\\Minecraft Launcher\\runtime"] {
            let rt_root = PathBuf::from(prog);
            for rt in ["java-runtime-delta", "java-runtime-gamma", "java-runtime-beta", "java-runtime-alpha"] {
                candidates.push(rt_root.join(rt).join("windows-x64").join(rt).join(bin));
            }
        }
        if let Ok(jh) = std::env::var("JAVA_HOME") {
            candidates.push(PathBuf::from(jh).join(bin));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(jh) = std::env::var("JAVA_HOME") {
            candidates.push(PathBuf::from(jh).join("bin/java"));
        }
        if let Some(home) = dirs::home_dir() {
            let mac_rt = home.join("Library/Application Support/minecraft/runtime");
            for rt in ["java-runtime-delta", "java-runtime-gamma"] {
                candidates.push(mac_rt.join(rt).join("mac-os-arm64").join(rt).join("jre.bundle/Contents/Home/bin/java"));
                candidates.push(mac_rt.join(rt).join("mac-os").join(rt).join("jre.bundle/Contents/Home/bin/java"));
            }
        }
    }
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    // Fall back to `java` on PATH
    let probe = if cfg!(target_os = "windows") { "java.exe" } else { "java" };
    let mut cmd = std::process::Command::new(probe);
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if cmd.output().map(|o| o.status.success()).unwrap_or(false) {
        return Some(PathBuf::from(probe));
    }
    None
}

/// Download URL for the official Forge or NeoForge installer `.jar`.
pub fn loader_installer_url(loader: &str, mc_version: &str, loader_ver: &str) -> Result<String, String> {
    match loader {
        "neoforge" => Ok(format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader_ver}/neoforge-{loader_ver}-installer.jar"
        )),
        "forge" => Ok(format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc_version}-{loader_ver}/forge-{mc_version}-{loader_ver}-installer.jar"
        )),
        other => Err(format!("Unsupported loader '{other}'.")),
    }
}

/// Automatically install Forge or NeoForge into an isolated profile (Official launcher via Java
/// installer `--installClient`, or Prism Launcher via `mmc-pack.json`).
/// When `loader_version` is given (e.g. pinned by a `.mrpack` like `"21.1.234"`), that exact
/// version is installed instead of silently picking a newer incompatible build.
pub fn install_forge_or_neoforge(
    env: &Env,
    loader: &str,
    mc_version: &str,
    pack_name: Option<&str>,
    loader_version: Option<&str>,
    progress: &dyn Fn(String),
) -> Value {
    let mc_version = mc_version.trim();
    if mc_version.is_empty() {
        return json!({"success": false, "error": "mc_version is required."});
    }
    let requested_lv = loader_version.map(str::trim).filter(|s| !s.is_empty());
    let pretty = if loader == "neoforge" { "NeoForge" } else { "Forge" };
    let label = pack_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{pretty} {mc_version}"));
    match env {
        Env::Prism { instances_dir, .. } => {
            progress(format!("Criando instância {pretty} {mc_version} no Prism…"));
            prism_loader_instance(instances_dir, mc_version, loader, &label, requested_lv)
        }
        Env::Official { mc_dir } => {
            if !mc_dir.join("launcher_profiles.json").exists() {
                return json!({"success": false, "error": "launcher_profiles.json not found. Open the Minecraft Launcher and launch vanilla once first."});
            }
            // Reuse if already installed in versions/ (must match exact requested loader_version when pinned!)
            let det = detect_official(mc_dir);
            if let Some(existing) = det.profiles.iter().find(|p| {
                p.loader == loader
                    && p.mc_version.as_deref() == Some(mc_version)
                    && requested_lv.map(|req| p.loader_version.as_deref() == Some(req)).unwrap_or(true)
            }) {
                return official_entry(mc_dir, &existing.profile_name, mc_version, &label, existing.loader_version.clone());
            }
            let Some(java) = find_java() else {
                return json!({"success": false, "error": format!("Could not find Java to run the {pretty} installer. Launch Minecraft once (it downloads Java automatically) or install Java 21, then try again.")});
            };
            let loader_ver = match requested_lv {
                Some(v) => v.to_string(),
                None => {
                    progress(format!("Procurando a versão recomendada do {pretty} para {mc_version}…"));
                    match loader_release(loader, mc_version) {
                        Ok(v) => v,
                        Err(e) => return json!({"success": false, "error": e}),
                    }
                }
            };
            let url = match loader_installer_url(loader, mc_version, &loader_ver) {
                Ok(u) => u,
                Err(e) => return json!({"success": false, "error": e}),
            };
            let tmp_jar = std::env::temp_dir().join(format!("modbot-{loader}-{mc_version}-{loader_ver}-installer.jar"));
            progress(format!("Baixando o instalador oficial do {pretty} {loader_ver}…"));
            if let Err(e) = http::download_to(&url, &tmp_jar) {
                let _ = std::fs::remove_file(&tmp_jar);
                return json!({"success": false, "error": format!("Could not download the {pretty} installer: {e}")});
            }
            progress(format!("Instalando {pretty} {loader_ver} (leva cerca de 30–60 segundos)…"));
            let mut cmd = std::process::Command::new(&java);
            cmd.arg("-jar").arg(&tmp_jar).arg("--installClient").arg(mc_dir);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let out = cmd.output();
            let _ = std::fs::remove_file(&tmp_jar);
            let output = match out {
                Ok(o) => o,
                Err(e) => return json!({"success": false, "error": format!("Failed to start Java for the {pretty} installer: {e}")}),
            };
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let stdout = String::from_utf8_lossy(&output.stdout);
                let snippet: String = if !stderr.trim().is_empty() { stderr.chars().take(400).collect() } else { stdout.chars().take(400).collect() };
                return json!({"success": false, "error": format!("The {pretty} installer exited with an error: {snippet}")});
            }
            // Find the newly installed version directory (preferring exact loader_ver match)
            let det2 = detect_official(mc_dir);
            let installed_ver = det2
                .profiles
                .iter()
                .find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version) && p.loader_version.as_deref() == Some(loader_ver.as_str()))
                .or_else(|| det2.profiles.iter().find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version)))
                .map(|p| (p.profile_name.clone(), p.loader_version.clone()))
                .unwrap_or_else(|| {
                    let vid = if loader == "neoforge" {
                        format!("neoforge-{loader_ver}")
                    } else {
                        format!("{mc_version}-forge-{loader_ver}")
                    };
                    (vid, Some(loader_ver.clone()))
                });
            official_entry(mc_dir, &installed_ver.0, mc_version, &label, installed_ver.1)
        }
    }
}

#[derive(Default)]
pub struct NewPack {
    pub name:String,
    pub mc:String,
    pub loader:String,
    pub launcher:String,
    pub ram:Option<u64>,
}
impl NewPack {
    pub fn validate(&self)->Result<String,String>{
        let tag=slug(&self.name);
        if tag.is_empty() || self.name.chars().any(|c|c.is_control() || "/\\:<>|?*\"".contains(c)) {
            return Err("Use um nome com letras ou números e sem caracteres de caminho.".into());
        }
        if self.mc.is_empty() || !self.mc.starts_with(|c:char|c.is_ascii_digit()) ||
            !self.mc.chars().all(|c|c.is_ascii_alphanumeric() || ".-_".contains(c)) || self.mc.contains("..") {
            return Err("Escolha uma versão do Minecraft.".into());
        }
        if !matches!(self.loader.as_str(),"vanilla"|"fabric"|"forge"|"neoforge") ||
            !matches!(self.launcher.as_str(),"official"|"prism") || self.ram.is_some_and(|n|!(2..=64).contains(&n)) {
            return Err("Confira o loader, o launcher e a memória.".into());
        }
        Ok(tag)
    }

    pub fn create(&self,env:&Env,progress:&dyn Fn(String))->Result<Value,String>{
        let tag=self.validate()?;
        let name=self.name.trim();
        let mc=&self.mc;
        let base=match env {
            Env::Official{mc_dir}=>{
                if !mc_dir.join("launcher_profiles.json").is_file(){
                    return Err("Abra o Minecraft Launcher oficial uma vez antes de criar o modpack.".into());
                }
                if read_launcher_entries(mc_dir).iter().any(|(version, entries)| {
                    (version == mc || version.ends_with(&format!("-{mc}")) || version.starts_with(&format!("{mc}-")))
                        && entries.iter().any(|entry| entry.key == format!("{version}-{tag}"))
                }) {
                    return Err("Já existe um perfil com esse nome no launcher.".into());
                }
                mc_dir.join(MANAGED_DIRNAME).join(format!("{mc}-{tag}"))
            }
            Env::Prism{instances_dir,..}=>instances_dir.join(format!("{tag}-{mc}")),
        };
        if base.try_exists().map_err(|e|e.to_string())? {return Err("Já existe uma instância com esse nome e versão. Escolha outro nome.".into());}
        progress(format!("Preparando Minecraft {mc} · {}…",self.loader));
        let mut result=match self.loader.as_str(){
            "vanilla"=>match env {
                Env::Official{mc_dir}=>official_entry(mc_dir,mc,mc,name,None),
                Env::Prism{..}=>{
                    let game=base.join(".minecraft");
                    std::fs::create_dir_all(base.parent().unwrap()).map_err(|e|e.to_string())?;
                    std::fs::create_dir(&base).map_err(|e|e.to_string())?;
                    let pack=json!({"components":[{"uid":"net.minecraft","version":mc,"important":true}],"formatVersion":1});
                    atomic_write(&base.join("mmc-pack.json"),&pack.to_string())?;
                    atomic_write(&base.join("instance.cfg"),&format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={name}\n"))?;
                    json!({"success":true,"gameDir":s(&game)})
                }
            },
            "fabric"=>install_fabric(env,mc,Some(name),None),
            loader=>install_forge_or_neoforge(env,loader,mc,Some(name),None,progress),
        };
        if result["success"]!=true {return Err(format!("Falha ao criar o perfil. {}",result["error"].as_str().unwrap_or_default()));}
        if result["alreadyExisted"]==true {return Err("Esse perfil já existe no launcher.".into());}
        let game=PathBuf::from(result["gameDir"].as_str().ok_or("O launcher não informou a pasta da instância.")?);
        for folder in ["mods","shaderpacks","resourcepacks"] {
            std::fs::create_dir_all(game.join(folder)).map_err(|e|e.to_string())?;
        }
        progress("Salvando o perfil e a memória…".into());
        let meta=json!({"name":name,"mcVersion":mc,"loader":self.loader,"loaderVersion":result["loaderVersion"]});
        for file in [".packpilot-pack.json","packpilot-pack.json"] {
            atomic_write(&game.join(file),&meta.to_string())?;
        }
        let mut msg=format!("Modpack criado · {name}");
        if let Some(gb)=self.ram {
            match set_profile_ram(env,&game,gb) {
                Ok(_)=>msg.push_str(&format!(" · {gb} GB de RAM")),
                Err(e)=>msg.push_str(&format!(" · Não foi possível aplicar a memória. {e}")),
            }
        }
        result["message"]=json!(msg);
        Ok(result)
    }
}

/// A separate profile (official launcher) or instance (Prism) for a ported pack, so the
/// person's original setup is never touched. Fabric, Forge and NeoForge are all set up
/// automatically.
pub fn create_pack_profile(env: &Env, mc_version: &str, loader: &str, pack_name: &str) -> Value {
    match loader {
        "fabric" => install_fabric(env, mc_version, Some(pack_name), None),
        "forge" | "neoforge" => install_forge_or_neoforge(env, loader, mc_version, Some(pack_name), None, &|_| {}),
        other => json!({"success": false, "error": format!("A pack can't be ported to the '{other}' loader here; use fabric, forge or neoforge.")}),
    }
}

/// A new launcher entry that runs an already-installed version with its own game folder.
fn official_entry(mc: &Path, version_id: &str, mc_version: &str, pack_name: &str, loader_version: Option<String>) -> Value {
    let lp_path = mc.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read_to_string(&lp_path) else {
        return json!({"success": false, "error": "launcher_profiles.json not found. The user needs to open the Minecraft Launcher once first."});
    };
    let mut lp: Value = match serde_json::from_str::<Value>(&raw) {
        Ok(v) if v["profiles"].is_object() => v,
        _ => return json!({"success": false, "error": "Could not read launcher_profiles.json. Left it untouched."}),
    };
    let tag = slug(pack_name);
    let game_dir = mc.join(MANAGED_DIRNAME).join(format!("{mc_version}-{tag}"));
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(game_dir.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the profile folders: {e}")});
        }
    }
    if let Err(e) = std::fs::copy(&lp_path, mc.join("launcher_profiles.json.bak")) {
        return json!({"success": false, "error": format!("Could not back up launcher_profiles.json: {e}")});
    }
    let key = format!("{version_id}-{tag}");
    let profiles = lp["profiles"].as_object_mut().unwrap();
    let already = profiles.contains_key(&key);
    if !already {
        profiles.insert(
            key.clone(),
            json!({"name": pack_name, "type": "custom", "created": now_iso(), "lastUsed": "1970-01-01T00:00:00.000Z", "lastVersionId": version_id, "icon": "Furnace", "gameDir": s(&game_dir)}),
        );
        let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
        if let Err(e) = atomic_write(&lp_path, &text) {
            return json!({"success": false, "error": format!("Could not update launcher_profiles.json: {e}")});
        }
    }
    json!({
        "success": true, "launcher": "official", "profileName": version_id, "launcherEntryKey": key,
        "loaderVersion": loader_version, "gameDir": s(&game_dir), "modsDir": s(&game_dir.join("mods")),
        "shaderpacksDir": s(&game_dir.join("shaderpacks")), "resourcepacksDir": s(&game_dir.join("resourcepacks")),
        "isolated": true, "alreadyExisted": already,
        "nextStep": format!("Tell the user to restart the Minecraft Launcher and pick the profile \"{pack_name}\"."),
    })
}

/// Newest Forge (recommended, else latest) or NeoForge release for a Minecraft version.
pub fn loader_release(loader: &str, mc_version: &str) -> Result<String, String> {
    if loader == "forge" {
        let v = http::get_json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json").map_err(|e| format!("Forge's server answered: {e}"))?;
        return v["promos"][format!("{mc_version}-recommended")]
            .as_str()
            .or_else(|| v["promos"][format!("{mc_version}-latest")].as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("Forge has no release for Minecraft {mc_version}."));
    }
    // NeoForge numbers its releases after the game: 1.21.1 → 21.1.x, 1.21 → 21.0.x, 26.1 → 26.1.x.
    let prefix = match mc_version.strip_prefix("1.") {
        Some(rest) if rest.contains('.') => format!("{rest}."),
        Some(rest) => format!("{rest}.0."),
        None => format!("{mc_version}."),
    };
    let v = http::get_json("https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge").map_err(|e| format!("NeoForge's server answered: {e}"))?;
    let all: Vec<String> = v["versions"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    let matching: Vec<&String> = all.iter().filter(|x| x.starts_with(&prefix)).collect();
    // On Minecraft 1.21.1, NeoForge 21.1.262+ breaks Forgified Fabric API < 0.116.15 (bundled in
    // txnilib/Create packs) with `Failed encoding custom payload fabric:accepted_attachments_v1`.
    // Unless a modpack explicitly pins a newer version, prefer the newest stable release <= 21.1.261.
    if mc_version == "1.21.1" {
        if let Some(safe) = matching
            .iter()
            .rev()
            .find(|x| !x.contains("beta") && !x.contains("alpha") && !is_neoforge_ffapi_broken(x))
        {
            return Ok((*safe).clone());
        }
    }
    matching
        .iter()
        .rev()
        .find(|x| !x.contains("beta") && !x.contains("alpha"))
        .or_else(|| matching.last())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("NeoForge has no release for Minecraft {mc_version}."))
}

fn prism_loader_instance(
    instances: &Path,
    mc_version: &str,
    loader: &str,
    pack_name: &str,
    requested_lv: Option<&str>,
) -> Value {
    let loader_version = match requested_lv.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => {
            let existing = detect_prism(instances)
                .profiles
                .into_iter()
                .find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version))
                .and_then(|p| p.loader_version)
                .filter(|v| !(loader == "neoforge" && is_neoforge_ffapi_broken(v)));
            match existing {
                Some(v) => v,
                None => match loader_release(loader, mc_version) {
                    Ok(v) => v,
                    Err(e) => return json!({"success": false, "error": e}),
                },
            }
        }
    };
    let folder = format!("{}-{mc_version}", slug(pack_name));
    let inst = instances.join(&folder);
    let gd = inst.join(".minecraft");
    let already = inst.join("mmc-pack.json").exists();
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(gd.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the instance folders: {e}")});
        }
    }
    let uid = if loader == "forge" { "net.minecraftforge" } else { "net.neoforged" };
    if !already {
        let cfg = format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={pack_name}\niconKey=default\n");
        let pack = json!({
            "components": [
                {"uid": "net.minecraft", "version": mc_version, "important": true},
                {"uid": uid, "version": loader_version}
            ],
            "formatVersion": 1
        });
        if let Err(e) = atomic_write(&inst.join("instance.cfg"), &cfg).and_then(|_| atomic_write(&inst.join("mmc-pack.json"), &serde_json::to_string_pretty(&pack).unwrap_or_default())) {
            return json!({"success": false, "error": format!("Could not write the Prism instance: {e}")});
        }
    } else if requested_lv.is_some() {
        let _ = set_prism_loader_version(&inst, uid, &loader_version);
    }
    json!({
        "success": true, "launcher": "prism", "profileName": folder, "loaderVersion": loader_version,
        "gameDir": s(&gd), "modsDir": s(&gd.join("mods")), "shaderpacksDir": s(&gd.join("shaderpacks")),
        "resourcepacksDir": s(&gd.join("resourcepacks")), "isolated": true, "alreadyExisted": already,
        "nextStep": "The instance appears in Prism Launcher (restart Prism if it was open); Prism downloads the loader on the first start.",
    })
}

/// Safe proven NeoForge 1.21.1 version prior to the `21.1.262+` networking change that breaks
/// older Forgified Fabric API (`< 0.116.15`, e.g. bundled in `txnilib`) with
/// `Failed encoding custom payload fabric:accepted_attachments_v1: UnsupportedOperationException`.
pub const SAFE_NEOFORGE_1_21_1_FFAPI: &str = "21.1.234";

pub fn parse_neoforge_triplet(ver: &str) -> Option<(u32, u32, u32)> {
    let mut parts = ver.trim().split('.');
    let maj = parts.next()?.parse::<u32>().ok()?;
    let min = parts.next()?.parse::<u32>().ok()?;
    let patch_raw = parts.next()?;
    let digits: String = patch_raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = digits.parse::<u32>().ok()?;
    Some((maj, min, patch))
}

/// Returns true when a NeoForge 1.21.1 version is `>= 21.1.262`, where Forgified Fabric API
/// versions `< 0.116.15` crash on world join with `fabric:accepted_attachments_v1`.
pub fn is_neoforge_ffapi_broken(ver: &str) -> bool {
    matches!(parse_neoforge_triplet(ver), Some((21, 1, patch)) if patch >= 262)
}

fn parse_ffapi_triplet(name: &str) -> Option<(u32, u32, u32)> {
    let low = name.to_ascii_lowercase();
    let idx = low.find("forgified-fabric-api-")?;
    let rest = &low[idx + "forgified-fabric-api-".len()..];
    let core = rest.split(['+', '_', '-']).next()?;
    let mut parts = core.split('.');
    let a = parts.next()?.parse::<u32>().ok()?;
    let b = parts.next()?.parse::<u32>().ok()?;
    let c = parts.next()?.parse::<u32>().ok()?;
    Some((a, b, c))
}

fn ffapi_is_older_than_0_116_15(name: &str) -> bool {
    match parse_ffapi_triplet(name) {
        Some((a, b, c)) => (a, b, c) < (0, 116, 15),
        None => true,
    }
}

/// Inspect a modpack folder to check if it hits the NeoForge `21.1.262+` + Forgified Fabric API
/// `< 0.116.15` `custom_payload` (`fabric:accepted_attachments_v1`) crash.
/// Returns `Some((current_neoforge_ver, reason))` if affected.
pub fn detect_neoforge_ffapi_issue(
    game_dir: &Path,
    loader: Option<&str>,
    loader_version: Option<&str>,
) -> Option<(String, String)> {
    if !loader.map(|l| l.eq_ignore_ascii_case("neoforge")).unwrap_or(false) {
        return None;
    }
    let nf_ver = loader_version.map(str::trim).filter(|s| !s.is_empty())?;
    if !is_neoforge_ffapi_broken(nf_ver) {
        return None;
    }

    // 1. Fast check: did latest.log already record the exact FFAPI custom_payload crash?
    if let Ok(log) = std::fs::read_to_string(game_dir.join("logs").join("latest.log")) {
        if log.contains("fabric:accepted_attachments_v1") || log.contains("NeoNetworkRegistrar") {
            return Some((
                nf_ver.to_string(),
                format!(
                    "NeoForge {nf_ver} é incompatível com o Forgified Fabric API deste modpack (causa o erro clientbound/minecraft:custom_payload ao entrar no mundo)."
                ),
            ));
        }
    }

    // 2. Scan mods/ (top-level jars and jar-in-jar META-INF/jarjar/metadata.json) for Forgified Fabric API < 0.116.15.
    let mods_dir = game_dir.join("mods");
    let Ok(rd) = std::fs::read_dir(&mods_dir) else { return None };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        let low = fname.to_ascii_lowercase();
        if !low.ends_with(".jar") {
            continue;
        }
        if low.contains("forgified-fabric-api") && ffapi_is_older_than_0_116_15(&low) {
            return Some((
                nf_ver.to_string(),
                format!("NeoForge {nf_ver} conflita com {fname} (Forgified Fabric API < 0.116.15)."),
            ));
        }
        if let Ok(file) = std::fs::File::open(&p) {
            if let Ok(mut za) = zip::ZipArchive::new(file) {
                if let Ok(mut meta) = za.by_name("META-INF/jarjar/metadata.json") {
                    let mut buf = String::new();
                    use std::io::Read;
                    if meta.read_to_string(&mut buf).is_ok() && buf.to_ascii_lowercase().contains("forgified-fabric-api") {
                        let low_buf = buf.to_ascii_lowercase();
                        if ffapi_is_older_than_0_116_15(&low_buf) {
                            return Some((
                                nf_ver.to_string(),
                                format!("NeoForge {nf_ver} conflita com o Forgified Fabric API embutido em {fname}."),
                            ));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Save pinned pack metadata (`.packpilot-pack.json`) when installing a modpack so repairs/syncs
/// always know the author's exact tested loader version (and optional icon URL).
pub fn write_pack_meta(game_dir: &Path, name: &str, mc_version: &str, loader: &str, loader_version: &str) {
    write_pack_meta_with_icon(game_dir, name, mc_version, loader, loader_version, None);
}

pub fn write_pack_meta_with_icon(
    game_dir: &Path,
    name: &str,
    mc_version: &str,
    loader: &str,
    loader_version: &str,
    icon_url: Option<&str>,
) {
    let mut meta = json!({
        "name": name,
        "mcVersion": mc_version,
        "loader": loader,
        "loaderVersion": loader_version,
    });
    if let Some(u) = icon_url.map(str::trim).filter(|s| !s.is_empty()) {
        meta["iconUrl"] = json!(u);
    }
    let _ = atomic_write(
        &game_dir.join(".packpilot-pack.json"),
        &(serde_json::to_string_pretty(&meta).unwrap_or_default() + "\n"),
    );
}

fn read_pinned_loader_version(game_dir: &Path) -> Option<String> {
    let txt = std::fs::read_to_string(game_dir.join(".packpilot-pack.json")).ok()?;
    let v: Value = serde_json::from_str(&txt).ok()?;
    v["loaderVersion"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string())
}

fn set_prism_loader_version(inst_dir: &Path, uid: &str, new_ver: &str) -> Result<bool, String> {
    let mmc_path = inst_dir.join("mmc-pack.json");
    let raw = std::fs::read_to_string(&mmc_path).map_err(|e| format!("Não consegui ler mmc-pack.json: {e}"))?;
    let mut pack: Value = serde_json::from_str(&raw).map_err(|e| format!("mmc-pack.json inválido: {e}"))?;
    let mut changed = false;
    if let Some(comps) = pack["components"].as_array_mut() {
        for c in comps.iter_mut() {
            if c["uid"].as_str() == Some(uid) {
                if c["version"].as_str() != Some(new_ver) {
                    c["version"] = json!(new_ver);
                    if let Some(obj) = c.as_object_mut() {
                        obj.remove("cachedVersion");
                    }
                    changed = true;
                }
            }
        }
    }
    if changed {
        atomic_write(&mmc_path, &(serde_json::to_string_pretty(&pack).unwrap_or_default() + "\n"))?;
    }
    Ok(changed)
}

/// Switch the NeoForge version of a Prism instance (edits its mmc-pack.json; Prism downloads the
/// new loader on the next launch). Used when a mod asks for a newer NeoForge than the pack has.
pub fn set_prism_neoforge_version(game_dir: &Path, version: &str) -> Result<Value, String> {
    let version = version.trim();
    if parse_neoforge_triplet(version).is_none() {
        return Err("Versão do NeoForge inválida (exemplo: 21.1.238).".into());
    }
    let inst = find_prism_instance_dir(game_dir).ok_or("Só consigo trocar o NeoForge de instâncias do Prism Launcher; neste perfil troque pelo launcher.")?;
    let old = std::fs::read_to_string(inst.join("mmc-pack.json"))
        .ok()
        .and_then(|r| serde_json::from_str::<Value>(&r).ok())
        .and_then(|v| v["components"].as_array()?.iter().find(|c| c["uid"].as_str() == Some("net.neoforged")).and_then(|c| c["version"].as_str().map(String::from)));
    let changed = set_prism_loader_version(&inst, "net.neoforged", version)?;
    Ok(json!({
        "success": true,
        "changed": changed,
        "previousVersion": old,
        "newVersion": version,
        "note": "Feche o Prism e o Minecraft antes (senão o Prism sobrescreve). Ao abrir a instância pela primeira vez, o Prism baixa o NeoForge novo (precisa de internet)."
    }))
}

/// Automatically repair an existing modpack stuck on NeoForge `21.1.262+` with an incompatible
/// Forgified Fabric API (`< 0.116.15`) by switching its loader to its pinned version (or `21.1.234`).
pub fn repair_neoforge_ffapi_compat(
    env: &Env,
    game_dir: &Path,
    loader: Option<&str>,
    loader_version: Option<&str>,
    progress: &dyn Fn(String),
) -> Result<Option<(String, String)>, String> {
    let Some((old_ver, _why)) = detect_neoforge_ffapi_issue(game_dir, loader, loader_version) else {
        return Ok(None);
    };
    let target_ver = read_pinned_loader_version(game_dir)
        .filter(|v| !is_neoforge_ffapi_broken(v))
        .unwrap_or_else(|| SAFE_NEOFORGE_1_21_1_FFAPI.to_string());

    // Prism instance: update mmc-pack.json in place (instant!).
    if let Some(inst_dir) = find_prism_instance_dir(game_dir) {
        progress(format!("Corrigindo NeoForge {old_ver} → {target_ver} para evitar erro de custom_payload…"));
        if set_prism_loader_version(&inst_dir, "net.neoforged", &target_ver)? {
            return Ok(Some((old_ver, target_ver)));
        }
        return Ok(None);
    }

    // Official launcher: install target NeoForge version if needed and repoint this profile's lastVersionId.
    if let Some(mc_dir) = find_official_mc_dir(env, game_dir) {
        progress(format!("Corrigindo NeoForge {old_ver} → {target_ver} no Launcher oficial…"));
        let env_off = Env::Official { mc_dir: mc_dir.clone() };
        let res = install_forge_or_neoforge(&env_off, "neoforge", "1.21.1", None, Some(&target_ver), progress);
        if res["success"].as_bool() != Some(true) {
            return Err(res["error"].as_str().unwrap_or("Falha ao instalar NeoForge compatível.").to_string());
        }
        let new_vid = res["profileName"].as_str().unwrap_or(&format!("neoforge-{target_ver}")).to_string();
        let lp_path = mc_dir.join("launcher_profiles.json");
        if let Ok(raw) = std::fs::read_to_string(&lp_path) {
            if let Ok(mut lp) = serde_json::from_str::<Value>(&raw) {
                let target_norm = norm_path_str(game_dir);
                if let Some(profiles) = lp["profiles"].as_object_mut() {
                    let mut updated = false;
                    for (_k, e) in profiles.iter_mut() {
                        let gd = e["gameDir"].as_str().unwrap_or("").trim();
                        if !gd.is_empty() && norm_path_str(Path::new(gd)) == target_norm {
                            e["lastVersionId"] = json!(new_vid);
                            updated = true;
                        }
                    }
                    if updated {
                        let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
                        let _ = atomic_write(&lp_path, &(serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n"));
                        return Ok(Some((old_ver, target_ver)));
                    }
                }
            }
        }
    }
    Ok(None)
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
}

pub fn list_files(dir: &str, ext: &str) -> (bool, Vec<FileEntry>) {
    let path = Path::new(dir);
    if !path.exists() {
        return (false, vec![]);
    }
    let mut files: Vec<FileEntry> = std::fs::read_dir(path)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let lower = name.to_lowercase();
                    let ok = lower.ends_with(ext) || (ext == ".jar" && lower.ends_with(".jar.disabled"));
                    ok.then(|| FileEntry { size: e.metadata().map(|m| m.len()).unwrap_or(0), name })
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (true, files)
}

pub fn list_json(dir: &str, ext: &str) -> Value {
    let (exists, files) = list_files(dir, ext);
    json!({
        "dir": dir,
        "exists": exists,
        "count": files.len(),
        "files": files.iter().map(|f| json!({"filename": f.name, "sizeKb": f.size / 1024})).collect::<Vec<_>>(),
    })
}

pub fn safe_basename(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.contains('\\') && name != "." && name != ".." && !name.contains("..")
}

/// Take files out of a game's `mods`, `shaderpacks` or `resourcepacks` folder. They are kept in the
/// profile's backups (`backup::set_aside`), so the removal can be undone.
pub fn remove_files(dir: &str, filenames: &[String]) -> Result<Value, String> {
    let dir = Path::new(dir);
    let folder = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let game_dir = dir.parent().ok_or("Pasta inválida.")?;
    let (found, not_found): (Vec<String>, Vec<String>) = filenames.iter().cloned().partition(|f| !safe_basename(f) || dir.join(f).exists());
    let out = if found.is_empty() { Default::default() } else { crate::backup::set_aside(game_dir, &folder, &found)? };
    let errors: Vec<Value> = out.errors.iter().map(|(f, e)| json!({"filename": f, "error": e})).collect();
    let mut v = json!({"success": errors.is_empty(), "removed": out.removed, "notFound": not_found, "errors": errors});
    if let Some(id) = out.id {
        v["removalId"] = json!(id);
        v["gameDir"] = json!(s(game_dir));
    }
    Ok(v)
}

/// Enable or disable a mod `.jar` safely without deleting it (`.jar` ↔ `.jar.disabled`).
pub fn toggle_mod_file(dir: &str, filename: &str) -> Result<String, String> {
    if !safe_basename(filename) {
        return Err("Nome de arquivo inválido.".into());
    }
    let lower = filename.to_lowercase();
    let new_name = if lower.ends_with(".jar.disabled") {
        filename[..filename.len() - ".disabled".len()].to_string()
    } else if lower.ends_with(".jar") {
        format!("{filename}.disabled")
    } else {
        return Err("Apenas mods (.jar) podem ser ligados ou desligados.".into());
    };
    let _lock = crate::backup::lock_profile(Path::new(dir).parent().ok_or("Pasta inválida.")?)?;
    let src = Path::new(dir).join(filename);
    let dst = Path::new(dir).join(&new_name);
    if !src.is_file() {
        return Err("Arquivo do mod não encontrado.".into());
    }
    if dst.exists() {
        return Err(format!("Já existe um arquivo chamado \"{new_name}\" nessa pasta."));
    }
    std::fs::rename(&src, &dst).map_err(|e| format!("Não consegui renomear o mod: {e}"))?;
    crate::packs::note(Path::new(dir).parent().unwrap(),format!("{} → {}",filename,new_name))?;
    Ok(new_name)
}

pub fn read_crash_report(game_dir: &str) -> Value {
    let gd = Path::new(game_dir);
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(gd.join("crash-reports")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("crash-") && name.ends_with(".txt") {
                if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    if newest.as_ref().map(|(t, _)| m > *t).unwrap_or(true) {
                        newest = Some((m, e.path()));
                    }
                }
            }
        }
    }
    let crash = newest.map(|(t, p)| {
        let age = std::time::SystemTime::now().duration_since(t).map(|d| d.as_secs() / 60).unwrap_or(0);
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        json!({"file": p.file_name().map(|f| f.to_string_lossy().to_string()), "ageMinutes": age, "content": head(&text, 9000)})
    });
    let (log, error_excerpt) = match std::fs::read_to_string(gd.join("logs").join("latest.log")) {
        Ok(t) => {
            let lines: Vec<&str> = t.lines().collect();
            let start = lines.len().saturating_sub(120);
            let tail = lines[start..].join("\n");
            // Also scan backwards for the last disconnect/exception/stack-trace block so closing
            // Minecraft afterwards (saving worlds / shutdown logs) never hides the real root cause.
            let err_idx = lines.iter().rposition(|l| {
                l.contains("Caused by:")
                    || l.contains("EncoderException")
                    || l.contains("DecoderException")
                    || l.contains("Failed encoding custom payload")
                    || l.contains("Failed to encode packet")
                    || l.contains("FATAL]")
            });
            let excerpt = err_idx.map(|idx| {
                let s = idx.saturating_sub(14);
                let e = (idx + 28).min(lines.len());
                lines[s..e].join("\n")
            });
            (Some(tail), excerpt)
        }
        Err(_) => (None, None),
    };
    json!({
        "gameDir": game_dir,
        "crashReport": crash,
        "latestLogTail": log,
        "lastErrorExcerpt": error_excerpt,
        "found": crash.is_some() || log.is_some(),
    })
}

fn head(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

pub fn system_specs() -> Value {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let script = "$c=Get-CimInstance Win32_Processor | Select-Object -First 1 Name,NumberOfCores; $m=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; $g=@(Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM); [pscustomobject]@{cpu=$c.Name;cores=$c.NumberOfCores;ram=$m;gpus=$g} | ConvertTo-Json -Depth 3 -Compress";
        if let Ok(out) = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(0x0800_0000)
            .output()
        {
            if let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) {
                let gpus: Vec<Value> = match &v["gpus"] {
                    Value::Array(a) => a.clone(),
                    Value::Object(_) => vec![v["gpus"].clone()],
                    _ => vec![],
                }
                .into_iter()
                .filter_map(|g| {
                    let name = g["Name"].as_str()?.to_string();
                    let ram = g["AdapterRAM"].as_f64().unwrap_or(0.0);
                    // Windows caps this reading just under 4 GB, so larger cards can't be told apart.
                    let vram = (ram > 0.0 && ram < 4.0 * 1024.0 * 1024.0 * 1024.0 - 1024.0 * 1024.0).then(|| (ram / 1048576.0).round() as u64);
                    Some(json!({"name": name, "vramMb": vram}))
                })
                .collect();
                return json!({
                    "os": "Windows",
                    "cpu": v["cpu"].as_str().unwrap_or("unknown").trim(),
                    "cores": v["cores"],
                    "threads": threads,
                    "ramMb": v["ram"].as_f64().map(|r| (r / 1048576.0).round() as u64),
                    "gpus": gpus,
                    "gpuDetectionFailed": gpus.is_empty(),
                });
            }
        }
    }
    json!({"os": std::env::consts::OS, "threads": threads, "gpus": [], "gpuDetectionFailed": true})
}

pub fn open_folder(path: &str) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

// ---------- Minecraft client RAM recommendation & launcher persistence ----------

const DEFAULT_OFFICIAL_JVM_TAIL: &str = "-XX:+UnlockExperimentalVMOptions -XX:+UseG1GC -XX:G1NewSizePercent=20 -XX:G1ReservePercent=20 -XX:MaxGCPauseMillis=50 -XX:G1HeapRegionSize=32M";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderRamTier {
    Auto,
    None,
    Standard,
    Heavy,
}

impl ShaderRamTier {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.unwrap_or("auto").trim().to_ascii_lowercase().as_str() {
            "none" | "off" | "false" | "sem" => Self::None,
            "standard" | "normal" | "medium" | "light" | "leve" | "true" => Self::Standard,
            "heavy" | "ultra" | "raytraced" | "rt" | "pbr" | "pesado" => Self::Heavy,
            _ => Self::Auto,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::None => "none",
            Self::Standard => "standard",
            Self::Heavy => "heavy",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RamPlan {
    pub launcher: String,
    pub current_ram_mb: Option<u64>,
    pub system_ram_gb: u64,
    pub safe_max_gb: u64,
    pub mod_count: usize,
    pub shader_count: usize,
    pub detected_shader_tier: ShaderRamTier,
    pub effective_shader_tier: ShaderRamTier,
    pub base_modpack_gb: u64,
    pub shader_bonus_gb: u64,
    pub resourcepack_bonus_gb: u64,
    pub ideal_gb: u64,
    pub recommended_gb: u64,
    pub capped_by_pc: bool,
    pub reasons: Vec<String>,
    /// When another launcher holds a mirrored copy of this same modpack with a different RAM
    /// value (e.g. Prism still at 14 GB while Official is at 12 GB), store `(launcher_label, gb)`.
    pub mirrored_mismatch: Option<(String, u64)>,
}

impl RamPlan {
    pub fn current_ram_gb(&self) -> Option<u64> {
        self.current_ram_mb.map(|mb| ((mb as f64) / 1024.0).round().max(1.0) as u64)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "launcher": self.launcher,
            "currentRamMb": self.current_ram_mb,
            "currentRamGb": self.current_ram_gb(),
            "systemRamGb": self.system_ram_gb,
            "safeMaxGb": self.safe_max_gb,
            "modCount": self.mod_count,
            "shaderCount": self.shader_count,
            "detectedShaderTier": self.detected_shader_tier.as_str(),
            "effectiveShaderTier": self.effective_shader_tier.as_str(),
            "baseModpackGb": self.base_modpack_gb,
            "shaderBonusGb": self.shader_bonus_gb,
            "resourcepackBonusGb": self.resourcepack_bonus_gb,
            "idealGb": self.ideal_gb,
            "recommendedGb": self.recommended_gb,
            "recommendedMb": self.recommended_gb * 1024,
            "cappedByPc": self.capped_by_pc,
            "reasons": self.reasons,
            "mirroredMismatch": self.mirrored_mismatch.as_ref().map(|(l, g)| json!({"launcher": l, "ramGb": g})),
        })
    }
}

/// Parse `-Xmx6G` / `-Xmx6144M` / `-Xmx6144m` from a JVM args string into megabytes.
/// Scans every token and honors the last `-Xmx` flag (matching JVM precedence).
pub fn parse_xmx_mb(args: &str) -> Option<u64> {
    let mut last: Option<u64> = None;
    for tok in args.split_whitespace() {
        let Some(rest) = tok.strip_prefix("-Xmx").or_else(|| tok.strip_prefix("-xmx")) else {
            continue;
        };
        let low = rest.to_ascii_lowercase();
        if let Some(g) = low.strip_suffix('g') {
            if let Ok(n) = g.parse::<u64>() {
                last = Some(n * 1024);
            }
        } else if let Some(m) = low.strip_suffix('m') {
            if let Ok(n) = m.parse::<u64>() {
                last = Some(n);
            }
        } else if let Some(k) = low.strip_suffix('k') {
            if let Ok(n) = k.parse::<u64>() {
                last = Some((n / 1024).max(256));
            }
        } else if let Ok(bytes) = low.parse::<u64>() {
            last = Some((bytes / (1024 * 1024)).max(512));
        }
    }
    last
}

/// Remove any `-Xmx...` from custom JVM args (so a launcher's `MaxMemAlloc` field always wins)
/// and clamp any `-Xms...` that exceeds `max_mb`.
fn strip_xmx_and_clamp_xms(raw: &str, max_mb: u64) -> String {
    let mut out = Vec::new();
    for tok in raw.split_whitespace() {
        let low = tok.to_ascii_lowercase();
        if low.starts_with("-xmx") {
            continue;
        }
        if low.starts_with("-xms") {
            let as_xmx = format!("-Xmx{}", &tok[4..]);
            if let Some(xms_mb) = parse_xmx_mb(&as_xmx) {
                if xms_mb > max_mb {
                    out.push(format!("-Xms{}m", max_mb.min(2048)));
                    continue;
                }
            }
        }
        out.push(tok.to_string());
    }
    out.join(" ")
}

/// Update `-Xmx` in a JVM args string (preserving existing `-XX:...` flags and clamping `-Xms` if larger).
pub fn update_jvm_xmx(existing: Option<&str>, ram_gb: u64) -> String {
    let gb = ram_gb.clamp(2, 64);
    let max_mb = gb * 1024;
    let raw = existing.unwrap_or("").trim();
    if raw.is_empty() {
        return format!("-Xmx{gb}G {DEFAULT_OFFICIAL_JVM_TAIL}");
    }
    let mut out = Vec::new();
    let mut replaced = false;
    for tok in raw.split_whitespace() {
        let low = tok.to_ascii_lowercase();
        if low.starts_with("-xmx") {
            if !replaced {
                out.push(format!("-Xmx{gb}G"));
                replaced = true;
            }
            continue;
        }
        if low.starts_with("-xms") {
            if let Some(xms_mb) = parse_xmx_mb(&tok.replacen("-Xms", "-Xmx", 1).replacen("-xms", "-Xmx", 1)) {
                if xms_mb > max_mb {
                    out.push(format!("-Xms{}G", (gb / 2).max(2).min(gb)));
                    continue;
                }
            }
        }
        out.push(tok.to_string());
    }
    if !replaced {
        out.insert(0, format!("-Xmx{gb}G"));
    }
    out.join(" ")
}

/// Classify a shader pack filename into Standard (+2 GB) or Heavy (+4 GB).
pub fn classify_shader_name(name: &str) -> ShaderRamTier {
    let low = name.to_ascii_lowercase();
    let heavy_markers = [
        "ptgi", "seus", "iteration", "kappa", "continuum", "rethinking",
        "bliss", "photon", "nostalgia", "apollo", "mollusc", "solas",
        "patrix", "raytrac", "pbr", "extreme", "ultra",
    ];
    if heavy_markers.iter().any(|m| low.contains(m)) {
        ShaderRamTier::Heavy
    } else {
        ShaderRamTier::Standard
    }
}

/// Try to extract an explicit recommended RAM figure (in GB) from a modpack description, e.g.
/// "6GB of RAM", "allocate 6-8 GB", "recomenda 8 GB".
pub fn parse_recommended_ram_hint(text: &str) -> Option<u64> {
    let low = text.to_ascii_lowercase();
    let bytes = low.as_bytes();
    let mut best: Option<u64> = None;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let num: u64 = low[start..i].parse().unwrap_or(0);
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if (3..=24).contains(&num) && low[j..].starts_with("gb") {
                let win_start = start.saturating_sub(42);
                let win_end = (j + 36).min(low.len());
                let ctx = &low[win_start..win_end];
                let mentions_ram = ctx.contains("ram")
                    || ctx.contains("memor")
                    || ctx.contains("allocat")
                    || ctx.contains("alocar")
                    || ctx.contains("xmx")
                    || ctx.contains("recom");
                if mentions_ram {
                    best = Some(best.map(|b| b.max(num)).unwrap_or(num));
                }
            }
        } else {
            i += 1;
        }
    }
    best
}

pub fn safe_client_ram_max_gb(system_ram_gb: u64) -> u64 {
    if system_ram_gb == 0 {
        return 12;
    }
    if system_ram_gb <= 6 {
        return system_ram_gb.saturating_sub(2).max(2);
    }
    if system_ram_gb <= 8 {
        return 5;
    }
    if system_ram_gb <= 12 {
        return 8;
    }
    system_ram_gb.saturating_sub(4).clamp(4, 16)
}

fn norm_path_str(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/")
}

fn find_official_mc_dir(env: &Env, game_dir: &Path) -> Option<PathBuf> {
    if game_dir.join("launcher_profiles.json").is_file() {
        return Some(game_dir.to_path_buf());
    }
    for anc in game_dir.ancestors().skip(1).take(2) {
        if anc.join("launcher_profiles.json").is_file() {
            return Some(anc.to_path_buf());
        }
    }
    if let Env::Official { mc_dir } = env {
        if mc_dir.join("launcher_profiles.json").is_file() {
            return Some(mc_dir.clone());
        }
    }
    let def = default_official_dir();
    if def.join("launcher_profiles.json").is_file() {
        return Some(def);
    }
    None
}

fn find_prism_instance_dir(game_dir: &Path) -> Option<PathBuf> {
    if game_dir.join("instance.cfg").is_file() {
        return Some(game_dir.to_path_buf());
    }
    if let Some(parent) = game_dir.parent() {
        if parent.join("instance.cfg").is_file() {
            return Some(parent.to_path_buf());
        }
    }
    None
}

fn find_modrinth_app_db(game_dir: &Path) -> Option<PathBuf> {
    let profiles_dir = game_dir.parent()?;
    if profiles_dir.file_name().and_then(|n| n.to_str()).map(|s| s.eq_ignore_ascii_case("profiles")).unwrap_or(false) {
        let db = profiles_dir.parent()?.join("app.db");
        if db.is_file() {
            return Some(db);
        }
    }
    None
}

fn is_general_ini_section(section: &str) -> bool {
    section.is_empty() || section.eq_ignore_ascii_case("General")
}

fn parse_ini_section_header(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
        Some(t[1..t.len() - 1].trim())
    } else {
        None
    }
}

/// Read the effective memory allocation (in MB) of a Prism Launcher instance from `[General]`
/// of `instance.cfg` (falling back to global `prismlauncher.cfg` when `OverrideMemory=false`,
/// and honoring explicit `-Xmx` in `JvmArgs` when `OverrideJavaArgs=true`).
fn read_prism_instance_ram_mb(inst: &Path) -> Option<u64> {
    let mut override_mem = false;
    let mut max_mb: Option<u64> = None;
    let mut override_args = false;
    let mut jvm_args: Option<String> = None;
    if let Ok(cfg) = std::fs::read_to_string(inst.join("instance.cfg")) {
        let mut section = String::new();
        for line in cfg.lines() {
            if let Some(sec) = parse_ini_section_header(line) {
                section = sec.to_string();
                continue;
            }
            if !is_general_ini_section(&section) {
                continue;
            }
            if let Some(v) = line.strip_prefix("OverrideMemory=") {
                override_mem = v.trim().eq_ignore_ascii_case("true");
            } else if let Some(v) = line.strip_prefix("MaxMemAlloc=") {
                max_mb = v.trim().parse::<u64>().ok().filter(|&m| m > 0);
            } else if let Some(v) = line.strip_prefix("OverrideJavaArgs=") {
                override_args = v.trim().eq_ignore_ascii_case("true");
            } else if let Some(v) = line.strip_prefix("JvmArgs=") {
                let s = v.trim();
                if !s.is_empty() {
                    jvm_args = Some(s.to_string());
                }
            }
        }
    }
    if override_args {
        if let Some(xmx) = jvm_args.as_deref().and_then(parse_xmx_mb) {
            return Some(xmx);
        }
    }
    if override_mem {
        if let Some(m) = max_mb {
            return Some(m);
        }
    }
    // When instance-level override is off, Prism uses its global `prismlauncher.cfg` `MaxMemAlloc`.
    if let Some(global_cfg) = inst.parent().and_then(|p| p.parent()).map(|p| p.join("prismlauncher.cfg")) {
        if let Ok(raw) = std::fs::read_to_string(global_cfg) {
            let mut section = String::new();
            for line in raw.lines() {
                if let Some(sec) = parse_ini_section_header(line) {
                    section = sec.to_string();
                    continue;
                }
                if !is_general_ini_section(&section) {
                    continue;
                }
                if let Some(v) = line.strip_prefix("MaxMemAlloc=") {
                    if let Ok(m) = v.trim().parse::<u64>() {
                        if m > 0 {
                            return Some(m);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Update `OverrideMemory`, `MaxMemAlloc`, `MinMemAlloc` (and optionally `name`) strictly inside
/// the `[General]` section of a Prism `instance.cfg`, before any `[UI]` or other sections, while
/// cleaning any conflicting `-Xmx` inside `[General]/JvmArgs` and removing stray memory keys that
/// might have been written under other sections.
fn update_prism_instance_cfg_memory(cfg_path: &Path, display_name: Option<&str>, ram_mb: u64) -> Result<(), String> {
    let min_mb = ram_mb.min(2048);
    if !cfg_path.is_file() {
        let name = display_name.unwrap_or("Modpack");
        let cfg = format!(
            "[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={name}\niconKey=default\nOverrideMemory=true\nMaxMemAlloc={ram_mb}\nMinMemAlloc={min_mb}\n"
        );
        return atomic_write(cfg_path, &cfg);
    }
    let raw = std::fs::read_to_string(cfg_path).unwrap_or_else(|_| "[General]\n".into());
    let mut lines: Vec<String> = Vec::new();
    let mut saw_general_header = false;
    let mut inserted_missing = false;
    let mut section = String::new();
    let (mut has_name, mut has_ov, mut has_max, mut has_min) = (false, false, false, false);

    let flush_missing = |out: &mut Vec<String>, has_name: bool, has_ov: bool, has_max: bool, has_min: bool| {
        if let Some(n) = display_name {
            if !has_name {
                out.push(format!("name={n}"));
            }
        }
        if !has_ov {
            out.push("OverrideMemory=true".into());
        }
        if !has_max {
            out.push(format!("MaxMemAlloc={ram_mb}"));
        }
        if !has_min {
            out.push(format!("MinMemAlloc={min_mb}"));
        }
    };

    for line in raw.lines() {
        if let Some(sec) = parse_ini_section_header(line) {
            if is_general_ini_section(&section) && !is_general_ini_section(sec) && !inserted_missing {
                flush_missing(&mut lines, has_name, has_ov, has_max, has_min);
                inserted_missing = true;
            }
            if sec.eq_ignore_ascii_case("General") {
                saw_general_header = true;
            }
            section = sec.to_string();
            lines.push(line.to_string());
            continue;
        }
        if is_general_ini_section(&section) {
            if let Some(n) = display_name {
                if line.starts_with("name=") {
                    lines.push(format!("name={n}"));
                    has_name = true;
                    continue;
                }
            }
            if line.starts_with("OverrideMemory=") {
                if !has_ov {
                    lines.push("OverrideMemory=true".into());
                    has_ov = true;
                }
            } else if line.starts_with("MaxMemAlloc=") {
                if !has_max {
                    lines.push(format!("MaxMemAlloc={ram_mb}"));
                    has_max = true;
                }
            } else if line.starts_with("MinMemAlloc=") {
                if !has_min {
                    lines.push(format!("MinMemAlloc={min_mb}"));
                    has_min = true;
                }
            } else if let Some(val) = line.strip_prefix("JvmArgs=") {
                let low = val.to_ascii_lowercase();
                if low.contains("-xmx") || low.contains("-xms") {
                    let cleaned = strip_xmx_and_clamp_xms(val, ram_mb);
                    lines.push(format!("JvmArgs={cleaned}"));
                } else {
                    lines.push(line.to_string());
                }
            } else {
                lines.push(line.to_string());
            }
        } else {
            // Strip stray memory keys accidentally placed in `[UI]` or another non-`[General]` section.
            if line.starts_with("OverrideMemory=") || line.starts_with("MaxMemAlloc=") || line.starts_with("MinMemAlloc=") {
                continue;
            }
            lines.push(line.to_string());
        }
    }
    if !inserted_missing {
        flush_missing(&mut lines, has_name, has_ov, has_max, has_min);
    }
    if !saw_general_header {
        lines.insert(0, "[General]".into());
    }
    atomic_write(cfg_path, &(lines.join("\n") + "\n"))
}

/// Inspect a Modrinth App SQLite database for a per-instance memory override column.
fn modrinth_instance_mem_column(conn: &rusqlite::Connection) -> Option<(&'static str, &'static str)> {
    for (table, candidates) in [
        ("instances", &["override_java_memory_max", "override_memory_max", "memory_max", "mc_memory_max"][..]),
        ("profiles", &["override_memory_max", "override_java_memory_max", "memory_max", "mc_memory_max"][..]),
    ] {
        let sql = format!("PRAGMA table_info({table})");
        if let Ok(mut stmt) = conn.prepare(&sql) {
            let cols: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .ok()
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default();
            for cand in candidates {
                if cols.iter().any(|c| c.eq_ignore_ascii_case(cand)) {
                    return Some((table, *cand));
                }
            }
        }
    }
    None
}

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

/// Detect which launcher owns `game_dir` and read its currently allocated RAM (in MB).
pub fn read_profile_ram_mb(env: &Env, game_dir: &Path) -> (String, Option<u64>) {
    // 1. Prism Launcher (`instance.cfg`)
    if let Some(inst) = find_prism_instance_dir(game_dir) {
        return ("prism".into(), read_prism_instance_ram_mb(&inst));
    }

    // 2. CurseForge App (`minecraftinstance.json`)
    if game_dir.join("minecraftinstance.json").is_file() {
        let mb = std::fs::read_to_string(game_dir.join("minecraftinstance.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| {
                if let Some(xmx) = v["javaArgsOverride"].as_str().and_then(parse_xmx_mb) {
                    return Some(xmx);
                }
                if v["isMemoryOverride"].as_bool() == Some(false) {
                    return None;
                }
                v["allocatedMemory"].as_u64().filter(|&m| m > 0)
            });
        return ("curseforge".into(), mb);
    }

    // 3. Modrinth App (`profile.json` or `../app.db`)
    if game_dir.join("profile.json").is_file() {
        let mb = std::fs::read_to_string(game_dir.join("profile.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["java"]["memory"]["maximum"].as_u64().or_else(|| v["memory"]["maximum"].as_u64()))
            .filter(|&m| m > 0);
        return ("modrinth".into(), mb);
    }
    if let Some(db) = find_modrinth_app_db(game_dir) {
        let folder = game_dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mb = rusqlite::Connection::open_with_flags(&db, flags).ok().and_then(|conn| {
            let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
            if !folder.is_empty() {
                if let Some((table, col)) = modrinth_instance_mem_column(&conn) {
                    let q = format!("SELECT {col} FROM {table} WHERE path = ?1 LIMIT 1");
                    if let Ok(Some(m)) = conn.query_row(&q, [&folder], |r| r.get::<_, Option<u64>>(0)) {
                        if m > 0 {
                            return Some(m);
                        }
                    }
                }
            }
            conn.query_row("SELECT mc_memory_max FROM settings LIMIT 1", [], |r| r.get::<_, u64>(0)).ok().filter(|&m| m > 0)
        });
        return ("modrinth".into(), mb);
    }

    // 4. Official Minecraft Launcher (`launcher_profiles.json`)
    if let Some(mc_dir) = find_official_mc_dir(env, game_dir) {
        let target_norm = norm_path_str(game_dir);
        let mc_norm = norm_path_str(&mc_dir);
        if let Ok(text) = std::fs::read_to_string(mc_dir.join("launcher_profiles.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if let Some(obj) = v["profiles"].as_object() {
                    let mut matched_any = false;
                    let mut best_mb: Option<u64> = None;
                    for (_k, e) in obj {
                        let gd = e["gameDir"].as_str().unwrap_or("").trim();
                        let matches = if !gd.is_empty() {
                            norm_path_str(Path::new(gd)) == target_norm
                        } else {
                            target_norm == mc_norm
                        };
                        if matches {
                            matched_any = true;
                            if let Some(mb) = e["javaArgs"].as_str().and_then(parse_xmx_mb) {
                                best_mb = Some(mb);
                                break;
                            }
                        }
                    }
                    if matched_any {
                        return ("official".into(), best_mb.or(Some(2048)));
                    }
                    if target_norm == mc_norm {
                        return ("official".into(), Some(2048));
                    }
                }
            }
        }
    }

    ("unknown".into(), None)
}

/// Calculate the recommended Minecraft client RAM for a profile (mods + shaders + HD textures),
/// safely clamped to this computer's physical memory.
pub fn recommend_profile_ram(
    env: &Env,
    game_dir: &Path,
    pack_recommended_gb: Option<u64>,
    shader_override: ShaderRamTier,
    hd_resourcepack_override: Option<bool>,
) -> RamPlan {
    let (launcher, current_ram_mb) = read_profile_ram_mb(env, game_dir);
    let system_ram_gb = crate::hosting::total_ram_gb();
    let safe_max_gb = safe_client_ram_max_gb(system_ram_gb);

    let (_, mods) = list_files(&game_dir.join("mods").to_string_lossy(), ".jar");
    let active_mods = mods.iter().filter(|m| !m.name.to_ascii_lowercase().ends_with(".disabled")).count();

    let (_, shaders) = list_files(&game_dir.join("shaderpacks").to_string_lossy(), ".zip");
    let detected_shader_tier = if shaders.is_empty() {
        ShaderRamTier::None
    } else if shaders.iter().any(|f| classify_shader_name(&f.name) == ShaderRamTier::Heavy) {
        ShaderRamTier::Heavy
    } else {
        ShaderRamTier::Standard
    };
    let effective_shader_tier = match shader_override {
        ShaderRamTier::Auto => detected_shader_tier,
        other => other,
    };

    let (_, rps) = list_files(&game_dir.join("resourcepacks").to_string_lossy(), ".zip");
    let detected_hd_tier: u64 = rps
        .iter()
        .map(|f| {
            let low = f.name.to_ascii_lowercase();
            if low.contains("512x") || low.contains("256x") || low.contains("pbr") || f.size > 100 * 1024 * 1024 {
                2
            } else if low.contains("128x") || low.contains("64x") || low.contains("hd") || f.size > 30 * 1024 * 1024 {
                1
            } else {
                0
            }
        })
        .max()
        .unwrap_or(0);
    let resourcepack_bonus_gb = match hd_resourcepack_override {
        Some(true) => detected_hd_tier.max(1),
        Some(false) => 0,
        None => detected_hd_tier,
    };

    let count_base_gb: u64 = match active_mods {
        0..=25 => 4,
        26..=80 => 6,
        81..=160 => 8,
        161..=260 => 10,
        _ => 12,
    };
    let base_modpack_gb = match pack_recommended_gb.filter(|&g| (2..=24).contains(&g)) {
        Some(hint) => hint.max(count_base_gb),
        None => count_base_gb,
    };

    let shader_bonus_gb: u64 = match effective_shader_tier {
        ShaderRamTier::Heavy => 4,
        ShaderRamTier::Standard => 2,
        ShaderRamTier::None | ShaderRamTier::Auto => 0,
    };

    let ideal_gb = base_modpack_gb + shader_bonus_gb + resourcepack_bonus_gb;
    let recommended_gb = ideal_gb.min(safe_max_gb).max(2);
    let capped_by_pc = ideal_gb > safe_max_gb;

    let mut reasons = Vec::new();
    if let Some(hint) = pack_recommended_gb.filter(|&g| (2..=24).contains(&g)) {
        reasons.push(format!("Base do modpack: {base_modpack_gb} GB (pack recomenda {hint} GB; {active_mods} mods ativos)"));
    } else {
        reasons.push(format!("Base do modpack ({active_mods} mods ativos): {base_modpack_gb} GB"));
    }
    match effective_shader_tier {
        ShaderRamTier::Standard => reasons.push("Com shaders (leve/normal): +2 GB".into()),
        ShaderRamTier::Heavy => reasons.push("Com shaders pesados / PBR / ray tracing: +4 GB".into()),
        _ => {}
    }
    if resourcepack_bonus_gb > 0 {
        reasons.push(format!("Texturas HD / PBR: +{resourcepack_bonus_gb} GB"));
    }
    if capped_by_pc {
        reasons.push(format!("Ajustado para {recommended_gb} GB (limite seguro para seu PC com {system_ram_gb} GB de RAM)"));
    }

    let cur_gb_for_mirror = current_ram_mb.map(|mb| ((mb as f64) / 1024.0).round().max(1.0) as u64);
    let mirrored_mismatch = cur_gb_for_mirror
        .and_then(|g| mirrored_ram_mismatch_gb(env, game_dir, g))
        .map(|(lbl, g)| (lbl.to_string(), g));

    RamPlan {
        launcher,
        current_ram_mb,
        system_ram_gb,
        safe_max_gb,
        mod_count: active_mods,
        shader_count: shaders.len(),
        detected_shader_tier,
        effective_shader_tier,
        base_modpack_gb,
        shader_bonus_gb,
        resourcepack_bonus_gb,
        ideal_gb,
        recommended_gb,
        capped_by_pc,
        reasons,
        mirrored_mismatch,
    }
}

/// Read the clean display name and MC version of a Prism instance directory.
fn prism_instance_identity(inst: &Path) -> (Option<String>, Option<String>) {
    let name = std::fs::read_to_string(inst.join("instance.cfg")).ok().and_then(|raw| {
        let mut section = String::new();
        for line in raw.lines() {
            if let Some(sec) = parse_ini_section_header(line) {
                section = sec.to_string();
                continue;
            }
            if is_general_ini_section(&section) {
                if let Some(v) = line.strip_prefix("name=") {
                    let t = v.trim();
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                }
            }
        }
        None
    });
    let mc = std::fs::read_to_string(inst.join("mmc-pack.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| {
            v["components"].as_array().and_then(|arr| {
                arr.iter()
                    .find(|c| c["uid"].as_str() == Some("net.minecraft"))
                    .and_then(|c| c["version"].as_str())
                    .map(|s| s.to_string())
            })
        });
    (name, mc)
}

/// Find any mirrored Prism Launcher instance(s) that correspond to a non-Prism modpack folder
/// (e.g. an Official `modbot-profiles/...` pack previously provisioned into Prism by clicking Jogar).
fn find_mirrored_prism_instances(env: &Env, game_dir: &Path) -> Vec<PathBuf> {
    let prism_root = match env {
        Env::Prism { instances_dir, .. } => instances_dir.clone(),
        _ => prism_instances_dir(&default_prism_dir()),
    };
    if !prism_root.is_dir() {
        return Vec::new();
    }
    let target_norm = norm_path_str(game_dir);
    let mut official_name: Option<String> = None;
    let mut official_mc: Option<String> = None;
    if let Some(mc_dir) = find_official_mc_dir(env, game_dir) {
        if let Ok(raw) = std::fs::read_to_string(mc_dir.join("launcher_profiles.json")) {
            if let Ok(lp) = serde_json::from_str::<Value>(&raw) {
                if let Some(profiles) = lp["profiles"].as_object() {
                    for (_k, entry) in profiles {
                        let gd = entry["gameDir"].as_str().unwrap_or("").trim();
                        if !gd.is_empty() && norm_path_str(Path::new(gd)) == target_norm {
                            if let Some(n) = entry["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                official_name = Some(n.to_string());
                            }
                            if let Some(lvid) = entry["lastVersionId"].as_str() {
                                if let Some((_, Some(mc), _)) = classify(lvid) {
                                    official_mc = Some(mc);
                                }
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
    let (meta_name, meta_mc, _, _) = resolve_pack_metadata(env, game_dir, &LaunchHints::default());
    let pack_name = official_name.unwrap_or(meta_name);
    let mc_ver = official_mc.or(meta_mc).or_else(|| {
        game_dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|f| f.split('-').next())
            .filter(|p| p.starts_with("1.") || p.starts_with("2."))
            .map(|s| s.to_string())
    });
    let name_slug = slug(&clean_pack_display_name(&pack_name));
    if name_slug.is_empty() {
        return Vec::new();
    }
    let expected_folder = match mc_ver.as_deref() {
        Some(mc) if !mc.is_empty() && !name_slug.contains(mc) => format!("{name_slug}-{mc}"),
        _ => name_slug.clone(),
    };
    let mut matches = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&prism_root) {
        for entry in rd.flatten() {
            let inst = entry.path();
            if !inst.is_dir() || !inst.join("instance.cfg").is_file() {
                continue;
            }
            if norm_path_str(&prism_game_dir(&inst)) == target_norm || norm_path_str(&inst) == target_norm {
                continue;
            }
            let folder = inst.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
            let (inst_name, inst_mc) = prism_instance_identity(&inst);
            let inst_slug = inst_name.as_deref().map(|n| slug(&clean_pack_display_name(n))).unwrap_or_default();
            let folder_hit = folder == expected_folder || folder == name_slug;
            let name_hit = !inst_slug.is_empty()
                && inst_slug == name_slug
                && match (&mc_ver, &inst_mc) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                };
            if folder_hit || name_hit {
                matches.push(inst);
            }
        }
    }
    matches
}

/// If a non-Prism profile has a mirrored Prism instance (or vice versa) whose saved RAM differs
/// from `expected_gb`, return `(launcher_label, mirrored_ram_gb)` so the UI lets the user re-apply
/// and bring both launchers into sync immediately.
pub fn mirrored_ram_mismatch_gb(env: &Env, game_dir: &Path, expected_gb: u64) -> Option<(&'static str, u64)> {
    let expected_mb = expected_gb * 1024;
    if find_prism_instance_dir(game_dir).is_none() {
        for prism_inst in find_mirrored_prism_instances(env, game_dir) {
            if let Some(m) = read_prism_instance_ram_mb(&prism_inst) {
                let g = ((m as f64) / 1024.0).round().max(1.0) as u64;
                if g != expected_gb && m != expected_mb {
                    return Some((launcher_display_name("prism"), g));
                }
            }
        }
    }
    None
}

/// If a Prism instance mirrors an isolated Official Launcher profile (e.g. under `modbot-profiles/`
/// with matching pack name and MC version, or pointing to the same `gameDir`), sync its `-Xmx` too.
fn sync_mirrored_official_profiles(env: &Env, game_dir: &Path, ram_gb: u64) -> bool {
    let Some(inst) = find_prism_instance_dir(game_dir) else { return false };
    let Some(mc_dir) = find_official_mc_dir(env, game_dir) else { return false };
    let lp_path = mc_dir.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read_to_string(&lp_path) else { return false };
    let Ok(mut lp) = serde_json::from_str::<Value>(&raw) else { return false };
    let Some(profiles) = lp["profiles"].as_object_mut() else { return false };
    let (inst_name, inst_mc) = prism_instance_identity(&inst);
    let inst_slug = inst_name
        .as_deref()
        .map(|n| slug(&clean_pack_display_name(n)))
        .filter(|s| !s.is_empty())
        .or_else(|| inst.file_name().and_then(|n| n.to_str()).map(slug))
        .unwrap_or_default();
    if inst_slug.is_empty() {
        return false;
    }
    let target_norm = norm_path_str(game_dir);
    let managed_norm = norm_path_str(&mc_dir.join(MANAGED_DIRNAME));
    let mut touched = false;
    for (_key, entry) in profiles.iter_mut() {
        let gd = entry["gameDir"].as_str().unwrap_or("").trim();
        if gd.is_empty() {
            continue;
        }
        let gd_norm = norm_path_str(Path::new(gd));
        let direct_hit = gd_norm == target_norm;
        let mirror_hit = gd_norm.starts_with(&managed_norm) && {
            let pname_slug = entry["name"].as_str().map(|n| slug(&clean_pack_display_name(n))).unwrap_or_default();
            let folder_slug = Path::new(gd).file_name().and_then(|n| n.to_str()).map(slug).unwrap_or_default();
            let mc_ok = match inst_mc.as_deref() {
                Some(mc) if !mc.is_empty() => {
                    let lvid = entry["lastVersionId"].as_str().unwrap_or("");
                    lvid.contains(mc) || gd_norm.contains(mc)
                }
                _ => true,
            };
            mc_ok && (pname_slug == inst_slug || folder_slug.ends_with(&inst_slug))
        };
        if direct_hit || mirror_hit {
            let next_args = update_jvm_xmx(entry["javaArgs"].as_str(), ram_gb);
            if entry["javaArgs"].as_str() != Some(next_args.as_str()) {
                entry["javaArgs"] = json!(next_args);
                touched = true;
            }
        }
    }
    if touched {
        let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
        let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
        let _ = atomic_write(&lp_path, &text);
    }
    touched
}

/// Persist the chosen RAM allocation (in GB) directly into the owning launcher's configuration
/// (Official Launcher, Prism Launcher, CurseForge App, or Modrinth App), sync any mirrored
/// Prism/Official copy of the same modpack, verify the write back from disk, and report if any
/// affected launcher is currently open (since an open launcher can keep old RAM in memory).
pub fn set_profile_ram(env: &Env, game_dir: &Path, ram_gb: u64) -> Result<Value, String> {
    if !(2..=64).contains(&ram_gb) {
        return Err("A quantidade de RAM precisa ficar entre 2 GB e 64 GB.".into());
    }
    let system_ram_gb = crate::hosting::total_ram_gb();
    let safe_max_gb = safe_client_ram_max_gb(system_ram_gb);
    let ram_mb = ram_gb * 1024;
    let (launcher, prev_mb) = read_profile_ram_mb(env, game_dir);
    let prev_gb = prev_mb.map(|m| ((m as f64) / 1024.0).round().max(1.0) as u64);

    let mut synced_launchers: Vec<String> = Vec::new();
    let mut updated_names: Vec<String> = Vec::new();

    match launcher.as_str() {
        "prism" => {
            let inst = find_prism_instance_dir(game_dir).ok_or("Não encontrei o instance.cfg do Prism Launcher.")?;
            let cfg_path = inst.join("instance.cfg");
            update_prism_instance_cfg_memory(&cfg_path, None, ram_mb)?;
            synced_launchers.push("prism".into());
            if sync_mirrored_official_profiles(env, game_dir, ram_gb) {
                synced_launchers.push("official".into());
            }
        }
        "curseforge" => {
            let cf_path = game_dir.join("minecraftinstance.json");
            let raw = std::fs::read_to_string(&cf_path).map_err(|e| format!("Não consegui ler minecraftinstance.json: {e}"))?;
            let mut v: Value = serde_json::from_str(&raw).map_err(|e| format!("minecraftinstance.json inválido: {e}"))?;
            v["isMemoryOverride"] = json!(true);
            v["allocatedMemory"] = json!(ram_mb);
            if let Some(ja) = v["javaArgsOverride"].as_str().map(|s| s.to_string()) {
                if ja.to_ascii_lowercase().contains("-xmx") {
                    v["javaArgsOverride"] = json!(update_jvm_xmx(Some(&ja), ram_gb));
                }
            }
            let text = serde_json::to_string_pretty(&v).unwrap_or_default() + "\n";
            atomic_write(&cf_path, &text)?;
            synced_launchers.push("curseforge".into());
            for prism_inst in find_mirrored_prism_instances(env, game_dir) {
                if update_prism_instance_cfg_memory(&prism_inst.join("instance.cfg"), None, ram_mb).is_ok()
                    && !synced_launchers.iter().any(|l| l == "prism")
                {
                    synced_launchers.push("prism".into());
                }
            }
        }
        "modrinth" => {
            let prof_path = game_dir.join("profile.json");
            if prof_path.is_file() {
                let raw = std::fs::read_to_string(&prof_path).map_err(|e| format!("Não consegui ler profile.json: {e}"))?;
                let mut v: Value = serde_json::from_str(&raw).map_err(|e| format!("profile.json inválido: {e}"))?;
                if !v["java"].is_object() {
                    v["java"] = json!({});
                }
                if !v["java"]["memory"].is_object() {
                    v["java"]["memory"] = json!({});
                }
                v["java"]["memory"]["maximum"] = json!(ram_mb);
                let text = serde_json::to_string_pretty(&v).unwrap_or_default() + "\n";
                atomic_write(&prof_path, &text)?;
            } else {
                let db = find_modrinth_app_db(game_dir).ok_or("Não encontrei a configuração do Modrinth App.")?;
                let conn = rusqlite::Connection::open(&db).map_err(|e| format!("Não consegui abrir o banco do Modrinth App (feche o Modrinth App e tente de novo): {e}"))?;
                let _ = conn.busy_timeout(std::time::Duration::from_millis(2500));
                let folder = game_dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let mut updated_instance = false;
                if !folder.is_empty() {
                    if let Some((table, col)) = modrinth_instance_mem_column(&conn) {
                        let sql = format!("UPDATE {table} SET {col} = ?1 WHERE path = ?2");
                        if let Ok(n) = conn.execute(&sql, rusqlite::params![ram_mb as i64, &folder]) {
                            if n > 0 {
                                updated_instance = true;
                            }
                        }
                    }
                }
                if !updated_instance {
                    conn.execute("UPDATE settings SET mc_memory_max = ?1", [ram_mb as i64])
                        .map_err(|e| format!("Não consegui atualizar a RAM no Modrinth App (feche o Modrinth App primeiro): {e}"))?;
                }
            }
            synced_launchers.push("modrinth".into());
            for prism_inst in find_mirrored_prism_instances(env, game_dir) {
                if update_prism_instance_cfg_memory(&prism_inst.join("instance.cfg"), None, ram_mb).is_ok()
                    && !synced_launchers.iter().any(|l| l == "prism")
                {
                    synced_launchers.push("prism".into());
                }
            }
        }
        "official" => {
            let mc_dir = find_official_mc_dir(env, game_dir).ok_or("launcher_profiles.json não encontrado.")?;
            let lp_path = mc_dir.join("launcher_profiles.json");
            let raw = std::fs::read_to_string(&lp_path).map_err(|e| format!("Não consegui ler launcher_profiles.json: {e}"))?;
            let mut lp: Value = serde_json::from_str(&raw).map_err(|e| format!("launcher_profiles.json inválido: {e}"))?;
            let target_norm = norm_path_str(game_dir);
            let mc_norm = norm_path_str(&mc_dir);
            let Some(profiles) = lp["profiles"].as_object_mut() else {
                return Err("launcher_profiles.json não tem a lista de perfis.".into());
            };
            for (_key, entry) in profiles.iter_mut() {
                let gd = entry["gameDir"].as_str().unwrap_or("").trim();
                let matches = if !gd.is_empty() {
                    norm_path_str(Path::new(gd)) == target_norm
                } else {
                    target_norm == mc_norm
                };
                if matches {
                    let next_args = update_jvm_xmx(entry["javaArgs"].as_str(), ram_gb);
                    entry["javaArgs"] = json!(next_args);
                    let pname = entry["name"].as_str().unwrap_or("Perfil").to_string();
                    updated_names.push(pname);
                }
            }
            if updated_names.is_empty() {
                return Err("Não encontrei um perfil correspondente no Minecraft Launcher oficial para esta pasta.".into());
            }
            let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
            let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
            atomic_write(&lp_path, &text)?;
            synced_launchers.push("official".into());
            for prism_inst in find_mirrored_prism_instances(env, game_dir) {
                if update_prism_instance_cfg_memory(&prism_inst.join("instance.cfg"), None, ram_mb).is_ok()
                    && !synced_launchers.iter().any(|l| l == "prism")
                {
                    synced_launchers.push("prism".into());
                }
            }
        }
        _ => return Err("Não reconheci de qual launcher é esta pasta (suporte automático para Minecraft Launcher oficial, Prism, Modrinth App e CurseForge).".into()),
    }

    // Read back from disk to verify the change actually persisted.
    let (_, verified_mb) = read_profile_ram_mb(env, game_dir);
    let verified_gb = verified_mb.map(|m| ((m as f64) / 1024.0).round().max(1.0) as u64);
    if verified_gb != Some(ram_gb) {
        return Err(format!(
            "Tentei salvar {ram_gb} GB no {}, mas o arquivo ainda leu {}. Feche o launcher e tente novamente.",
            launcher_display_name(&launcher),
            verified_gb.map(|g| format!("{g} GB")).unwrap_or_else(|| "padrão".into())
        ));
    }

    let running_launchers: Vec<&'static str> = synced_launchers
        .iter()
        .filter(|id| is_launcher_running(id))
        .map(|id| launcher_display_name(id))
        .collect();
    let launcher_running = !running_launchers.is_empty();
    let synced_labels: Vec<&'static str> = synced_launchers.iter().map(|id| launcher_display_name(id)).collect();
    let note = if launcher_running {
        format!(
            "Atenção: {} está aberto agora. Feche-o completamente e clique em Aplicar de novo — enquanto estiver aberto, ele mantém a RAM antiga na memória e pode sobrescrever o arquivo ao fechar.",
            running_launchers.join(" e ")
        )
    } else if synced_labels.len() > 1 {
        format!("Salvo em {} — na próxima vez que abrir o Minecraft já entra com {ram_gb} GB.", synced_labels.join(" e "))
    } else {
        format!("Salvo no {} — na próxima vez que abrir o Minecraft já entra com {ram_gb} GB.", launcher_display_name(&launcher))
    };

    Ok(json!({
        "success": true,
        "launcher": launcher,
        "syncedLaunchers": synced_launchers,
        "profilesUpdated": updated_names,
        "previousRamGb": prev_gb,
        "newRamGb": ram_gb,
        "newRamMb": ram_mb,
        "verifiedRamGb": verified_gb,
        "launcherRunning": launcher_running,
        "runningLaunchers": running_launchers,
        "systemRamGb": system_ram_gb,
        "warning": (ram_gb > safe_max_gb).then(|| format!("Acima do limite seguro recomendado ({safe_max_gb} GB) para seu PC de {system_ram_gb} GB.")),
        "note": note,
    }))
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

fn clean_pack_display_name(raw: &str) -> String {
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

fn resolve_pack_metadata(env: &Env, game_dir: &Path, hints: &LaunchHints) -> (String, Option<String>, Option<String>, Option<String>) {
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

fn remove_curseforge_registry_entry(registry_path: &Path, game_dir: &Path) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_new_pack_and_provision_isolated_vanilla(){
        let root=std::env::temp_dir().join(format!("packpilot-vanilla-{}-{}",std::process::id(),crate::storage::now_secs()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("launcher_profiles.json"),r#"{"profiles":{}}"#).unwrap();
        let mut pack=NewPack{name:String::new(),mc:"1.21.1".into(),launcher:"official".into(),loader:"vanilla".into(),ram:None};
        for invalid in ["","   ","../teste","---","teste\\outra","nome\nchave"] {
            pack.name=invalid.into();
            assert!(pack.validate().is_err());
        }
        pack.name="Meu Mundo".into();
        assert_eq!(pack.validate().unwrap(),"meu-mundo");
        for env in [Env::Official{mc_dir:root.clone()},Env::Prism{instances_dir:root.join("instances"),data_dir:root.clone()}]{
            let v=pack.create(&env,&|_|{}).unwrap();
            let game=Path::new(v["gameDir"].as_str().unwrap());
            assert!(game.starts_with(&root) && game!=root);
            for folder in ["mods","resourcepacks","shaderpacks"] {assert!(game.join(folder).is_dir());}
            assert!(game.join("packpilot-pack.json").is_file());
            assert!(pack.create(&env,&|_|{}).is_err());
            let det=match &env {Env::Official{mc_dir}=>detect_official(mc_dir),Env::Prism{instances_dir,..}=>detect_prism(instances_dir)};
            assert!(det.profiles.iter().any(|p|p.loader=="vanilla" && p.display_name.as_deref()==Some("Meu Mundo")));
            pack.launcher="prism".into();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn toggle_mod_enables_and_disables_cleanly() {
        let tmp = std::env::temp_dir().join(format!("pp-toggle-test-{}", crate::storage::now_secs()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("sodium.jar"), b"fake").unwrap();
        let d = tmp.to_string_lossy().to_string();
        let off = toggle_mod_file(&d, "sodium.jar").unwrap();
        assert_eq!(off, "sodium.jar.disabled");
        assert!(tmp.join("sodium.jar.disabled").is_file());
        let on = toggle_mod_file(&d, &off).unwrap();
        assert_eq!(on, "sodium.jar");
        assert!(tmp.join("sodium.jar").is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_modrinth_and_curseforge_instances() {
        let tmp = std::env::temp_dir().join(format!("pp-launchers-test-{}", crate::storage::now_secs()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mr = tmp.join("mr").join("MeuPack");
        std::fs::create_dir_all(mr.join("mods")).unwrap();
        std::fs::write(mr.join("profile.json"), r#"{"name":"Meu Pack MR","game_version":"1.21.1","loader":"fabric","loader_version":"0.16.0"}"#).unwrap();
        let cf = tmp.join("cf").join("ATM");
        std::fs::create_dir_all(cf.join("mods")).unwrap();
        std::fs::write(cf.join("minecraftinstance.json"), r#"{"name":"All The Mods","gameVersion":"1.21.1","baseModLoader":{"name":"neoforge-21.1.72"}}"#).unwrap();

        let mlist = detect_modrinth_app(&tmp.join("mr"));
        assert_eq!(mlist.len(), 1);
        assert_eq!(mlist[0].loader, "fabric");
        assert_eq!(mlist[0].mc_version.as_deref(), Some("1.21.1"));
        assert!(mlist[0].display_name.as_deref().unwrap_or("").contains("Modrinth"));

        let clist = detect_curseforge(&tmp.join("cf"));
        assert_eq!(clist.len(), 1);
        assert_eq!(clist[0].loader, "neoforge");
        assert!(clist[0].display_name.as_deref().unwrap_or("").contains("CurseForge"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_ram_hints_and_updates_jvm_xmx() {
        assert_eq!(parse_xmx_mb("-Xmx6G -XX:+UseG1GC"), Some(6144));
        assert_eq!(parse_xmx_mb("-XX:+UseG1GC -Xmx12G"), Some(12288));
        assert_eq!(parse_xmx_mb("-Xmx4G -XX:+UseG1GC -Xmx10G"), Some(10240));
        assert_eq!(parse_xmx_mb("-Xmx8192M -Xms2G"), Some(8192));
        assert_eq!(
            update_jvm_xmx(Some("-Xmx6G -XX:+UseG1GC"), 10),
            "-Xmx10G -XX:+UseG1GC"
        );
        assert_eq!(
            update_jvm_xmx(Some("-Xmx12G -Xms10G -XX:+UseG1GC"), 6),
            "-Xmx6G -Xms3G -XX:+UseG1GC"
        );
        assert_eq!(parse_recommended_ram_hint("Recommended RAM: 6GB for smooth gameplay"), Some(6));
        assert_eq!(parse_recommended_ram_hint("Alocar pelo menos 8 GB de memória"), Some(8));
        assert_eq!(classify_shader_name("SEUS_PTGI_HRR_3.zip"), ShaderRamTier::Heavy);
        assert_eq!(classify_shader_name("ComplementaryUnbound_r5.zip"), ShaderRamTier::Standard);
    }

    #[test]
    fn persists_ram_across_official_prism_curseforge_and_modrinth() {
        let tmp = std::env::temp_dir().join(format!("pp-ram-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        // 1. Official launcher
        let mc_dir = tmp.join("official");
        let pack_dir = mc_dir.join("modbot-profiles").join("1.21.1-sky");
        std::fs::create_dir_all(pack_dir.join("mods")).unwrap();
        std::fs::create_dir_all(pack_dir.join("shaderpacks")).unwrap();
        std::fs::write(pack_dir.join("shaderpacks").join("SEUS_PTGI.zip"), b"s").unwrap();
        let lp = json!({
            "profiles": {
                "sky": {
                    "name": "Sky Pack",
                    "lastVersionId": "neoforge-21.1",
                    "gameDir": pack_dir.to_string_lossy(),
                    "javaArgs": "-Xmx6G -XX:+UseG1GC"
                }
            }
        });
        std::fs::write(mc_dir.join("launcher_profiles.json"), lp.to_string()).unwrap();
        let env = Env::Official { mc_dir: mc_dir.clone() };
        let plan = recommend_profile_ram(&env, &pack_dir, Some(6), ShaderRamTier::Auto, None);
        assert_eq!(plan.launcher, "official");
        assert_eq!(plan.current_ram_gb(), Some(6));
        assert_eq!(plan.base_modpack_gb, 6);
        assert_eq!(plan.shader_bonus_gb, 4);
        assert_eq!(plan.ideal_gb, 10);

        let res = set_profile_ram(&env, &pack_dir, 10).unwrap();
        assert_eq!(res["previousRamGb"].as_u64(), Some(6));
        assert_eq!(res["newRamGb"].as_u64(), Some(10));
        assert_eq!(read_profile_ram_mb(&env, &pack_dir), ("official".into(), Some(10240)));

        // 2. Prism Launcher (including [UI] section, missing keys in [General], stale keys in [UI], and JvmArgs -Xmx)
        let prism_root = tmp.join("prism_data");
        let prism_instances = prism_root.join("instances");
        std::fs::create_dir_all(&prism_instances).unwrap();
        std::fs::write(prism_root.join("prismlauncher.cfg"), "[General]\nMaxMemAlloc=4096\n").unwrap();
        let prism_inst = prism_instances.join("test-pack-1.20.1");
        let prism_gd = prism_inst.join(".minecraft");
        std::fs::create_dir_all(prism_gd.join("mods")).unwrap();
        // OverrideMemory=false must read global 4096 MB, not stray [UI] MaxMemAlloc=99999
        std::fs::write(
            prism_inst.join("instance.cfg"),
            "[General]\nname=Test Pack\nOverrideMemory=false\nOverrideJavaArgs=true\nJvmArgs=-XX:+UseG1GC -Xmx4G -Xms12G\n\n[UI]\nMaxMemAlloc=99999\nmods_Page=1\n",
        )
        .unwrap();
        assert_eq!(read_profile_ram_mb(&env, &prism_gd), ("prism".into(), Some(4096)));

        set_profile_ram(&env, &prism_gd, 10).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &prism_gd), ("prism".into(), Some(10240)));
        let prism_cfg_after = std::fs::read_to_string(prism_inst.join("instance.cfg")).unwrap();
        let ui_pos = prism_cfg_after.find("[UI]").expect("[UI] preserved");
        let max_pos = prism_cfg_after.find("MaxMemAlloc=10240").expect("MaxMemAlloc written");
        let ov_pos = prism_cfg_after.find("OverrideMemory=true").expect("OverrideMemory written");
        assert!(max_pos < ui_pos && ov_pos < ui_pos, "memory keys must live inside [General], before [UI]:\n{prism_cfg_after}");
        assert!(!prism_cfg_after[ui_pos..].contains("MaxMemAlloc="), "stray [UI] MaxMemAlloc must be removed");
        assert!(!prism_cfg_after.contains("-Xmx4G"), "conflicting JvmArgs -Xmx must be stripped:\n{prism_cfg_after}");

        // Lowering RAM (10 GB -> 6 GB) must stick and never bounce back up
        set_profile_ram(&env, &prism_gd, 6).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &prism_gd), ("prism".into(), Some(6144)));

        // Cross-launcher sync: Official <-> mirrored Prism instance
        let prism_sky = prism_instances.join("sky-pack-1.21.1");
        std::fs::create_dir_all(prism_sky.join(".minecraft").join("mods")).unwrap();
        std::fs::write(
            prism_sky.join("instance.cfg"),
            "[General]\nname=Sky Pack\nOverrideMemory=true\nMaxMemAlloc=14336\nMinMemAlloc=2048\n\n[UI]\nfoo=1\n",
        )
        .unwrap();
        std::fs::write(
            prism_sky.join("mmc-pack.json"),
            r#"{"formatVersion":1,"components":[{"uid":"net.minecraft","version":"1.21.1"}]}"#,
        )
        .unwrap();
        let prism_env = Env::Prism { data_dir: prism_root.clone(), instances_dir: prism_instances.clone() };
        assert_eq!(mirrored_ram_mismatch_gb(&prism_env, &pack_dir, 10), Some(("Prism Launcher", 14)));
        let sync_res = set_profile_ram(&prism_env, &pack_dir, 8).unwrap();
        assert_eq!(sync_res["newRamGb"].as_u64(), Some(8));
        assert_eq!(read_profile_ram_mb(&env, &pack_dir), ("official".into(), Some(8192)));
        assert_eq!(read_profile_ram_mb(&prism_env, &prism_sky.join(".minecraft")), ("prism".into(), Some(8192)));
        assert_eq!(mirrored_ram_mismatch_gb(&prism_env, &pack_dir, 8), None);
        // Reverse sync: Prism -> Official
        set_profile_ram(&env, &prism_sky.join(".minecraft"), 12).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &pack_dir), ("official".into(), Some(12288)));
        assert_eq!(read_profile_ram_mb(&prism_env, &prism_sky.join(".minecraft")), ("prism".into(), Some(12288)));

        // 3. CurseForge App
        let cf_gd = tmp.join("cf_inst");
        std::fs::create_dir_all(cf_gd.join("mods")).unwrap();
        std::fs::write(cf_gd.join("minecraftinstance.json"), r#"{"name":"CF","allocatedMemory":6144,"isMemoryOverride":false}"#).unwrap();
        set_profile_ram(&env, &cf_gd, 10).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &cf_gd), ("curseforge".into(), Some(10240)));

        // 4. Modrinth profile.json
        let mr_gd = tmp.join("mr_inst");
        std::fs::create_dir_all(mr_gd.join("mods")).unwrap();
        std::fs::write(mr_gd.join("profile.json"), r#"{"name":"MR","java":{"memory":{"maximum":6144}}}"#).unwrap();
        set_profile_ram(&env, &mr_gd, 10).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &mr_gd), ("modrinth".into(), Some(10240)));

        // 5. Launch pre-selection bumps lastUsed in Official launcher_profiles.json
        let picked = select_official_profile_for_launch(&mc_dir, &pack_dir);
        assert_eq!(picked.as_deref(), Some("Sky Pack"));
        let lp_after: Value = serde_json::from_str(&std::fs::read_to_string(mc_dir.join("launcher_profiles.json")).unwrap()).unwrap();
        assert!(lp_after["profiles"]["sky"]["lastUsed"].as_str().unwrap_or("").starts_with("20"));
        assert_eq!(owner_launcher_of(&env, &prism_gd), "prism");
        assert_eq!(owner_launcher_of(&env, &cf_gd), "curseforge");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn provisions_prism_instance_with_mods_shaders_configs_ram_and_worlds() {
        let tmp = std::env::temp_dir().join(format!("pp-prism-prov-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        let src = tmp.join("source_pack");
        std::fs::create_dir_all(src.join("mods")).unwrap();
        std::fs::create_dir_all(src.join("shaderpacks")).unwrap();
        std::fs::create_dir_all(src.join("config")).unwrap();
        std::fs::create_dir_all(src.join("saves").join("MeuMundo")).unwrap();
        std::fs::write(src.join("mods").join("create.jar"), b"mod-a").unwrap();
        std::fs::write(src.join("mods").join("sodium.jar"), b"mod-b").unwrap();
        std::fs::write(src.join("shaderpacks").join("Complementary.zip"), b"sh").unwrap();
        std::fs::write(src.join("config").join("create.toml"), b"ok=true").unwrap();
        std::fs::write(src.join("saves").join("MeuMundo").join("level.dat"), b"world").unwrap();
        std::fs::write(src.join("saves").join("MeuMundo").join("session.lock"), b"lock").unwrap();

        let prism_insts = tmp.join("prism_instances");
        let (folder, copied, created) = provision_prism_instance(
            &prism_insts,
            &src,
            "Isabel's Aeroscapes",
            "1.21.1",
            "neoforge",
            Some("21.1.230"),
            10240,
            &|_| {},
        )
        .unwrap();
        assert!(created);
        assert!(copied >= 5);
        let inst = prism_insts.join(&folder);
        assert!(inst.join(".minecraft/mods/create.jar").is_file());
        assert!(inst.join(".minecraft/shaderpacks/Complementary.zip").is_file());
        assert!(inst.join(".minecraft/config/create.toml").is_file());
        assert!(inst.join(".minecraft/saves/MeuMundo/level.dat").is_file());
        assert!(!inst.join(".minecraft/saves/MeuMundo/session.lock").exists());

        let mmc: Value = serde_json::from_str(&std::fs::read_to_string(inst.join("mmc-pack.json")).unwrap()).unwrap();
        let comps = mmc["components"].as_array().unwrap();
        assert!(comps.iter().any(|c| c["uid"] == "net.minecraft" && c["version"] == "1.21.1"));
        assert!(comps.iter().any(|c| c["uid"] == "net.neoforged" && c["version"] == "21.1.230"));

        let cfg = std::fs::read_to_string(inst.join("instance.cfg")).unwrap();
        assert!(cfg.contains("OverrideMemory=true"));
        assert!(cfg.contains("MaxMemAlloc=10240"));
        assert!(cfg.contains("name=Isabel's Aeroscapes"));

        // Re-sync removes deleted mods from Prism while preserving Prism world progress
        std::fs::remove_file(src.join("mods").join("sodium.jar")).unwrap();
        std::fs::write(inst.join(".minecraft/saves/MeuMundo/prism_progress.dat"), b"keep").unwrap();
        let (_, _, created2) = provision_prism_instance(
            &prism_insts,
            &src,
            "Isabel's Aeroscapes",
            "1.21.1",
            "neoforge",
            Some("21.1.230"),
            10240,
            &|_| {},
        )
        .unwrap();
        assert!(!created2);
        assert!(!inst.join(".minecraft/mods/sodium.jar").exists());
        assert!(inst.join(".minecraft/saves/MeuMundo/prism_progress.dat").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_curseforge_from_overwolf_registry_json() {
        let tmp = std::env::temp_dir().join(format!("pp-cf-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let pack_a = tmp.join("custom_drive").join("Reclamation");
        let pack_b = tmp.join("custom_drive").join("NeoPack");
        std::fs::create_dir_all(pack_a.join("mods")).unwrap();
        std::fs::create_dir_all(pack_b.join("mods")).unwrap();
        let reg_path = tmp.join("MinecraftGameInstance.json");
        let reg = json!([
            {
                "name": "Reclamation",
                "installPath": format!("{}\\", pack_a.to_string_lossy()),
                "gameVersion": "1.20.1",
                "baseModLoader": {"name": "forge-47.4.0", "forgeVersion": "47.4.0"}
            },
            {
                "name": "NeoPack",
                "installPath": pack_b.to_string_lossy(),
                "gameVersion": "1.21.1",
                "baseModLoader": {"name": "neoforge-21.1.72", "forgeVersion": null}
            }
        ]);
        std::fs::write(&reg_path, serde_json::to_string_pretty(&reg).unwrap()).unwrap();

        let found = detect_curseforge_from_registry(&reg_path);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].loader, "forge");
        assert_eq!(found[0].loader_version.as_deref(), Some("47.4.0"));
        assert_eq!(found[1].loader, "neoforge");
        assert_eq!(found[1].loader_version.as_deref(), Some("21.1.72"));

        // Registry cleanup removes only the deleted pack
        assert!(remove_curseforge_registry_entry(&reg_path, &pack_a));
        let remaining = detect_curseforge_from_registry(&reg_path);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].loader, "neoforge");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn surveys_and_deletes_isolated_modpacks_safely() {
        let tmp = std::env::temp_dir().join(format!("pp-del-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        // Official isolated pack + shared .minecraft
        let mc_dir = tmp.join("official");
        let pack_dir = mc_dir.join("modbot-profiles").join("1.21.1-oldpack");
        std::fs::create_dir_all(pack_dir.join("mods")).unwrap();
        std::fs::create_dir_all(pack_dir.join("saves").join("Sobrevivencia")).unwrap();
        std::fs::write(pack_dir.join("mods").join("demo.jar"), vec![0u8; 4096]).unwrap();
        let lp = json!({
            "profiles": {
                "pack-1": {
                    "name": "Old Pack",
                    "lastVersionId": "fabric-loader-0.16.0-1.21.1",
                    "gameDir": pack_dir.to_string_lossy(),
                }
            }
        });
        std::fs::write(mc_dir.join("launcher_profiles.json"), serde_json::to_string_pretty(&lp).unwrap()).unwrap();
        let env = Env::Official { mc_dir: mc_dir.clone() };

        // Must refuse deleting root .minecraft
        let root_survey = survey_delete_modpack(&env, &mc_dir);
        assert!(!root_survey.can_delete);
        assert!(delete_modpack(&env, &mc_dir, true).is_err());

        // Survey isolated pack reports worlds + size and leaves files intact
        let s_res = delete_modpack(&env, &pack_dir, false).unwrap();
        assert_eq!(s_res["confirmed"], false);
        assert_eq!(s_res["worlds"], json!(["Sobrevivencia"]));
        assert!(pack_dir.is_dir());

        // Confirmed delete removes folder AND cleans launcher_profiles.json
        let d_res = delete_modpack(&env, &pack_dir, true).unwrap();
        assert_eq!(d_res["success"], true);
        assert!(!pack_dir.exists());
        let lp_after: Value = serde_json::from_str(&std::fs::read_to_string(mc_dir.join("launcher_profiles.json")).unwrap()).unwrap();
        assert!(lp_after["profiles"].as_object().unwrap().is_empty());

        // Prism instance deletes the whole instance folder (not just .minecraft)
        let prism_inst = tmp.join("prism").join("instances").join("my-prism-pack");
        let prism_gd = prism_inst.join(".minecraft");
        std::fs::create_dir_all(prism_gd.join("mods")).unwrap();
        std::fs::write(prism_inst.join("instance.cfg"), "[General]\nname=My Prism Pack\n").unwrap();
        let p_res = delete_modpack(&env, &prism_gd, true).unwrap();
        assert_eq!(p_res["success"], true);
        assert!(!prism_inst.exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn refuses_to_delete_folders_that_are_not_modpacks() {
        let tmp = std::env::temp_dir().join(format!("pp-del-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mc_dir = tmp.join("official");
        let profiles = mc_dir.join(MANAGED_DIRNAME);
        let pack = profiles.join("my-pack");
        std::fs::create_dir_all(pack.join("mods")).unwrap();
        std::fs::write(pack.join("mods").join("a.jar"), b"jar").unwrap();
        std::fs::write(mc_dir.join("launcher_profiles.json"), r#"{"profiles":{}}"#).unwrap();
        let env = Env::Official { mc_dir: mc_dir.clone() };

        // A personal folder outside every launcher, with no Minecraft files in it.
        let docs = tmp.join("Documentos");
        std::fs::create_dir_all(docs.join("Trabalho")).unwrap();
        std::fs::write(docs.join("Trabalho").join("tese.docx"), b"importante").unwrap();
        assert!(!survey_delete_modpack(&env, &docs).can_delete);
        assert!(delete_modpack(&env, &docs, true).is_err());
        assert!(docs.join("Trabalho").join("tese.docx").is_file());

        // `..` can't climb out of a modpack, and a folder holding the launcher's folders is refused.
        assert!(delete_modpack(&env, &pack.join("..").join("..").join(".."), true).is_err());
        assert!(delete_modpack(&env, &tmp, true).is_err());
        // The launcher's modpack folder itself, and a folder inside a modpack, aren't modpacks.
        assert!(delete_modpack(&env, &profiles, true).is_err());
        assert!(delete_modpack(&env, &pack.join("mods"), true).is_err());
        assert!(pack.join("mods").join("a.jar").is_file());
        assert!(docs.is_dir());

        // The person's real folders are refused (survey only: nothing outside the temp folder is deleted).
        let real = [dirs::home_dir(), dirs::document_dir(), dirs::download_dir(), dirs::desktop_dir(), dirs::data_dir()];
        for d in real.into_iter().flatten().filter(|d| d.is_dir()) {
            let s = survey_delete_modpack(&env, &d);
            assert!(!s.can_delete, "{d:?} must never be deletable");
        }

        // A game folder picked by hand outside the launchers (mods + options.txt) still works.
        let manual = tmp.join("Jogos").join("PackManual");
        std::fs::create_dir_all(manual.join("mods")).unwrap();
        std::fs::write(manual.join("options.txt"), "fov:0.5\n").unwrap();
        assert_eq!(delete_modpack(&env, &manual, true).unwrap()["success"], true);
        assert!(!manual.exists());
        // So does the real modpack inside the launcher's folder.
        assert_eq!(delete_modpack(&env, &pack, true).unwrap()["success"], true);
        assert!(!pack.exists());
        assert!(docs.join("Trabalho").join("tese.docx").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn preserves_exact_neoforge_version_and_repairs_ffapi_custom_payload_crash() {
        assert!(is_neoforge_ffapi_broken("21.1.268"));
        assert!(is_neoforge_ffapi_broken("21.1.262"));
        assert!(!is_neoforge_ffapi_broken("21.1.261"));
        assert!(!is_neoforge_ffapi_broken("21.1.234"));
        assert!(!is_neoforge_ffapi_broken("21.1.230"));

        let tmp = std::env::temp_dir().join(format!("pp-nf-ffapi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let instances = tmp.join("instances");
        std::fs::create_dir_all(&instances).unwrap();

        // Pre-existing broken Prism instance at NeoForge 21.1.268 with FFAPI custom_payload crash in latest.log
        let broken_inst = instances.join("broken-pack-1.21.1");
        let broken_gd = broken_inst.join(".minecraft");
        std::fs::create_dir_all(broken_gd.join("mods")).unwrap();
        std::fs::create_dir_all(broken_gd.join("logs")).unwrap();
        std::fs::write(broken_inst.join("instance.cfg"), "[General]\nname=Broken Pack\n").unwrap();
        std::fs::write(
            broken_inst.join("mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"1.21.1","important":true},{"uid":"net.neoforged","version":"21.1.268","cachedVersion":"21.1.268"}],"formatVersion":1}"#,
        )
        .unwrap();
        // Simulate latest.log with the real crash followed by 130 lines of shutdown logs
        let mut log = String::from("Booting\nCaused by: java.lang.RuntimeException: Failed encoding custom payload fabric:accepted_attachments_v1: java.lang.UnsupportedOperationException\n\tat org.sinytra.fabric.networking_api.NeoNetworkRegistrar.lambda$static$0(NeoNetworkRegistrar.java:27)\n");
        for i in 0..130 {
            log.push_str(&format!("[Server thread/INFO]: Saving chunk {i}\n"));
        }
        std::fs::write(broken_gd.join("logs").join("latest.log"), &log).unwrap();

        // 1. read_crash_report must still extract lastErrorExcerpt even after 130 shutdown lines!
        let report = read_crash_report(&broken_gd.to_string_lossy());
        assert!(
            report["lastErrorExcerpt"]
                .as_str()
                .unwrap_or("")
                .contains("fabric:accepted_attachments_v1"),
            "lastErrorExcerpt must surface the root exception even after shutdown logs"
        );

        // 2. prism_loader_instance with pinned loader_version MUST use 21.1.234 (never steal 21.1.268!)
        let created = prism_loader_instance(&instances, "1.21.1", "neoforge", "Pinned Pack", Some("21.1.234"));
        assert_eq!(created["success"], true);
        assert_eq!(created["loaderVersion"], "21.1.234");

        // 3. repair_neoforge_ffapi_compat automatically downgrades broken-pack from 21.1.268 -> 21.1.234
        let env = Env::Prism { data_dir: tmp.clone(), instances_dir: instances.clone() };
        let fixed = repair_neoforge_ffapi_compat(&env, &broken_gd, Some("neoforge"), Some("21.1.268"), &|_| {}).unwrap();
        assert_eq!(fixed, Some(("21.1.268".into(), "21.1.234".into())));
        let mmc_after: Value = serde_json::from_str(&std::fs::read_to_string(broken_inst.join("mmc-pack.json")).unwrap()).unwrap();
        let nf = mmc_after["components"].as_array().unwrap().iter().find(|c| c["uid"] == "net.neoforged").unwrap();
        assert_eq!(nf["version"], "21.1.234");
        assert!(nf.get("cachedVersion").is_none());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
