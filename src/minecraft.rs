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

pub fn detect_profiles(env: &Env) -> Detection {
    let mut det = match env {
        Env::Official { mc_dir } => detect_official(mc_dir),
        Env::Prism { instances_dir, .. } => detect_prism(instances_dir),
    };
    // Also discover Modrinth App, CurseForge App, and (if Official is primary) Prism instances automatically.
    let mut extra = Vec::new();
    if matches!(env, Env::Official { .. }) {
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
    let mr_dir = default_modrinth_profiles_dir();
    if mr_dir.is_dir() {
        extra.extend(detect_modrinth_app(&mr_dir));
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
        let ml_name = meta
            .as_ref()
            .and_then(|v| v["baseModLoader"]["name"].as_str())
            .unwrap_or("")
            .to_lowercase();
        let loader = if ml_name.contains("neoforge") {
            "neoforge"
        } else if ml_name.contains("forge") {
            "forge"
        } else if ml_name.contains("fabric") {
            "fabric"
        } else if ml_name.contains("quilt") {
            "quilt"
        } else {
            "forge"
        };
        let loader_version = meta
            .as_ref()
            .and_then(|v| v["baseModLoader"]["forgeVersion"].as_str())
            .map(|s| s.to_string());
        out.push(Profile {
            loader: loader.into(),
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
    Detection {
        profiles,
        shared_mods_dir: s(&shared_mods),
        shared_shaderpacks_dir: s(&shared_shaders),
        shared_resourcepacks_dir: s(&shared_rp),
    }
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
        let Some((l, lv)) = loader else { continue };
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
pub fn install_forge_or_neoforge(
    env: &Env,
    loader: &str,
    mc_version: &str,
    pack_name: Option<&str>,
    progress: &dyn Fn(String),
) -> Value {
    let mc_version = mc_version.trim();
    if mc_version.is_empty() {
        return json!({"success": false, "error": "mc_version is required."});
    }
    let pretty = if loader == "neoforge" { "NeoForge" } else { "Forge" };
    let label = pack_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{pretty} {mc_version}"));
    match env {
        Env::Prism { instances_dir, .. } => {
            progress(format!("Criando instância {pretty} {mc_version} no Prism…"));
            prism_loader_instance(instances_dir, mc_version, loader, &label)
        }
        Env::Official { mc_dir } => {
            if !mc_dir.join("launcher_profiles.json").exists() {
                return json!({"success": false, "error": "launcher_profiles.json not found. Open the Minecraft Launcher and launch vanilla once first."});
            }
            // Reuse if already installed in versions/
            let det = detect_official(mc_dir);
            if let Some(existing) = det.profiles.iter().find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version)) {
                return official_entry(mc_dir, &existing.profile_name, mc_version, &label, existing.loader_version.clone());
            }
            let Some(java) = find_java() else {
                return json!({"success": false, "error": format!("Could not find Java to run the {pretty} installer. Launch Minecraft once (it downloads Java automatically) or install Java 21, then try again.")});
            };
            progress(format!("Procurando a versão recomendada do {pretty} para {mc_version}…"));
            let loader_ver = match loader_release(loader, mc_version) {
                Ok(v) => v,
                Err(e) => return json!({"success": false, "error": e}),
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
            // Find the newly installed version directory
            let det2 = detect_official(mc_dir);
            let installed_ver = det2
                .profiles
                .iter()
                .find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version))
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

/// A separate profile (official launcher) or instance (Prism) for a ported pack, so the
/// person's original setup is never touched. Fabric, Forge and NeoForge are all set up
/// automatically.
pub fn create_pack_profile(env: &Env, mc_version: &str, loader: &str, pack_name: &str) -> Value {
    match loader {
        "fabric" => install_fabric(env, mc_version, Some(pack_name), None),
        "forge" | "neoforge" => install_forge_or_neoforge(env, loader, mc_version, Some(pack_name), &|_| {}),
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
    matching
        .iter()
        .rev()
        .find(|x| !x.contains("beta") && !x.contains("alpha"))
        .or_else(|| matching.last())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("NeoForge has no release for Minecraft {mc_version}."))
}

fn prism_loader_instance(instances: &Path, mc_version: &str, loader: &str, pack_name: &str) -> Value {
    let existing = detect_prism(instances).profiles.into_iter().find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version)).and_then(|p| p.loader_version);
    let loader_version = match existing {
        Some(v) => v,
        None => match loader_release(loader, mc_version) {
            Ok(v) => v,
            Err(e) => return json!({"success": false, "error": e}),
        },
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
    if !already {
        let uid = if loader == "forge" { "net.minecraftforge" } else { "net.neoforged" };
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
    }
    json!({
        "success": true, "launcher": "prism", "profileName": folder, "loaderVersion": loader_version,
        "gameDir": s(&gd), "modsDir": s(&gd.join("mods")), "shaderpacksDir": s(&gd.join("shaderpacks")),
        "resourcepacksDir": s(&gd.join("resourcepacks")), "isolated": true, "alreadyExisted": already,
        "nextStep": "The instance appears in Prism Launcher (restart Prism if it was open); Prism downloads the loader on the first start.",
    })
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

pub fn remove_files(dir: &str, filenames: &[String], ext: &str) -> Value {
    let mut removed = vec![];
    let mut not_found = vec![];
    let mut errors = vec![];
    for f in filenames {
        let lower = f.to_lowercase();
        if !safe_basename(f) || !(lower.ends_with(ext) || (ext == ".jar" && lower.ends_with(".jar.disabled"))) {
            errors.push(json!({"filename": f, "error": format!("not a plain {ext} file name")}));
            continue;
        }
        let p = Path::new(dir).join(f);
        if !p.exists() {
            not_found.push(f.clone());
            continue;
        }
        match std::fs::remove_file(&p) {
            Ok(_) => removed.push(f.clone()),
            Err(e) => errors.push(json!({"filename": f, "error": e.to_string()})),
        }
    }
    json!({"success": errors.is_empty(), "removed": removed, "notFound": not_found, "errors": errors})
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
    let src = Path::new(dir).join(filename);
    let dst = Path::new(dir).join(&new_name);
    if !src.is_file() {
        return Err("Arquivo do mod não encontrado.".into());
    }
    if dst.exists() {
        return Err(format!("Já existe um arquivo chamado \"{new_name}\" nessa pasta."));
    }
    std::fs::rename(&src, &dst).map_err(|e| format!("Não consegui renomear o mod: {e}"))?;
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
    let log = std::fs::read_to_string(gd.join("logs").join("latest.log")).ok().map(|t| {
        let lines: Vec<&str> = t.lines().collect();
        let start = lines.len().saturating_sub(80);
        lines[start..].join("\n")
    });
    json!({
        "gameDir": game_dir,
        "crashReport": crash,
        "latestLogTail": log,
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
