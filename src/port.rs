//! Port an existing modpack to a newer Minecraft version, worlds included.
//!
//! The pack is a game folder (a launcher profile's gameDir, a Prism or CurseForge instance)
//! with `mods/` and usually `saves/`. Each mod is recognised on Modrinth by its file's SHA-1
//! (`POST /v2/version_files`), and Modrinth's bulk update lookup (`POST /v2/version_files/update`
//! with the target loader and game version) gives each one's newest build for the new version.
//! Nothing in the original folder is changed: the ported pack gets its own new profile, the mods
//! are downloaded fresh, and the worlds, settings and packs are copied.

use crate::http;
use crate::minecraft::{self, Env};
use crate::modrinth::{API, PACK_HOSTS};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

const LOADERS: [&str; 4] = ["fabric", "forge", "neoforge", "quilt"];
/// Folders with the pack's settings; copied when copy_config is on.
const CONFIG_DIRS: [&str; 2] = ["config", "defaultconfigs"];
/// Files Minecraft keeps locked while a world is open, and never needed in a copy.
const SKIP_FILES: [&str; 1] = ["session.lock"];

pub struct Source {
    pub game_dir: PathBuf,
    pub name: String,
    pub loader: Option<String>,
    pub mc: Option<String>,
}

struct ModFile {
    file: String,
    sha1: String,
}

struct Plan {
    source: Source,
    loader: String,
    target_mc: String,
    mods: Vec<ModFile>,
    disabled: Vec<String>,
    /// sha1 → the installed version (when Modrinth knows the file)
    current: HashMap<String, Value>,
    /// sha1 → the newest version for the target
    target: HashMap<String, Value>,
    titles: HashMap<String, String>,
}

fn lower(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches(['/', '\\']).replace('\\', "/").to_lowercase()
}

fn sha1_file(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut h = sha1_smol::Sha1::new();
    h.update(&bytes);
    Some(h.digest().to_string())
}

fn post_json(url: &str, body: Value) -> Result<Value, String> {
    http::agent(120)
        .post(url)
        .set("Content-Type", "application/json")
        .send_json(body)
        .map_err(|e| format!("Modrinth answered: {}", http::from_ureq(e)))?
        .into_json()
        .map_err(|e| format!("Modrinth's answer wasn't JSON: {e}"))
}

/// Work out where the pack's game folder is and what it runs (loader and version), from the
/// launcher's own records when it's one of the person's profiles.
pub fn resolve_source(env: &Env, raw: &str) -> Result<Source, String> {
    resolve_source_flex(env, raw, true)
}

/// Like `resolve_source`, but when `require_mods` is false (e.g. sharing a world),
/// a folder with `saves/` and no `mods/` (like vanilla Minecraft) is also accepted.
pub fn resolve_source_flex(env: &Env, raw: &str, require_mods: bool) -> Result<Source, String> {
    let given = PathBuf::from(raw.trim());
    if raw.trim().is_empty() || !given.is_absolute() {
        return Err("source_dir must be the absolute game folder of the pack (a profile's gameDir from the setup note, or a folder the user gave).".into());
    }
    if !given.is_dir() {
        return Err(format!("The folder {} doesn't exist.", given.display()));
    }
    let mut name = given.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "Modpack".into());
    let mut loader = None;
    let mut mc = None;
    // A Prism instance folder: its game files live in .minecraft (or minecraft).
    let mut game_dir = given.clone();
    if given.join("mmc-pack.json").exists() {
        let dot = given.join(".minecraft");
        game_dir = if !dot.exists() && given.join("minecraft").exists() { given.join("minecraft") } else { dot };
        if let Ok(pack) = std::fs::read_to_string(given.join("mmc-pack.json")).map(|t| serde_json::from_str::<Value>(&t).unwrap_or(Value::Null)) {
            for c in pack["components"].as_array().cloned().unwrap_or_default() {
                let v = c["version"].as_str().map(|s| s.to_string());
                match c["uid"].as_str().unwrap_or("") {
                    "net.minecraft" => mc = v,
                    "net.fabricmc.fabric-loader" => loader = Some("fabric".to_string()),
                    "net.minecraftforge" => loader = Some("forge".to_string()),
                    "net.neoforged" => loader = Some("neoforge".to_string()),
                    "org.quiltmc.quilt-loader" => loader = Some("quilt".to_string()),
                    _ => {}
                }
            }
        }
        if let Some(n) = std::fs::read_to_string(given.join("instance.cfg")).ok().and_then(|c| c.lines().find_map(|l| l.strip_prefix("name=").map(|v| v.trim().to_string()))) {
            name = n;
        }
    } else if !given.join("mods").is_dir() && given.join(".minecraft").join("mods").is_dir() {
        game_dir = given.join(".minecraft");
    } else if !require_mods && !given.join("saves").is_dir() && given.join(".minecraft").join("saves").is_dir() {
        game_dir = given.join(".minecraft");
    }
    if require_mods && !game_dir.join("mods").is_dir() {
        return Err(format!("There's no mods folder in {}. Point at the pack's game folder (the one with mods and saves).", game_dir.display()));
    }
    if !require_mods && !game_dir.join("saves").is_dir() && !game_dir.join("mods").is_dir() {
        return Err(format!("There's no saves folder in {}. Point at the Minecraft or modpack folder (the one with saves).", game_dir.display()));
    }
    // CurseForge app instances describe themselves in minecraftinstance.json.
    if let Ok(t) = std::fs::read_to_string(game_dir.join("minecraftinstance.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&t) {
            if mc.is_none() {
                mc = v["gameVersion"].as_str().map(|s| s.to_string());
            }
            if loader.is_none() {
                let base = v["baseModLoader"]["name"].as_str().unwrap_or("").to_lowercase();
                loader = LOADERS.iter().find(|l| base.starts_with(&format!("{l}-"))).map(|l| l.to_string());
            }
            if let Some(n) = v["name"].as_str().filter(|n| !n.is_empty()) {
                name = n.to_string();
            }
        }
    }
    // One of the person's launcher profiles?
    let det = minecraft::detect_profiles(env);
    let target = lower(&game_dir);
    let official_root = match env {
        Env::Official { mc_dir } => Some(lower(mc_dir)),
        _ => None,
    };
    let matches: Vec<_> = det
        .profiles
        .iter()
        .filter(|p| match &p.game_dir {
            Some(g) => lower(Path::new(g)) == target,
            None => official_root.as_deref() == Some(target.as_str()),
        })
        .collect();
    if matches.len() == 1 {
        let p = matches[0];
        loader = loader.or(Some(p.loader.clone()));
        mc = mc.or(p.mc_version.clone());
        if let Some(d) = p.display_name.clone().filter(|d| !d.is_empty()) {
            name = d;
        }
    }
    Ok(Source { game_dir, name, loader, mc })
}

fn list_mods(game_dir: &Path) -> (Vec<ModFile>, Vec<String>) {
    let mut mods = vec![];
    let mut disabled = vec![];
    let mut entries: Vec<PathBuf> = std::fs::read_dir(game_dir.join("mods")).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()).unwrap_or_default();
    entries.sort();
    for p in entries {
        let file = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let l = file.to_lowercase();
        if l.ends_with(".jar") {
            if let Some(sha1) = sha1_file(&p) {
                mods.push(ModFile { file, sha1 });
            }
        } else if l.ends_with(".jar.disabled") {
            disabled.push(file);
        }
    }
    (mods, disabled)
}

fn most_common<'a>(counts: &BTreeMap<String, usize>, prefer: &[&'a str]) -> Option<String> {
    let best = counts.values().max().copied()?;
    for p in prefer {
        if counts.get(*p) == Some(&best) {
            return Some(p.to_string());
        }
    }
    counts.iter().filter(|(_, n)| **n == best).map(|(k, _)| k.clone()).last()
}

fn build_plan(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Plan, String> {
    let source = resolve_source(env, args["source_dir"].as_str().unwrap_or(""))?;
    let target_mc = args["mc_version"].as_str().unwrap_or("").trim().to_string();
    if target_mc.is_empty() {
        return Err("mc_version (the new Minecraft version) is required.".into());
    }
    progress(format!("Reconhecendo os mods de {}…", source.name));
    let (mods, disabled) = list_mods(&source.game_dir);
    if mods.is_empty() {
        return Err("That pack's mods folder has no .jar files, so there's nothing to port.".into());
    }
    let hashes: Vec<String> = mods.iter().map(|m| m.sha1.clone()).collect();
    let mut current: HashMap<String, Value> = HashMap::new();
    for chunk in hashes.chunks(200) {
        let v = post_json(&format!("{API}/version_files"), json!({"hashes": chunk, "algorithm": "sha1"}))?;
        if let Some(o) = v.as_object() {
            for (k, ver) in o {
                current.insert(k.to_lowercase(), ver.clone());
            }
        }
    }
    // The loader and version the pack runs now: from the launcher, else from the mods themselves.
    let mut loader_counts = BTreeMap::new();
    let mut mc_counts = BTreeMap::new();
    for ver in current.values() {
        for l in ver["loaders"].as_array().cloned().unwrap_or_default() {
            if let Some(l) = l.as_str().filter(|l| LOADERS.contains(l)) {
                *loader_counts.entry(l.to_string()).or_insert(0usize) += 1;
            }
        }
        for g in ver["game_versions"].as_array().cloned().unwrap_or_default() {
            if let Some(g) = g.as_str() {
                *mc_counts.entry(g.to_string()).or_insert(0usize) += 1;
            }
        }
    }
    let mut source = source;
    if source.loader.is_none() {
        source.loader = most_common(&loader_counts, &["neoforge", "forge", "fabric", "quilt"]);
    }
    if source.mc.is_none() {
        source.mc = most_common(&mc_counts, &[]);
    }
    let loader = match args["loader"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        Some(l) => l.to_lowercase(),
        None => match source.loader.as_deref() {
            Some("quilt") | None => "fabric".to_string(),
            Some(l) => l.to_string(),
        },
    };
    progress(format!("Procurando versões para o Minecraft {target_mc}…"));
    let known: Vec<String> = hashes.iter().filter(|h| current.contains_key(*h)).cloned().collect();
    let mut target: HashMap<String, Value> = HashMap::new();
    for chunk in known.chunks(200) {
        let v = post_json(&format!("{API}/version_files/update"), json!({"hashes": chunk, "algorithm": "sha1", "loaders": [loader], "game_versions": [target_mc]}))?;
        if let Some(o) = v.as_object() {
            for (k, ver) in o {
                if ver["game_versions"].as_array().map(|a| a.iter().any(|g| g.as_str() == Some(target_mc.as_str()))).unwrap_or(false) {
                    target.insert(k.to_lowercase(), ver.clone());
                }
            }
        }
    }
    // The bulk lookup gives the newest build even when it's a beta; prefer a stable release.
    let unstable: Vec<(String, String)> = target
        .iter()
        .filter(|(_, v)| v["version_type"].as_str().unwrap_or("release") != "release")
        .filter_map(|(h, v)| v["project_id"].as_str().map(|p| (h.clone(), p.to_string())))
        .collect();
    for (hash, pid) in unstable {
        let url = format!(
            "{API}/project/{}/version?loaders={}&game_versions={}",
            http::url_encode(&pid),
            http::url_encode(&format!("[\"{loader}\"]")),
            http::url_encode(&format!("[\"{target_mc}\"]"))
        );
        if let Ok(list) = http::get_json(&url) {
            if let Some(stable) = list.as_array().and_then(|a| a.iter().find(|v| v["version_type"].as_str() == Some("release")).cloned()) {
                target.insert(hash, stable);
            }
        }
    }
    // Project names for the report.
    let ids: Vec<String> = current.values().filter_map(|v| v["project_id"].as_str().map(|s| s.to_string())).collect::<HashSet<_>>().into_iter().collect();
    let mut titles = HashMap::new();
    for chunk in ids.chunks(100) {
        let list = serde_json::to_string(chunk).unwrap_or_default();
        if let Ok(v) = http::get_json(&format!("{API}/projects?ids={}", http::url_encode(&list))) {
            for p in v.as_array().cloned().unwrap_or_default() {
                if let (Some(id), Some(t)) = (p["id"].as_str(), p["title"].as_str()) {
                    titles.insert(id.to_string(), t.to_string());
                }
            }
        }
    }
    Ok(Plan { source, loader, target_mc, mods, disabled, current, target, titles })
}

impl Plan {
    fn title_of(&self, m: &ModFile) -> String {
        self.current.get(&m.sha1).and_then(|v| v["project_id"].as_str()).and_then(|id| self.titles.get(id)).cloned().unwrap_or_else(|| m.file.clone())
    }
    fn project_of(&self, m: &ModFile) -> Option<String> {
        self.current.get(&m.sha1).and_then(|v| v["project_id"].as_str()).map(|s| s.to_string())
    }
}

fn dir_size(p: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(e.path());
            } else if ft.is_file() {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

fn worlds_in(game_dir: &Path) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = std::fs::read_dir(game_dir.join("saves"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("level.dat").exists())
        .map(|e| (e.file_name().to_string_lossy().to_string(), dir_size(&e.path())))
        .collect();
    out.sort();
    out
}

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|rd| rd.flatten().count()).unwrap_or(0)
}

/// Quick look for the app's port page (local only): the pack's name, loader, version,
/// how many mods it has and its worlds with sizes.
pub fn local_info(env: &Env, dir: &str, require_mods: bool) -> Result<(Source, usize, Vec<(String, u64)>), String> {
    let mut source = resolve_source_flex(env, dir, require_mods)?;
    let mods = list_mods_count(&source.game_dir);
    if source.loader.is_none() {
        let names: Vec<String> = std::fs::read_dir(source.game_dir.join("mods")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        source.loader = crate::share::guess_loader(&names);
    }
    let worlds = worlds_in(&source.game_dir);
    Ok((source, mods, worlds))
}

fn list_mods_count(game_dir: &Path) -> usize {
    std::fs::read_dir(game_dir.join("mods")).map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().ends_with(".jar")).count()).unwrap_or(0)
}

/// What a port would do, without changing anything.
pub fn survey(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    let plan = build_plan(env, args, progress)?;
    let mut will_port = vec![];
    let mut no_build = vec![];
    let mut unknown = vec![];
    for m in &plan.mods {
        let title = plan.title_of(m);
        if plan.target.contains_key(&m.sha1) {
            will_port.push(title);
        } else if plan.current.contains_key(&m.sha1) {
            no_build.push(json!({"title": title, "file": m.file, "projectId": plan.project_of(m)}));
        } else {
            unknown.push(m.file.clone());
        }
    }
    let worlds: Vec<Value> = worlds_in(&plan.source.game_dir).into_iter().map(|(n, b)| json!({"name": n, "sizeMb": (b as f64 / 1048576.0 * 10.0).round() / 10.0})).collect();
    let gd = &plan.source.game_dir;
    let mut notes = vec![
        "Nothing in the original pack is changed: the port is a new profile with fresh mods, and the worlds are COPIED.".to_string(),
        "Minecraft upgrades a copied world the first time it's opened in the new version. Blocks and items from mods that weren't ported disappear from that copy.".to_string(),
    ];
    if let Some(from) = &plan.source.mc {
        if version_lt(&plan.target_mc, from) {
            notes.push(format!("The target {} is OLDER than the pack's {from}. Worlds can't be opened in an older Minecraft; port worlds only to newer versions.", plan.target_mc));
        }
    }
    if plan.source.loader.as_deref() == Some("quilt") && args["loader"].as_str().unwrap_or("").is_empty() {
        notes.push("The pack runs on Quilt; the port uses Fabric (most Quilt packs are Fabric mods).".into());
    }
    Ok(json!({
        "survey": true,
        "source": {"name": plan.source.name, "gameDir": gd.to_string_lossy(), "loader": plan.source.loader, "mcVersion": plan.source.mc},
        "target": {"mcVersion": plan.target_mc, "loader": plan.loader},
        "modsTotal": plan.mods.len(),
        "willPortCount": will_port.len(),
        "willPort": will_port,
        "noBuildForTarget": no_build,
        "notOnModrinth": unknown,
        "disabledFiles": plan.disabled,
        "worlds": worlds,
        "alsoCopied": {
            "config": CONFIG_DIRS.iter().any(|d| gd.join(d).is_dir()),
            "options": gd.join("options.txt").exists(),
            "resourcepacks": count_files(&gd.join("resourcepacks")),
            "shaderpacks": count_files(&gd.join("shaderpacks")),
        },
        "notes": notes,
        "nextStep": "Tell the user what ports and what doesn't (offer Modrinth replacements for mods with no build), ask which worlds to bring, and only call port_modpack with confirmed:true after they agree.",
    }))
}

/// "1.20.1" < "1.21" and so on; also works for the newer "26.1" style numbers.
fn version_lt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u32> { s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)).collect() };
    let (mut x, mut y) = (parse(a), parse(b));
    if x.first() == Some(&1) && y.first() != Some(&1) {
        return true;
    }
    if y.first() == Some(&1) && x.first() != Some(&1) {
        return false;
    }
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x < y
}

/// Copy a folder tree, never overwriting, skipping links and lock files. Returns bytes copied.
fn copy_tree(from: &Path, to: &Path) -> Result<u64, String> {
    let mut total = 0;
    std::fs::create_dir_all(to).map_err(|e| format!("Could not create {}: {e}", to.display()))?;
    for e in std::fs::read_dir(from).map_err(|e| format!("Could not read {}: {e}", from.display()))?.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name();
        let dest = to.join(&name);
        if ft.is_dir() {
            total += copy_tree(&e.path(), &dest)?;
        } else if ft.is_file() {
            if SKIP_FILES.contains(&name.to_string_lossy().as_ref()) || dest.exists() {
                continue;
            }
            total += std::fs::copy(e.path(), &dest).map_err(|err| format!("Could not copy {}: {err}", e.path().display()))?;
        }
    }
    Ok(total)
}

fn primary_file(ver: &Value) -> Option<(String, String, String)> {
    let files = ver["files"].as_array()?;
    let f = files.iter().find(|f| f["primary"].as_bool() == Some(true)).or_else(|| files.first())?;
    let url = f["url"].as_str()?.to_string();
    let host = http::host_of(&url).unwrap_or_default();
    if !PACK_HOSTS.contains(&host.as_str()) {
        return None;
    }
    let name = f["filename"].as_str()?.rsplit(['/', '\\']).next()?.to_string();
    if !minecraft::safe_basename(&name) || !name.to_lowercase().ends_with(".jar") {
        return None;
    }
    Some((url, name, f["hashes"]["sha1"].as_str().unwrap_or("").to_lowercase()))
}

fn download_checked(ver: &Value, mods_dir: &Path) -> Result<String, String> {
    let (url, name, sha1) = primary_file(ver).ok_or("no safe .jar file in that version")?;
    let dest = mods_dir.join(&name);
    if dest.exists() {
        return Ok(name);
    }
    http::download_to(&url, &dest)?;
    if !sha1.is_empty() && sha1_file(&dest).as_deref() != Some(sha1.as_str()) {
        let _ = std::fs::remove_file(&dest);
        return Err("the download didn't match Modrinth's checksum".into());
    }
    Ok(name)
}

/// Do the port: new profile, updated mods (plus new required dependencies), copied settings,
/// packs and worlds, and a short report file in the new game folder.
pub fn port(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    if args["confirmed"].as_bool() != Some(true) {
        return survey(env, args, progress);
    }
    let plan = build_plan(env, args, progress)?;
    let pack_name = args["pack_name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| format!("{} {}", plan.source.name, plan.target_mc));
    progress(format!("Criando o perfil \"{pack_name}\"…"));
    let profile = minecraft::create_pack_profile(env, &plan.target_mc, &plan.loader, &pack_name);
    if profile["success"].as_bool() != Some(true) {
        return Err(profile["error"].as_str().unwrap_or("Could not create the new profile.").to_string());
    }
    let game_dir = PathBuf::from(profile["gameDir"].as_str().unwrap_or(""));
    let mods_dir = PathBuf::from(profile["modsDir"].as_str().unwrap_or(""));
    if lower(&game_dir) == lower(&plan.source.game_dir) {
        return Err("The new profile would share the original pack's folder. Pick another pack_name.".into());
    }
    if minecraft::list_files(&mods_dir.to_string_lossy(), ".jar").1.len() > 0 && profile["alreadyExisted"].as_bool() == Some(true) {
        return Err(format!("A profile named \"{pack_name}\" already has mods. Use another pack_name so nothing gets mixed."));
    }
    // Mods
    let mut ported = vec![];
    let mut failed = vec![];
    let mut have: HashSet<String> = HashSet::new();
    let total = plan.target.len();
    let mut n = 0;
    for m in &plan.mods {
        let Some(ver) = plan.target.get(&m.sha1) else { continue };
        n += 1;
        let title = plan.title_of(m);
        progress(format!("Baixando mods ({n}/{total}): {title}"));
        match download_checked(ver, &mods_dir) {
            Ok(_) => {
                ported.push(title);
                if let Some(p) = ver["project_id"].as_str() {
                    have.insert(p.to_string());
                }
            }
            Err(e) => failed.push(format!("{title}: {e}")),
        }
    }
    // New versions sometimes need libraries the old pack didn't have.
    let mut added_deps = vec![];
    let mut missing_deps = vec![];
    let required: HashSet<String> = plan
        .target
        .values()
        .flat_map(|v| v["dependencies"].as_array().cloned().unwrap_or_default())
        .filter(|d| d["dependency_type"].as_str() == Some("required"))
        .filter_map(|d| d["project_id"].as_str().map(|s| s.to_string()))
        .filter(|p| !have.contains(p))
        .collect();
    for pid in required {
        let url = format!(
            "{API}/project/{}/version?loaders={}&game_versions={}",
            http::url_encode(&pid),
            http::url_encode(&format!("[\"{}\"]", plan.loader)),
            http::url_encode(&format!("[\"{}\"]", plan.target_mc))
        );
        let ver = http::get_json(&url).ok().and_then(|v| v.as_array().and_then(|a| a.first().cloned()));
        let label = http::get_json(&format!("{API}/project/{}", http::url_encode(&pid))).ok().and_then(|p| p["title"].as_str().map(|s| s.to_string())).unwrap_or(pid.clone());
        match ver.map(|v| download_checked(&v, &mods_dir)) {
            Some(Ok(_)) => added_deps.push(label),
            Some(Err(e)) => missing_deps.push(format!("{label}: {e}")),
            None => missing_deps.push(format!("{label}: no build for {} {}", plan.loader, plan.target_mc)),
        }
    }
    let not_ported: Vec<String> = plan.mods.iter().filter(|m| !plan.target.contains_key(&m.sha1)).map(|m| plan.title_of(m)).collect();
    // Settings, packs, worlds
    let src = &plan.source.game_dir;
    let mut copied = vec![];
    if args["copy_config"].as_bool() != Some(false) {
        for d in CONFIG_DIRS {
            if src.join(d).is_dir() {
                progress("Copiando as configurações…".into());
                copy_tree(&src.join(d), &game_dir.join(d))?;
                copied.push(d.to_string());
            }
        }
    }
    if src.join("options.txt").exists() && !game_dir.join("options.txt").exists() {
        let _ = std::fs::copy(src.join("options.txt"), game_dir.join("options.txt"));
        copied.push("options.txt".into());
    }
    for d in ["resourcepacks", "shaderpacks"] {
        if count_files(&src.join(d)) > 0 {
            copy_tree(&src.join(d), &game_dir.join(d))?;
            copied.push(d.to_string());
        }
    }
    let all_worlds = worlds_in(src);
    let wanted: Vec<String> = match &args["worlds"] {
        Value::Array(a) => a.iter().filter_map(|w| w.as_str().map(|s| s.to_string())).collect(),
        Value::String(s) if s.eq_ignore_ascii_case("none") => vec![],
        _ => all_worlds.iter().map(|w| w.0.clone()).collect(),
    };
    let mut worlds_copied = vec![];
    let mut worlds_missing = vec![];
    if !wanted.is_empty() && plan.source.mc.as_deref().map(|from| version_lt(&plan.target_mc, from)).unwrap_or(false) {
        return Err(format!("Minecraft {} is older than the pack's {}; worlds can only move to newer versions. Port without worlds (worlds: \"none\") or pick a newer version.", plan.target_mc, plan.source.mc.clone().unwrap_or_default()));
    }
    for w in &wanted {
        if !all_worlds.iter().any(|(n, _)| n == w) || !minecraft::safe_basename(w) {
            worlds_missing.push(w.clone());
            continue;
        }
        let mut dest_name = w.clone();
        let mut i = 2;
        while game_dir.join("saves").join(&dest_name).exists() {
            dest_name = format!("{w} ({i})");
            i += 1;
        }
        progress(format!("Copiando o mundo \"{w}\"…"));
        let bytes = copy_tree(&src.join("saves").join(w), &game_dir.join("saves").join(&dest_name))?;
        worlds_copied.push(json!({"name": dest_name, "sizeMb": (bytes as f64 / 1048576.0 * 10.0).round() / 10.0}));
    }
    // A plain report the player can open later.
    let mut report = format!(
        "Porte feito pelo Packpilot\n\nPack original: {} ({} {})\nPasta original: {}\nNovo perfil: {pack_name} ({} {})\n\nMods portados ({}):\n",
        plan.source.name,
        plan.source.loader.clone().unwrap_or_default(),
        plan.source.mc.clone().unwrap_or_default(),
        src.display(),
        plan.loader,
        plan.target_mc,
        ported.len()
    );
    for t in &ported {
        report.push_str(&format!("  - {t}\n"));
    }
    report.push_str(&format!("\nSem versão para {} ({}):\n", plan.target_mc, not_ported.len()));
    for t in &not_ported {
        report.push_str(&format!("  - {t}\n"));
    }
    if !added_deps.is_empty() {
        report.push_str(&format!("\nBibliotecas novas adicionadas: {}\n", added_deps.join(", ")));
    }
    report.push_str("\nOs mundos foram COPIADOS; os originais continuam intactos na pasta original.\n");
    let _ = std::fs::write(game_dir.join("porte-packpilot.txt"), report);
    Ok(json!({
        "success": true,
        "pack": pack_name,
        "launcher": profile["launcher"],
        "gameDir": game_dir.to_string_lossy(),
        "modsDir": mods_dir.to_string_lossy(),
        "loader": plan.loader,
        "mcVersion": plan.target_mc,
        "portedCount": ported.len(),
        "notPorted": not_ported,
        "downloadFailed": failed,
        "addedDependencies": added_deps,
        "missingDependencies": missing_deps,
        "copied": copied,
        "worldsCopied": worlds_copied,
        "worldsNotFound": worlds_missing,
        "nextStep": profile["nextStep"],
        "notes": [
            "The original pack and worlds are untouched.",
            "Each copied world is upgraded by Minecraft the first time it's opened in the new profile; tell the user to open it once and check it.",
            "For mods in notPorted, offer Modrinth replacements (search_modrinth with the new version and loader, download_mod into modsDir)."
        ],
    }))
}
