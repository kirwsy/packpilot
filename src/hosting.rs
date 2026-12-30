//! Hosting Minecraft servers from the app (a small "Crafty" inside Packpilot):
//! - creating a dedicated server folder from a profile, a `.mrpack`, a Modrinth modpack or from
//!   nothing (vanilla/Fabric/Forge/NeoForge), run directly with a managed Java or with Docker,
//! - starting, stopping and restarting it with a live console, player list, automatic restart
//!   after a crash and keeping the computer awake while it runs,
//! - editing `server.properties`, RAM, port and start-with-the-computer,
//! - the "play without a server" path (the e4mc mod: open a singleplayer world to friends),
//! - installing the Playit tunnel when the internet provider uses CGNAT.

pub mod backups;
pub mod metrics;
pub mod plugins;
pub mod players;
pub mod upgrade;
pub mod tuning;
pub mod sync;

use crate::{http, minecraft, modrinth, net, server, storage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Modrinth project of the "open your singleplayer world to friends over the internet" mod.
pub const LAN_MOD_PROJECT: &str = "e4mc";
/// Docker image used for Docker servers.
pub const DOCKER_IMAGE: &str = "itzg/minecraft-server";
/// Eclipse Temurin Java runtime downloads.
pub const ADOPTIUM_API: &str = "https://api.adoptium.net/v3/binary/latest";
/// Playit's official releases (installer for Windows and macOS).
pub const PLAYIT_RELEASES: &str = "https://api.github.com/repos/playit-cloud/playit-agent/releases/latest";
pub const PLAYIT_SITE: &str = "https://playit.gg";
pub const DEFAULT_PORT: u16 = 25565;
/// Settings file the app keeps inside each server folder.
pub const CFG_FILE: &str = "packpilot-server.json";
const LOG_CAP: usize = 3000;
/// A crash is only restarted automatically when the server had been up this long (a server
/// that dies right away would just crash again).
pub const MIN_UPTIME_FOR_RESTART: Duration = Duration::from_secs(60);
pub const MAX_AUTO_RESTARTS: u32 = 5;
/// How long a server gets to save the world after "stop" before it is closed by force.
pub const STOP_GRACE: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------------------------
// Server settings and the list of servers
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerCfg {
    pub name: String,
    #[serde(skip)]
    pub dir: PathBuf,
    /// "native" (Java straight on the computer) or "docker".
    pub mode: String,
    pub mc_version: String,
    pub loader: String,
    pub loader_version: String,
    pub ram_gb: u64,
    pub jvm_profile: String,
    pub port: u16,
    pub auto_restart: bool,
    pub autostart: bool,
    /// Ask the router (UPnP) to open the port each time the server starts.
    pub upnp: bool,
    /// The address friends use (a Playit address, a domain...), typed by the person.
    pub public_address: String,
    #[serde(default)]
    pub backup_interval_mins: u32,
    #[serde(default)]
    pub backup_on_stop: bool,
    #[serde(default = "backups::default_keep")]
    pub backup_keep: usize,
    pub created: u64,
}

impl Default for ServerCfg {
    fn default() -> Self {
        Self {
            name: "Servidor".into(),
            dir: PathBuf::new(),
            mode: "native".into(),
            mc_version: String::new(),
            loader: "vanilla".into(),
            loader_version: String::new(),
            ram_gb: 4,
            jvm_profile: "default".into(),
            port: DEFAULT_PORT,
            auto_restart: true,
            autostart: false,
            upnp: false,
            public_address: String::new(),
            backup_interval_mins: 0,
            backup_on_stop: false,
            backup_keep: backups::default_keep(),
            created: 0,
        }
    }
}

impl ServerCfg {
    pub fn is_docker(&self) -> bool {
        self.mode == "docker"
    }
    pub fn mode_label(&self) -> &'static str {
        if self.is_docker() {
            "Docker"
        } else {
            "Direto"
        }
    }
    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join(CFG_FILE), text).map_err(|e| format!("Não consegui salvar as configurações do servidor: {e}"))?;
        if self.is_docker() {
            std::fs::write(self.dir.join("docker-compose.yml"), compose_yaml(self)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Test switch: keep servers, their list and the downloaded Java in one scratch folder.
fn test_home() -> Option<PathBuf> {
    crate::env_os("HOSTING_HOME").map(PathBuf::from)
}

/// Where new servers are created: Documents/Packpilot Servidores.
pub fn servers_root() -> PathBuf {
    if let Some(h) = test_home() {
        return h.join("servers");
    }
    dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default().join("Packpilot Servidores")
}

fn registry_path() -> PathBuf {
    test_home().unwrap_or_else(storage::data_dir).join("servers.json")
}

/// Java runtimes the app downloads for servers.
fn java_home() -> PathBuf {
    test_home().unwrap_or_else(storage::data_dir).join("java")
}

fn read_registry() -> Vec<PathBuf> {
    std::fs::read_to_string(registry_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

fn write_registry(list: &[PathBuf]) {
    let v: Vec<String> = list.iter().map(|p| p.to_string_lossy().to_string()).collect();
    if let Some(parent) = registry_path().parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(registry_path(), serde_json::to_string_pretty(&v).unwrap_or_default());
}

pub fn register(dir: &Path) {
    let mut list = read_registry();
    if !list.iter().any(|p| p == dir) {
        list.push(dir.to_path_buf());
        write_registry(&list);
    }
}

/// Take a server off the list (its folder and world stay on the disk).
pub fn unregister(dir: &Path) {
    let mut list = read_registry();
    list.retain(|p| p != dir);
    write_registry(&list);
}

pub fn load_cfg(dir: &Path) -> Option<ServerCfg> {
    let text = std::fs::read_to_string(dir.join(CFG_FILE)).ok()?;
    let mut cfg: ServerCfg = serde_json::from_str(&text).ok()?;
    cfg.dir = dir.to_path_buf();
    Some(cfg)
}

/// Every server the app knows (registered ones plus folders in the servers folder).
pub fn list_servers() -> Vec<ServerCfg> {
    let mut dirs: Vec<PathBuf> = read_registry();
    if let Ok(rd) = std::fs::read_dir(servers_root()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.join(CFG_FILE).is_file() && !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    let mut out: Vec<ServerCfg> = dirs.iter().filter_map(|d| load_cfg(d)).collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.created));
    out
}

/// A server by folder path or by name (any case).
pub fn find_server(key: &str) -> Option<ServerCfg> {
    let k = key.trim();
    if k.is_empty() {
        let all = list_servers();
        return if all.len() == 1 { all.into_iter().next() } else { None };
    }
    let p = Path::new(k);
    if p.join(CFG_FILE).is_file() {
        return load_cfg(p);
    }
    let all = list_servers();
    all.iter()
        .find(|c| c.name.eq_ignore_ascii_case(k))
        .or_else(|| all.iter().find(|c| c.name.to_lowercase().contains(&k.to_lowercase())))
        .cloned()
}

fn server_or_err(args: &Value) -> Result<ServerCfg, String> {
    let key = args["server"].as_str().unwrap_or("");
    find_server(key).ok_or_else(|| {
        let names: Vec<String> = list_servers().into_iter().map(|c| c.name).collect();
        if names.is_empty() {
            "Ainda não há nenhum servidor criado.".to_string()
        } else {
            format!("Não achei o servidor \"{key}\". Servidores: {}", names.join(", "))
        }
    })
}

fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() {
        "Servidor".into()
    } else {
        s
    }
}

fn free_folder(base: &Path, name: &str) -> PathBuf {
    let first = base.join(name);
    if !first.exists() {
        return first;
    }
    (2..1000).map(|i| base.join(format!("{name} ({i})"))).find(|p| !p.exists()).unwrap_or(first)
}

// ---------------------------------------------------------------------------------------------
// The computer: memory, Java
// ---------------------------------------------------------------------------------------------

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

#[cfg(target_os="macos")]
pub(crate) fn mac_ram_bytes() -> Option<u64> {
    let out = Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    String::from_utf8(out.stdout).ok()?.trim().parse().ok().filter(|&n| n > 0)
}

/// Total memory of this computer in GB (0 when unknown).
pub fn total_ram_gb() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            return (m.ullTotalPhys as f64 / 1_073_741_824.0).round() as u64;
        }
        0
    }
    #[cfg(target_os = "macos")]
    {
        return mac_ram_bytes()
            .map(|b| (b as f64 / 1_073_741_824.0).round() as u64)
            .unwrap_or(0);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        text.lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map(|kb| (kb as f64 / 1_048_576.0).round() as u64)
            .unwrap_or(0)
    }
}

/// RAM to give the server: by how many mods it has, leaving enough for the system (3 GB when
/// the computer is only a host, 10 GB when the person also plays on it).
pub fn recommended_ram_gb(total_gb: u64, mods: usize, host_only: bool) -> u64 {
    let want = match mods {
        0 => 3,
        1..=50 => 4,
        51..=150 => 6,
        151..=250 => 8,
        _ => 10,
    };
    if total_gb == 0 {
        return want;
    }
    let keep = if host_only { 3 } else { 10 };
    want.min(total_gb.saturating_sub(keep).max(2)).max(2)
}

/// Java a Minecraft version's server needs.
pub fn java_major_for(mc: &str) -> u32 {
    let parts: Vec<u64> = mc.split(['.', '-', ' ']).filter_map(|p| p.parse().ok()).collect();
    let first = parts.first().copied().unwrap_or(1);
    if first >= 26 {
        return 25; // year-numbered versions (26.x)
    }
    let minor = parts.get(1).copied().unwrap_or(0);
    let patch = parts.get(2).copied().unwrap_or(0);
    if minor >= 21 || (minor == 20 && patch >= 5) {
        21
    } else if minor >= 17 {
        17
    } else {
        8
    }
}

/// The major version a `java` program reports (8, 17, 21...).
pub fn java_version_of(java: &Path) -> Option<u32> {
    let out = quiet(Command::new(java).arg("-version")).output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
    parse_java_version(&text)
}

fn parse_java_version(text: &str) -> Option<u32> {
    let start = text.find('"')?;
    let ver = text[start + 1..].split('"').next()?;
    let mut parts = ver.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

fn find_java_bin(dir: &Path, depth: u32) -> Option<PathBuf> {
    if depth > 6 || !dir.is_dir() {
        return None;
    }
    let exe = dir.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
    if exe.is_file() {
        return Some(exe);
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subs.sort();
    subs.iter().find_map(|s| find_java_bin(s, depth + 1))
}

/// A Java of the right version for the server: one the app downloaded before, the computer's
/// own when it matches, or a fresh Eclipse Temurin runtime kept in the app's folder.
pub fn ensure_java(mc: &str, log: &dyn Fn(String)) -> Result<PathBuf, String> {
    let major = java_major_for(mc);
    let root = java_home().join(major.to_string());
    if let Some(j) = find_java_bin(&root, 0) {
        return Ok(j);
    }
    if let Some(j) = minecraft::find_java() {
        if java_version_of(&j) == Some(major) {
            return Ok(j);
        }
    }
    log(format!("Baixando o Java {major} para o servidor (só na primeira vez)…"));
    match download_java(major, &root) {
        Ok(()) => find_java_bin(&root, 0).ok_or_else(|| "O Java baixado não tem o programa java.".to_string()),
        Err(e) => match minecraft::find_java() {
            Some(j) => {
                log(format!("Não consegui baixar o Java {major} ({e}); usando o Java que já está no computador."));
                Ok(j)
            }
            None => Err(format!("Não consegui baixar o Java {major}: {e}")),
        },
    }
}

fn download_java(major: u32, root: &Path) -> Result<(), String> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = if std::env::consts::ARCH == "aarch64" { "aarch64" } else { "x64" };
    let mut archs = vec![arch];
    if arch == "aarch64" && os == "mac" {
        archs.push("x64"); // Java 8 has no Apple-silicon build; the Intel one runs through Rosetta
    }
    let base = java_home();
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let ext = if os == "windows" { "zip" } else { "tar.gz" };
    let archive = base.join(format!("download-{major}.{ext}"));
    let mut last_err = String::from("sem resposta");
    let mut ok = false;
    for a in archs {
        let url = format!("{ADOPTIUM_API}/{major}/ga/{os}/{a}/jre/hotspot/normal/eclipse");
        match http::download_to(&url, &archive) {
            Ok(_) => {
                ok = true;
                break;
            }
            Err(e) => last_err = e,
        }
    }
    if !ok {
        return Err(last_err);
    }
    let staging = base.join(format!("{major}-unpacking"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let res = if ext == "zip" { unzip(&archive, &staging) } else { untar_gz(&archive, &staging) };
    let _ = std::fs::remove_file(&archive);
    res?;
    let _ = std::fs::remove_dir_all(root);
    std::fs::rename(&staging, root).map_err(|e| e.to_string())
}

fn unzip(archive: &Path, dest: &Path) -> Result<(), String> {
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = e.enclosed_name() else { continue };
        let out = dest.join(rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut e, &mut o).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn untar_gz(archive: &Path, dest: &Path) -> Result<(), String> {
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    tar::Archive::new(flate2::read::GzDecoder::new(f)).unpack(dest).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// server.properties and the EULA
// ---------------------------------------------------------------------------------------------

pub fn read_properties(dir: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(dir.join("server.properties")).unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect()
}

#[allow(dead_code)]
pub fn get_property(dir: &Path, key: &str) -> Option<String> {
    read_properties(dir).remove(key)
}

/// Change or add properties, keeping every other line (and comments) as it was.
pub fn set_properties(dir: &Path, changes: &[(String, String)]) -> Result<(), String> {
    let path = dir.join("server.properties");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    for (k, v) in changes {
        let clean_v = v.replace(['\n', '\r'], " ");
        let new_line = format!("{k}={clean_v}");
        match lines.iter_mut().find(|l| !l.trim_start().starts_with('#') && l.split_once('=').map(|(lk, _)| lk.trim() == k).unwrap_or(false)) {
            Some(l) => *l = new_line,
            None => lines.push(new_line),
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(&path, out).map_err(|e| format!("Não consegui salvar server.properties: {e}"))
}

pub fn eula_accepted(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("eula.txt"))
        .map(|t| t.lines().any(|l| l.trim().eq_ignore_ascii_case("eula=true")))
        .unwrap_or(false)
}

pub fn accept_eula(dir: &Path) -> Result<(), String> {
    std::fs::write(
        dir.join("eula.txt"),
        "# Voce concordou com o EULA do Minecraft (https://aka.ms/MinecraftEULA) pelo Packpilot\neula=true\n",
    )
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// Creating a server
// ---------------------------------------------------------------------------------------------

fn mods_count(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("mods"))
        .map(|rd| rd.flatten().filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("jar")).count())
        .unwrap_or(0)
}

fn latest_release() -> String {
    http::get_json(server::MOJANG_MANIFEST)
        .ok()
        .and_then(|v| v["latest"]["release"].as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "1.21.1".into())
}

/// Create a dedicated server. `source`: "blank" (vanilla/Fabric/Forge/NeoForge from nothing),
/// "profile" (a modpack the person plays: mods only visual are left out), "mrpack" (a file)
/// or "modrinth" (a modpack's name or slug). `mode`: "native" or "docker".
pub fn create_server(env: &minecraft::Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    let source = args["source"].as_str().unwrap_or("blank").to_lowercase();
    let docker = args["mode"].as_str() == Some("docker");
    let accept = args["accept_eula"].as_bool().unwrap_or(false);
    let port = args["port"].as_u64().map(|p| p.clamp(1024, 65535) as u16).unwrap_or(DEFAULT_PORT);
    let total = total_ram_gb();
    let host_only = args["host_only"].as_bool().unwrap_or(false);
    let want_name = args["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string());
    let want_mc = args["mc_version"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string());
    let want_loader = args["loader"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase());
    let root = servers_root();
    std::fs::create_dir_all(&root).map_err(|e| format!("Não consegui criar a pasta dos servidores: {e}"))?;

    let (dir, name, mc, loader, loader_version, extra): (PathBuf, String, String, String, String, Value) = match source.as_str() {
        "profile" => {
            let name = want_name.clone().unwrap_or_default();
            let res = server::create_server_pack(
                env,
                &json!({
                    "source_dir": args["profile"].as_str().unwrap_or(""),
                    "pack_name": name,
                    "ram_gb": args["ram_gb"].as_u64().unwrap_or(4),
                    "accept_eula": accept,
                    "world": args["world"],
                    "mc_version": want_mc,
                    "loader": want_loader,
                    "out_dir": root.to_string_lossy(),
                }),
                progress,
            )?;
            let dir = PathBuf::from(res["folder"].as_str().unwrap_or(""));
            let n = res["packName"].as_str().unwrap_or("Servidor").to_string();
            let mc = res["minecraftVersion"].as_str().unwrap_or("").to_string();
            let lo = res["loader"].as_str().unwrap_or("fabric").to_string();
            let extra = json!({"includedMods": res["includedModsCount"], "skippedClientMods": res["skippedClientMods"], "worldIncluded": res["worldIncluded"]});
            (dir, n, mc, lo, String::new(), extra)
        }
        "mrpack" | "modrinth" => {
            let pack = if source == "mrpack" {
                PathBuf::from(args["mrpack_path"].as_str().unwrap_or(""))
            } else {
                progress("Procurando o modpack no Modrinth…".into());
                modrinth::fetch_modpack_latest(args["modpack"].as_str().unwrap_or(""), want_mc.as_deref())?
            };
            if !pack.is_file() {
                return Err("Não achei o arquivo .mrpack.".into());
            }
            let (pname, mc, lo, lv, _) = modrinth::mrpack_info(&pack)?;
            let name = want_name.clone().unwrap_or(pname);
            let dir = free_folder(&root, &safe_name(&name));
            let res = modrinth::install_mrpack_server(&pack, &dir, progress)?;
            (dir, name, mc, lo, lv, json!({"filesInstalled": res["filesInstalled"], "failedFiles": res["failedFiles"]}))
        }
        _ => {
            let mc = want_mc.clone().unwrap_or_else(latest_release);
            let lo = want_loader.clone().unwrap_or_else(|| "vanilla".into());
            if !["vanilla", "fabric", "forge", "neoforge", "paper", "purpur"].contains(&lo.as_str()) {
                return Err(format!("Tipo de servidor \"{lo}\" não suportado: use vanilla, fabric, forge, neoforge, paper ou purpur."));
            }
            let name = want_name.clone().unwrap_or_else(|| format!("Servidor {mc}"));
            let dir = free_folder(&root, &safe_name(&name));
            std::fs::create_dir_all(dir.join(if plugins::supported(&lo) { "plugins" } else { "mods" })).map_err(|e| e.to_string())?;
            (dir, name, mc, lo, String::new(), json!({}))
        }
    };
    if dir.as_os_str().is_empty() {
        return Err("A pasta do servidor não foi criada.".into());
    }
    if source != "profile" {
        // Docker downloads the server program itself; directly, it's downloaded now.
        server::write_runtime(&dir, &name, &mc, &loader, 4, accept, !docker, progress)?;
    }
    if accept {
        accept_eula(&dir)?;
    }
    let mods = mods_count(&dir);
    let ram = args["ram_gb"].as_u64().unwrap_or_else(|| recommended_ram_gb(total, mods, host_only)).clamp(2, 64);
    // Inside Docker the server always listens on 25565; the chosen port is mapped outside.
    let mut props = vec![("server-port".to_string(), if docker { DEFAULT_PORT } else { port }.to_string())];
    if source != "profile" {
        props.push(("motd".into(), name.clone()));
    }
    set_properties(&dir, &props)?;
    let cfg = ServerCfg {
        name: name.clone(),
        dir: dir.clone(),
        mode: if docker { "docker".into() } else { "native".into() },
        mc_version: mc,
        loader,
        loader_version,
        ram_gb: ram,
        port,
        auto_restart: true,
        autostart: args["autostart"].as_bool().unwrap_or(false),
        upnp: args["upnp"].as_bool().unwrap_or(false),
        public_address: String::new(),
        created: storage::now_secs(),
        ..Default::default()
    };
    cfg.save()?;
    register(&dir);
    let mut st = status_json(&cfg, 0);
    st["created"] = json!(true);
    st["details"] = extra;
    st["modsInServer"] = json!(mods);
    st["computerRamGb"] = json!(total);
    st["next"] = json!(if accept {
        "Pronto. Ligue o servidor na página Servidor (ou peça para eu ligar)."
    } else {
        "Falta aceitar o EULA do Minecraft antes de ligar (https://aka.ms/MinecraftEULA)."
    });
    Ok(st)
}

// ---------------------------------------------------------------------------------------------
// Running servers
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Stopped,
    Preparing(String),
    Starting,
    Online,
    Stopping,
    Crashed(String),
}

impl State {
    pub fn label(&self) -> String {
        match self {
            State::Stopped => "Desligado".into(),
            State::Preparing(s) => s.clone(),
            State::Starting => "Ligando…".into(),
            State::Online => "Online".into(),
            State::Stopping => "Desligando (salvando o mundo)…".into(),
            State::Crashed(why) => format!("Parou com erro: {why}"),
        }
    }
    pub fn key(&self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Preparing(_) => "preparing",
            State::Starting => "starting",
            State::Online => "online",
            State::Stopping => "stopping",
            State::Crashed(_) => "crashed",
        }
    }
    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        matches!(self, State::Preparing(_) | State::Starting | State::Online | State::Stopping)
    }
}

pub struct Handle {
    maintenance: Mutex<()>,
    pid: AtomicU32,
    pub metrics: Mutex<metrics::Sample>,
    log: Mutex<VecDeque<String>>,
    state: Mutex<State>,
    players: Mutex<BTreeSet<String>>,
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    stop_requested: AtomicBool,
    running: AtomicBool,
    docker: AtomicBool,
    online_since: Mutex<Option<Instant>>,
    restarts: AtomicU32,
    hint: Mutex<Option<String>>,
}

impl Handle {
    fn new() -> Self {
        Self {
            maintenance: Mutex::new(()),
            pid: AtomicU32::new(0),
            metrics: Mutex::default(),
            log: Mutex::new(VecDeque::new()),
            state: Mutex::new(State::Stopped),
            players: Mutex::new(BTreeSet::new()),
            child: Mutex::new(None),
            stdin: Mutex::new(None),
            stop_requested: AtomicBool::new(false),
            running: AtomicBool::new(false),
            docker: AtomicBool::new(false),
            online_since: Mutex::new(None),
            restarts: AtomicU32::new(0),
            hint: Mutex::new(None),
        }
    }
    pub fn push(&self, line: String) {
        let mut l = self.log.lock().unwrap();
        l.push_back(line);
        while l.len() > LOG_CAP {
            l.pop_front();
        }
    }
    fn note(&self, line: &str) {
        self.push(format!("[Packpilot] {line}"));
    }
    fn set_state(&self, s: State) {
        if s == State::Online {
            *self.online_since.lock().unwrap() = Some(Instant::now());
        } else if !matches!(s, State::Stopping) {
            *self.online_since.lock().unwrap() = None;
        }
        *self.state.lock().unwrap() = s;
    }
    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
    pub fn tail(&self, n: usize) -> Vec<String> {
        let l = self.log.lock().unwrap();
        l.iter().skip(l.len().saturating_sub(n)).cloned().collect()
    }
    pub fn log_len(&self) -> usize {
        self.log.lock().unwrap().len()
    }
    pub fn players(&self) -> Vec<String> {
        self.players.lock().unwrap().iter().cloned().collect()
    }
    pub fn uptime(&self) -> Option<Duration> {
        self.online_since.lock().unwrap().map(|t| t.elapsed())
    }
    pub fn hint(&self) -> Option<String> {
        self.hint.lock().unwrap().clone()
    }
}

fn handles() -> &'static Mutex<HashMap<PathBuf, Arc<Handle>>> {
    static H: OnceLock<Mutex<HashMap<PathBuf, Arc<Handle>>>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The live state of a server folder (created on first use).
pub fn handle(dir: &Path) -> Arc<Handle> {
    handles().lock().unwrap().entry(dir.to_path_buf()).or_insert_with(|| Arc::new(Handle::new())).clone()
}

/// Whether a server run directly by the app is on (closing the app would turn it off).
pub fn any_native_running() -> bool {
    handles().lock().unwrap().values().any(|h| h.is_running() && !h.docker.load(Ordering::SeqCst))
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

/// The message part of a server log line ("[12:00:00] [Server thread/INFO]: Steve joined the game").
fn message_of(line: &str) -> &str {
    match line.rfind("]: ") {
        Some(i) => &line[i + 3..],
        None => line,
    }
}

/// Read one console line: online/offline, players joining and leaving, and plain hints for
/// the usual problems.
pub fn parse_line(h: &Handle, line: &str) {
    let msg = message_of(line);
    h.metrics.lock().unwrap().parse(msg);
    if line.contains("Done (") && line.contains("help") {
        h.set_state(State::Online);
        h.note("O servidor está online. Os amigos já podem entrar.");
    } else if let Some(name) = msg.strip_suffix(" joined the game") {
        h.players.lock().unwrap().insert(name.trim().to_string());
    } else if let Some(name) = msg.strip_suffix(" left the game") {
        h.players.lock().unwrap().remove(name.trim());
    } else if let Some((_, names)) = msg.split_once("players online:") {
        if msg.starts_with("There are") {
            let mut p = h.players.lock().unwrap();
            p.clear();
            for n in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                p.insert(n.to_string());
            }
        }
    }
    let lower = line.to_lowercase();
    let hint = if lower.contains("failed to bind to port") || lower.contains("address already in use") {
        Some("A porta do servidor já está em uso: outro servidor (ou um Minecraft aberto para LAN) está usando. Desligue o outro ou mude a porta nas configurações.")
    } else if lower.contains("outofmemoryerror") {
        Some("Faltou memória (RAM) para o servidor. Aumente a RAM nas configurações do servidor.")
    } else if lower.contains("you need to agree to the eula") {
        Some("Falta aceitar o EULA do Minecraft nas configurações do servidor.")
    } else if lower.contains("unsupportedclassversionerror") || lower.contains("has been compiled by a more recent version of the java") {
        Some("A versão do Java não combina com este servidor. O Packpilot baixa o Java certo: religue o servidor.")
    } else if lower.contains("mod resolution failed") || lower.contains("incompatible mods found") || lower.contains("missing or unsupported mandatory dependencies") {
        Some("Algum mod do servidor está faltando ou é incompatível. Peça ajuda à IA com o console.")
    } else {
        None
    };
    if let Some(t) = hint {
        *h.hint.lock().unwrap() = Some(t.to_string());
    }
}

fn spawn_reader<R: Read + Send + 'static>(h: Arc<Handle>, r: R) {
    std::thread::spawn(move || {
        let reader = BufReader::new(r);
        for line in reader.split(b'\n').map_while(Result::ok) {
            let text = strip_ansi(&String::from_utf8_lossy(&line));
            if text.trim().is_empty() {
                continue;
            }
            parse_line(&h, &text);
            h.push(text);
        }
    });
}

/// Keeps the computer from sleeping while a server is on.
struct KeepAwake {
    #[cfg(windows)]
    stop: Arc<AtomicBool>,
    #[cfg(target_os = "macos")]
    child: Option<Child>,
}

impl KeepAwake {
    fn new() -> Self {
        #[cfg(windows)]
        {
            let stop = Arc::new(AtomicBool::new(false));
            let s = stop.clone();
            std::thread::spawn(move || {
                use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
                unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
                while !s.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(500));
                }
                unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            });
            KeepAwake { stop }
        }
        #[cfg(target_os = "macos")]
        {
            let child = Command::new("caffeinate").arg("-ims").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
            KeepAwake { child }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            KeepAwake {}
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Turn a server on (in the background). The console fills as it starts.
pub fn start_server(dir: &Path) -> Result<(), String> {
    let guard = handle(dir);
    let _lock = guard.maintenance.try_lock().map_err(|_| "Aguarde a operação em andamento.")?;
    let cfg = load_cfg(dir).ok_or("Esta pasta não é um servidor do Packpilot.")?;
    let h = handle(dir);
    if h.running.swap(true, Ordering::SeqCst) {
        return Err(format!("O servidor \"{}\" já está ligado.", cfg.name));
    }
    h.stop_requested.store(false, Ordering::SeqCst);
    h.restarts.store(0, Ordering::SeqCst);
    h.docker.store(cfg.is_docker(), Ordering::SeqCst);
    *h.hint.lock().unwrap() = None;
    h.set_state(State::Preparing("Preparando…".into()));
    std::thread::spawn(move || supervise(cfg, h));
    Ok(())
}

fn supervise(first: ServerCfg, h: Arc<Handle>) {
    let _awake = KeepAwake::new();
    let dir = first.dir.clone();
    if first.upnp {
        match net::open_port(first.port) {
            Ok(v) if v["manualRuleConflict"].as_bool() == Some(true) => h.note(&format!("Porta {}: já existe uma regra manual no roteador (UPnP mantido).", first.port)),
            Ok(_) => h.note(&format!("Porta {} aberta no roteador.", first.port)),
            Err(e) => h.note(&format!("Não abri a porta no roteador: {e}")),
        }
    }
    loop {
        let cfg = load_cfg(&dir).unwrap_or_else(|| first.clone());
        let started = Instant::now();
        *h.metrics.lock().unwrap() = metrics::Sample::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = {
            let c = cfg.clone();
            let h = h.clone();
            std::thread::spawn(move || metrics::monitor(c, h, rx))
        };
        let res = if cfg.is_docker() { run_docker_once(&cfg, &h) } else { run_native_once(&cfg, &h) };
        h.pid.store(0, Ordering::Relaxed);
        drop(tx);
        let _ = worker.join();
        let current = load_cfg(&dir).unwrap_or_else(|| cfg.clone());
        if current.backup_on_stop && res.is_ok()
            && (!cfg.is_docker() || matches!(docker(&cfg, &["ps", "--status", "running", "-q"]), Ok(s) if s.trim().is_empty()))
        {
            backups::automatic(&current, &h, false);
        }
        h.players.lock().unwrap().clear();
        *h.stdin.lock().unwrap() = None;
        if h.stop_requested.load(Ordering::SeqCst) {
            h.set_state(State::Stopped);
            h.note("Servidor desligado.");
            break;
        }
        let reason = match res {
            Ok(true) => {
                h.set_state(State::Stopped);
                h.note("O servidor foi desligado.");
                break;
            }
            Ok(false) => h.hint().unwrap_or_else(|| "o servidor fechou sozinho (veja o console)".into()),
            Err(e) => e,
        };
        let tries = h.restarts.load(Ordering::SeqCst);
        if !cfg.is_docker() && cfg.auto_restart && started.elapsed() >= MIN_UPTIME_FOR_RESTART && tries < MAX_AUTO_RESTARTS {
            h.restarts.store(tries + 1, Ordering::SeqCst);
            h.note(&format!("O servidor caiu ({reason}). Religando ({}/{MAX_AUTO_RESTARTS})…", tries + 1));
            h.set_state(State::Preparing("Religando depois de uma queda…".into()));
            std::thread::sleep(Duration::from_secs(5));
            if h.stop_requested.load(Ordering::SeqCst) {
                h.set_state(State::Stopped);
                break;
            }
            continue;
        }
        h.note(&format!("O servidor parou: {reason}"));
        h.set_state(State::Crashed(reason));
        break;
    }
    h.running.store(false, Ordering::SeqCst);
}

fn files_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).map(|rd| rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default()
}

/// The `win_args.txt` / `unix_args.txt` Forge and NeoForge 1.17+ write when installed.
pub fn find_args_file(dir: &Path) -> Option<String> {
    let want = if cfg!(windows) { "win_args.txt" } else { "unix_args.txt" };
    fn walk(base: &Path, d: &Path, want: &str, depth: u32) -> Option<String> {
        if depth > 7 {
            return None;
        }
        let rd = std::fs::read_dir(d).ok()?;
        let mut subs = vec![];
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                subs.push(p);
            } else if p.file_name().and_then(|s| s.to_str()) == Some(want) {
                return p.strip_prefix(base).ok().map(|r| r.to_string_lossy().replace('\\', "/"));
            }
        }
        subs.sort();
        subs.iter().find_map(|s| walk(base, s, want, depth + 1))
    }
    let libs = dir.join("libraries");
    if !libs.is_dir() {
        return None;
    }
    walk(dir, &libs, want, 0)
}

/// The server program in the folder (Fabric launcher, vanilla server.jar, old Forge jar).
pub fn find_server_jar(dir: &Path) -> Option<String> {
    let files: Vec<String> = files_in(dir).into_iter().filter(|f| f.to_lowercase().ends_with(".jar")).collect();
    let pick = |f: &dyn Fn(&str) -> bool| files.iter().find(|n| f(&n.to_lowercase())).cloned();
    pick(&|n| n.starts_with("fabric-server"))
        .or_else(|| pick(&|n| n == "server.jar"))
        .or_else(|| pick(&|n| n.starts_with("minecraft_server")))
        .or_else(|| pick(&|n| (n.starts_with("forge") || n.starts_with("neoforge")) && !n.contains("installer")))
}

pub fn find_installer(dir: &Path) -> Option<String> {
    files_in(dir).into_iter().find(|f| {
        let l = f.to_lowercase();
        l.ends_with(".jar") && l.contains("installer")
    })
}

/// Run a helper program and copy its output to the console; true when it worked.
fn run_logged(cmd: &mut Command, h: &Arc<Handle>) -> Result<bool, String> {
    quiet(cmd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    if let Some(o) = child.stdout.take() {
        spawn_reader(h.clone(), o);
    }
    if let Some(e) = child.stderr.take() {
        spawn_reader(h.clone(), e);
    }
    child.wait().map(|s| s.success()).map_err(|e| e.to_string())
}

/// Wait for the running program; Ok(true) when it ended normally (someone typed "stop").
fn wait_child(h: &Arc<Handle>) -> Result<bool, String> {
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let mut g = h.child.lock().unwrap();
        match g.as_mut() {
            Some(c) => match c.try_wait() {
                Ok(Some(st)) => {
                    *g = None;
                    return Ok(st.success());
                }
                Ok(None) => {}
                Err(e) => {
                    *g = None;
                    return Err(e.to_string());
                }
            },
            None => return Ok(true),
        }
    }
}

fn run_native_once(cfg: &ServerCfg, h: &Arc<Handle>) -> Result<bool, String> {
    let dir = &cfg.dir;
    if !eula_accepted(dir) {
        return Err("falta aceitar o EULA do Minecraft (nas configurações do servidor)".into());
    }
    h.set_state(State::Preparing("Preparando o Java…".into()));
    let hl = h.clone();
    let java = ensure_java(&cfg.mc_version, &move |m| hl.note(&m))?;
    let (opts, note) = tuning::flags(cfg, java_version_of(&java).unwrap_or_default());
    if let Some(msg) = note { h.note(msg); }
    let mut flags = vec!["-Xms1G".to_string(), format!("-Xmx{}G", cfg.ram_gb)];
    flags.extend(opts.split_whitespace().map(String::from));
    let mut cmd = Command::new(&java);
    let is_forge = cfg.loader == "forge" || cfg.loader == "neoforge";
    if is_forge && find_args_file(dir).is_none() && find_server_jar(dir).is_none() {
        if find_installer(dir).is_none() {
            h.note("Baixando o instalador do servidor…");
            let hl = h.clone();
            server::write_runtime(dir, &cfg.name, &cfg.mc_version, &cfg.loader, cfg.ram_gb, true, true, &move |m| hl.note(&m))?;
        }
        let inst = find_installer(dir).ok_or("não achei o instalador do Forge/NeoForge na pasta")?;
        h.set_state(State::Preparing(format!("Instalando o {} (primeira vez, alguns minutos)…", cfg.loader)));
        let ok = run_logged(Command::new(&java).current_dir(dir).args(["-jar", &inst, "--installServer"]), h)?;
        if !ok {
            return Err(format!("o instalador do {} falhou (veja o console)", cfg.loader));
        }
    }
    if is_forge {
        if let Some(args_file) = find_args_file(dir) {
            std::fs::write(dir.join("user_jvm_args.txt"), flags.join("\n") + "\n").map_err(|e| e.to_string())?;
            cmd.arg("@user_jvm_args.txt").arg(format!("@{args_file}")).arg("nogui");
        } else {
            let jar = find_server_jar(dir).ok_or("não achei o programa do servidor na pasta")?;
            cmd.args(flags).arg("-jar").arg(jar).arg("nogui");
        }
    } else {
        if find_server_jar(dir).is_none() {
            h.note("Baixando o programa do servidor…");
            let hl = h.clone();
            server::write_runtime(dir, &cfg.name, &cfg.mc_version, &cfg.loader, cfg.ram_gb, true, true, &move |m| hl.note(&m))?;
        }
        let jar = find_server_jar(dir).ok_or("não achei o programa do servidor (.jar) na pasta")?;
        cmd.args(flags).arg("-jar").arg(jar).arg("nogui");
    }
    quiet(&mut cmd).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    h.set_state(State::Starting);
    h.note(&format!("Ligando com {} GB de RAM (Java {}).", cfg.ram_gb, java_version_of(&java).map(|v| v.to_string()).unwrap_or_else(|| "?".into())));
    let mut child = cmd.spawn().map_err(|e| format!("não consegui abrir o Java: {e}"))?;
    if let Some(o) = child.stdout.take() {
        spawn_reader(h.clone(), o);
    }
    if let Some(e) = child.stderr.take() {
        spawn_reader(h.clone(), e);
    }
    h.pid.store(child.id(), Ordering::Relaxed);
    *h.stdin.lock().unwrap() = child.stdin.take();
    *h.child.lock().unwrap() = Some(child);
    wait_child(h)
}

// ---------------------------------------------------------------------------------------------
// Docker
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct DockerStatus {
    pub installed: bool,
    pub running: bool,
    pub version: String,
}

pub fn docker_status() -> DockerStatus {
    let v = quiet(Command::new("docker").arg("--version")).output();
    let installed = v.as_ref().map(|o| o.status.success()).unwrap_or(false);
    let version = v.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let running = installed && quiet(Command::new("docker").args(["info", "--format", "{{.ServerVersion}}"])).output().map(|o| o.status.success()).unwrap_or(false);
    DockerStatus { installed, running, version }
}

pub fn project_name(cfg: &ServerCfg) -> String {
    let s = minecraft::slug(&cfg.name);
    format!("packpilot-{}", if s.is_empty() { "servidor".into() } else { s })
}

pub fn compose_yaml(cfg: &ServerCfg) -> String {
    let java = java_major_for(&cfg.mc_version);
    let ty = match cfg.loader.as_str() {
        "paper" => "PAPER",
        "purpur" => "PURPUR",
        "fabric" => "FABRIC",
        "forge" => "FORGE",
        "neoforge" => "NEOFORGE",
        "quilt" => "QUILT",
        _ => "VANILLA",
    };
    let mut env = vec![
        ("EULA".to_string(), if eula_accepted(&cfg.dir) { "TRUE" } else { "FALSE" }.to_string()),
        ("TYPE".into(), ty.into()),
        ("VERSION".into(), cfg.mc_version.clone()),
        ("MEMORY".into(), format!("{}G", cfg.ram_gb)),
        ("JVM_OPTS".into(), tuning::flags(cfg, java).0),
        ("SKIP_SERVER_PROPERTIES".into(), "true".into()),
        ("CREATE_CONSOLE_IN_PIPE".into(), "true".into()),
    ];
    if !cfg.loader_version.is_empty() {
        let key = match cfg.loader.as_str() {
            "fabric" => Some("FABRIC_LOADER_VERSION"),
            "forge" => Some("FORGE_VERSION"),
            "neoforge" => Some("NEOFORGE_VERSION"),
            "quilt" => Some("QUILT_LOADER_VERSION"),
            _ => None,
        };
        if let Some(k) = key {
            env.push((k.into(), cfg.loader_version.clone()));
        }
    }
    let mut y = format!(
        "# Criado pelo Packpilot. Ligue e desligue pelo app (ou: docker compose -p {} up -d).\nservices:\n  mc:\n    image: {DOCKER_IMAGE}:java{java}\n    restart: unless-stopped\n    stdin_open: true\n    tty: true\n    ports:\n      - \"{}:25565\"\n    environment:\n",
        project_name(cfg),
        cfg.port
    );
    for (k, v) in env {
        y.push_str(&format!("      {k}: \"{}\"\n", v.replace('"', "")));
    }
    y.push_str("    volumes:\n      - ./:/data\n");
    y
}

fn docker(cfg: &ServerCfg, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("docker");
    cmd.arg("compose").arg("-p").arg(project_name(cfg)).args(args).current_dir(&cfg.dir).stdin(Stdio::null());
    let out = quiet(&mut cmd).output().map_err(|e| format!("Docker não respondeu: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.trim().lines().last().unwrap_or("o Docker deu erro").to_string())
    }
}

pub fn docker_running(cfg: &ServerCfg) -> bool {
    docker(cfg, &["ps", "--status", "running", "-q"]).map(|t| !t.trim().is_empty()).unwrap_or(false)
}

fn run_docker_once(cfg: &ServerCfg, h: &Arc<Handle>) -> Result<bool, String> {
    if let Some(note) = tuning::flags(cfg, java_major_for(&cfg.mc_version)).1 { h.note(note); }
    let st = docker_status();
    if !st.installed {
        return Err("o Docker não está instalado (instale o Docker Desktop ou use o modo Direto)".into());
    }
    if !st.running {
        return Err("o Docker Desktop está fechado: abra o Docker Desktop e ligue de novo".into());
    }
    if !eula_accepted(&cfg.dir) {
        return Err("falta aceitar o EULA do Minecraft (nas configurações do servidor)".into());
    }
    cfg.save()?;
    h.set_state(State::Preparing("Ligando o contêiner (a primeira vez baixa a imagem e demora)…".into()));
    for l in docker(cfg, &["up", "-d"])?.lines().filter(|l| !l.trim().is_empty()) {
        h.push(strip_ansi(l));
    }
    h.set_state(State::Starting);
    let mut cmd = Command::new("docker");
    cmd.args(["compose", "-p", &project_name(cfg), "logs", "-f", "--no-log-prefix", "--tail", "80", "mc"])
        .current_dir(&cfg.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = quiet(&mut cmd).spawn().map_err(|e| e.to_string())?;
    if let Some(o) = child.stdout.take() {
        spawn_reader(h.clone(), o);
    }
    if let Some(e) = child.stderr.take() {
        spawn_reader(h.clone(), e);
    }
    *h.child.lock().unwrap() = Some(child);
    let _ = wait_child(h);
    // The log follower ends when the container stops.
    Ok(!docker_running(cfg) && h.stop_requested.load(Ordering::SeqCst))
}

// ---------------------------------------------------------------------------------------------
// Controlling servers
// ---------------------------------------------------------------------------------------------

/// Ask the server to save and stop; it's closed by force if it hasn't after `STOP_GRACE`.
pub fn stop_server(dir: &Path) -> Result<(), String> {
    let cfg = load_cfg(dir).ok_or("Esta pasta não é um servidor do Packpilot.")?;
    let h = handle(dir);
    if !h.is_running() {
        if cfg.is_docker() && docker_running(&cfg) {
            docker(&cfg, &["stop"])?;
            if cfg.backup_on_stop {
                backups::automatic(&cfg, &h, false);
            }
        }
        h.set_state(State::Stopped);
        return Ok(());
    }
    h.stop_requested.store(true, Ordering::SeqCst);
    h.set_state(State::Stopping);
    if cfg.is_docker() {
        let h2 = h.clone();
        std::thread::spawn(move || {
            if let Err(e) = docker(&cfg, &["stop"]) {
                h2.note(&format!("O Docker não desligou: {e}"));
            }
            if let Some(c) = h2.child.lock().unwrap().as_mut() {
                let _ = c.kill();
            }
        });
        return Ok(());
    }
    let wrote = h.stdin.lock().unwrap().as_mut().map(|s| s.write_all(b"stop\n").and_then(|_| s.flush()).is_ok()).unwrap_or(false);
    let h2 = h.clone();
    std::thread::spawn(move || {
        let until = Instant::now() + if wrote { STOP_GRACE } else { Duration::from_secs(0) };
        while Instant::now() < until && h2.child.lock().unwrap().is_some() {
            std::thread::sleep(Duration::from_millis(300));
        }
        if let Some(c) = h2.child.lock().unwrap().as_mut() {
            h2.note("O servidor não desligou a tempo; fechando à força.");
            let _ = c.kill();
        }
    });
    Ok(())
}

pub fn restart_server(dir: &Path) -> Result<(), String> {
    let h = handle(dir);
    if h.is_running() {
        stop_server(dir)?;
        let until = Instant::now() + STOP_GRACE + Duration::from_secs(10);
        while h.is_running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    start_server(dir)
}

/// Type a command in the server console (without the leading /).
pub fn send_command(dir: &Path, command: &str) -> Result<(), String> {
    let cmd = command.trim().trim_start_matches('/').to_string();
    if cmd.is_empty() {
        return Err("Comando vazio.".into());
    }
    let cfg = load_cfg(dir).ok_or("Esta pasta não é um servidor do Packpilot.")?;
    let h = handle(dir);
    if !h.is_running() {
        return Err("O servidor está desligado.".into());
    }
    h.push(format!("> {cmd}"));
    if cfg.is_docker() {
        docker(&cfg, &["exec", "-T", "mc", "mc-send-to-console", &cmd]).map(|_| ())
    } else {
        let mut g = h.stdin.lock().unwrap();
        let s = g.as_mut().ok_or("O servidor ainda não está pronto para comandos.")?;
        s.write_all(format!("{cmd}\n").as_bytes()).and_then(|_| s.flush()).map_err(|e| e.to_string())
    }
}

/// Stop every server the app runs directly and wait (up to `max_wait`) for them to save.
pub fn stop_all_native_blocking(max_wait: Duration) {
    let dirs: Vec<PathBuf> = handles()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, h)| h.is_running() && !h.docker.load(Ordering::SeqCst))
        .map(|(d, _)| d.clone())
        .collect();
    for d in &dirs {
        let _ = stop_server(d);
    }
    let until = Instant::now() + max_wait;
    while any_native_running() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// At app start: turn on servers marked "start with the app" and reattach to Docker servers
/// that are still running.
pub fn autostart_all() {
    std::thread::spawn(|| {
        for cfg in list_servers() {
            let attach = cfg.is_docker() && docker_running(&cfg);
            if cfg.autostart || attach {
                let _ = start_server(&cfg.dir);
            }
        }
    });
}

/// Everything about one server for the AI and the page.
pub fn status_json(cfg: &ServerCfg, log_lines: usize) -> Value {
    let h = handle(&cfg.dir);
    let state = h.state();
    let props = read_properties(&cfg.dir);
    let lan = net::local_ip().map(|i| format!("{i}:{}", cfg.port));
    json!({
        "name": cfg.name,
        "folder": cfg.dir.to_string_lossy(),
        "mode": cfg.mode,
        "minecraftVersion": cfg.mc_version,
        "loader": cfg.loader,
        "ramGb": cfg.ram_gb,
        "port": cfg.port,
        "state": state.key(),
        "stateText": state.label(),
        "running": h.is_running(),
        "players": h.players(),
        "uptimeMinutes": h.uptime().map(|d| d.as_secs() / 60),
        "autoRestart": cfg.auto_restart,
        "autoRestartsUsed": h.restarts.load(Ordering::SeqCst),
        "startWithApp": cfg.autostart,
        "openPortOnStart": cfg.upnp,
        "publicAddress": cfg.public_address,
        "eulaAccepted": eula_accepted(&cfg.dir),
        "lanAddress": lan,
        "mods": mods_count(&cfg.dir),
        "hint": h.hint(),
        "properties": {
            "motd": props.get("motd"), "max-players": props.get("max-players"), "difficulty": props.get("difficulty"),
            "gamemode": props.get("gamemode"), "online-mode": props.get("online-mode"), "white-list": props.get("white-list"),
            "pvp": props.get("pvp"), "view-distance": props.get("view-distance"),
        },
        "console": if log_lines > 0 { json!(h.tail(log_lines)) } else { Value::Null },
    })
}

/// Change a server's settings. `properties` is a map of server.properties keys.
pub fn edit_settings(dir: &Path, args: &Value) -> Result<Value, String> {
    let mut cfg = load_cfg(dir).ok_or("Esta pasta não é um servidor do Packpilot.")?;
    if let Some(profile) = args["jvm_profile"].as_str() {
        if !matches!(profile,"default"|"aikar"|"zgc") { return Err("Perfil de Java inválido.".into()); }
        cfg.jvm_profile = profile.into();
    }
    if let Some(r) = args["ram_gb"].as_u64() {
        cfg.ram_gb = r.clamp(1, 64);
    }
    if let Some(n) = args["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        cfg.name = n.to_string();
    }
    let mut props: Vec<(String, String)> = vec![];
    if let Some(p) = args["port"].as_u64() {
        cfg.port = p.clamp(1024, 65535) as u16;
        if !cfg.is_docker() {
            props.push(("server-port".into(), cfg.port.to_string()));
        }
    }
    for (k, field) in [("auto_restart", 0), ("autostart", 1), ("upnp", 2)] {
        if let Some(b) = args[k].as_bool() {
            match field {
                0 => cfg.auto_restart = b,
                1 => cfg.autostart = b,
                _ => cfg.upnp = b,
            }
        }
    }
    if let Some(a) = args["public_address"].as_str() {
        cfg.public_address = a.trim().to_string();
    }
    if args["accept_eula"].as_bool() == Some(true) {
        accept_eula(dir)?;
    }
    if let Some(map) = args["properties"].as_object() {
        for (k, v) in map {
            if k.contains(['\n', '=']) {
                continue;
            }
            let val = match v {
                Value::String(s) => s.clone(),
                Value::Null => continue,
                other => other.to_string(),
            };
            if k == "server-port" {
                if let Ok(p) = val.parse::<u16>() {
                    cfg.port = p;
                }
                if cfg.is_docker() {
                    continue;
                }
            }
            props.push((k.clone(), val));
        }
    }
    if !props.is_empty() {
        set_properties(dir, &props)?;
    }
    cfg.save()?;
    let mut st = status_json(&cfg, 0);
    st["saved"] = json!(true);
    st["restartNeeded"] = json!(handle(dir).is_running());
    Ok(st)
}

// ---------------------------------------------------------------------------------------------
// Play without a server: e4mc
// ---------------------------------------------------------------------------------------------

fn has_jar_like(mods_dir: &Path, word: &str) -> bool {
    let w = word.to_lowercase().replace(['-', '_', ' '], "");
    files_in(mods_dir).iter().any(|f| {
        let l = f.to_lowercase().replace(['-', '_', ' '], "");
        l.ends_with(".jar") && l.contains(&w)
    })
}

fn newest_version_for(project: &str, mc: &str, loader: &str) -> Option<Value> {
    let url = format!(
        "{}/project/{}/version?loaders={}&game_versions={}",
        modrinth::API,
        http::url_encode(project),
        http::url_encode(&format!("[\"{loader}\"]")),
        http::url_encode(&format!("[\"{mc}\"]"))
    );
    http::get_json(&url).ok()?.as_array()?.first().cloned()
}

/// Put the e4mc mod (and what it needs) in a profile's mods folder: the host opens a
/// singleplayer world to LAN and gets an address friends can join from anywhere.
pub fn install_lan_mod(mods_dir: &Path, mc: &str, loader: &str) -> Result<Value, String> {
    let loader = loader.to_lowercase();
    if !["fabric", "quilt", "forge", "neoforge"].contains(&loader.as_str()) {
        return Err("O e4mc precisa de um perfil com Fabric, Quilt, Forge ou NeoForge.".into());
    }
    std::fs::create_dir_all(mods_dir).map_err(|e| e.to_string())?;
    let dir_s = mods_dir.to_string_lossy().to_string();
    let mut installed = vec![];
    let mut already = vec![];
    if has_jar_like(mods_dir, LAN_MOD_PROJECT) {
        already.push(LAN_MOD_PROJECT.to_string());
    } else {
        let v = newest_version_for(LAN_MOD_PROJECT, mc, &loader).ok_or_else(|| format!("O e4mc ainda não tem versão para {loader} {mc}."))?;
        modrinth::download(v["id"].as_str().unwrap_or(""), &dir_s, ".jar")?;
        installed.push(format!("e4mc {}", v["version_number"].as_str().unwrap_or("")));
        for d in v["dependencies"].as_array().cloned().unwrap_or_default() {
            if d["dependency_type"].as_str() != Some("required") {
                continue;
            }
            let Some(pid) = d["project_id"].as_str() else { continue };
            let proj = http::get_json(&format!("{}/project/{pid}", modrinth::API)).ok();
            let slug = proj.as_ref().and_then(|p| p["slug"].as_str()).unwrap_or(pid).to_string();
            if has_jar_like(mods_dir, &slug) {
                already.push(slug);
                continue;
            }
            if let Some(dv) = newest_version_for(pid, mc, &loader) {
                if modrinth::download(dv["id"].as_str().unwrap_or(""), &dir_s, ".jar").is_ok() {
                    installed.push(slug);
                }
            }
        }
    }
    Ok(json!({
        "success": true,
        "installed": installed,
        "alreadyThere": already,
        "modsFolder": dir_s,
        "friendsNeedTheMod": false,
        "howToPlay": "1) Abra o Minecraft com este perfil e entre no seu mundo. 2) Aperte Esc > \"Abrir para LAN\" > \"Iniciar mundo em LAN\". 3) O chat mostra um endereço (termina em e4mc.link): clique para copiar e mande para os amigos. 4) Eles usam Multijogador > Conexão direta com esse endereço e o mesmo modpack. O mundo só fica aberto enquanto você estiver jogando.",
    }))
}

// ---------------------------------------------------------------------------------------------
// Playit (tunnel for CGNAT) and starting with the computer
// ---------------------------------------------------------------------------------------------

pub fn playit_installed() -> bool {
    let mut paths: Vec<PathBuf> = vec![];
    #[cfg(windows)]
    {
        for v in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(p) = std::env::var(v) {
                paths.push(PathBuf::from(&p).join("playit_gg").join("bin").join("playit.exe"));
                paths.push(PathBuf::from(&p).join("playit_gg").join("playit.exe"));
                paths.push(PathBuf::from(&p).join("Programs").join("playit_gg").join("bin").join("playit.exe"));
            }
        }
    }
    #[cfg(not(windows))]
    {
        for p in ["/Applications/playit.app", "/Applications/Playit.app", "/usr/local/bin/playit", "/opt/homebrew/bin/playit", "/usr/local/bin/playitd", "/opt/playit/playit", "/usr/bin/playit"] {
            paths.push(PathBuf::from(p));
        }
    }
    paths.iter().any(|p| p.exists())
}

/// Download Playit's official installer and open it (it sets up a background service that
/// starts with the computer).
pub fn install_playit(progress: &dyn Fn(String)) -> Result<Value, String> {
    let rel = http::get_json(PLAYIT_RELEASES).map_err(|e| format!("Não consegui ver a versão do Playit: {e}"))?;
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let pick = |f: &dyn Fn(&str) -> bool| assets.iter().find(|a| f(&a["name"].as_str().unwrap_or("").to_lowercase())).cloned();
    let asset = if cfg!(windows) {
        pick(&|n| n.ends_with("-signed.msi") && n.contains("x86_64")).or_else(|| pick(&|n| n.ends_with(".msi") && n.contains("x86_64"))).or_else(|| pick(&|n| n.ends_with(".msi")))
    } else if cfg!(target_os = "macos") {
        pick(&|n| n.ends_with(".pkg"))
    } else {
        None
    };
    let Some(asset) = asset else {
        open_url(&format!("{PLAYIT_SITE}/download"));
        return Ok(json!({"started": false, "openedSite": true, "note": "Abri a página de download do Playit."}));
    };
    let name = asset["name"].as_str().unwrap_or("playit-installer").to_string();
    let url = asset["browser_download_url"].as_str().ok_or("O Playit não tem link de download.")?;
    let dest = std::env::temp_dir().join("Packpilot").join(&name);
    progress(format!("Baixando o instalador oficial do Playit ({name})…"));
    http::download_to(url, &dest)?;
    #[cfg(windows)]
    {
        quiet(Command::new("msiexec").arg("/i").arg(&dest)).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(&dest).spawn().map_err(|e| e.to_string())?;
    }
    Ok(json!({
        "started": true,
        "installer": name,
        "version": rel["tag_name"],
        "next": "Siga o instalador. Depois ele abre o site do Playit: entre (ou crie uma conta grátis), ligue este computador ao Playit e crie um túnel \"Minecraft Java\" apontando para 127.0.0.1 e a porta do servidor. O endereço que aparece (termina em joinmc.link ou parecido) é o que os amigos usam. Cole esse endereço na página Servidor.",
    }))
}

pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        let _ = quiet(Command::new("rundll32").args(["url.dll,FileProtocolHandler", url])).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

#[cfg(target_os = "macos")]
fn launch_agent_path() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join("Library/LaunchAgents/app.packpilot.plist")
}

/// Whether Packpilot opens when the person logs in (so servers marked "start with the app" come
/// back after a restart of the computer).
pub fn launch_at_login() -> bool {
    #[cfg(windows)]
    {
        return quiet(Command::new("reg").args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "Packpilot"]))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
    }
    #[cfg(target_os = "macos")]
    {
        return launch_agent_path().is_file();
    }
    #[allow(unreachable_code)]
    false
}

pub fn set_launch_at_login(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let out = if on {
            quiet(Command::new("reg").args(["add", key, "/v", "Packpilot", "/t", "REG_SZ", "/d", &format!("\"{}\"", exe.display()), "/f"])).output()
        } else {
            quiet(Command::new("reg").args(["delete", key, "/v", "Packpilot", "/f"])).output()
        }
        .map_err(|e| e.to_string())?;
        if !out.status.success() && on {
            return Err("O Windows não deixou registrar o Packpilot para abrir junto.".into());
        }
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let p = launch_agent_path();
        if on {
            let plist = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>app.packpilot</string><key>ProgramArguments</key><array><string>{}</string></array><key>RunAtLoad</key><true/></dict></plist>\n",
                exe.display()
            );
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&p, plist).map_err(|e| e.to_string())?;
        } else {
            let _ = std::fs::remove_file(&p);
        }
        return Ok(());
    }
    #[allow(unreachable_code)]
    {
        let _ = (on, exe);
        Err("Abrir junto com o computador só funciona no Windows e no Mac.".into())
    }
}

// ---------------------------------------------------------------------------------------------
// Tool entry points (the AI uses these)
// ---------------------------------------------------------------------------------------------

pub fn tool_list_servers() -> Value {
    let servers: Vec<Value> = list_servers().iter().map(|c| status_json(c, 0)).collect();
    json!({"servers": servers, "serversFolder": servers_root().to_string_lossy(), "computerRamGb": total_ram_gb()})
}

pub fn tool_server_status(args: &Value) -> Result<Value, String> {
    let cfg = server_or_err(args)?;
    Ok(status_json(&cfg, args["log_lines"].as_u64().unwrap_or(60).min(400) as usize))
}

pub fn tool_control_server(args: &Value) -> Result<Value, String> {
    let cfg = server_or_err(args)?;
    let action = args["action"].as_str().unwrap_or("");
    match action {
        "start" => start_server(&cfg.dir)?,
        "stop" => stop_server(&cfg.dir)?,
        "restart" => {
            let d = cfg.dir.clone();
            std::thread::spawn(move || {
                let _ = restart_server(&d);
            });
        }
        "command" => send_command(&cfg.dir, args["command"].as_str().unwrap_or(""))?,
        other => return Err(format!("Ação \"{other}\" não existe: use start, stop, restart ou command.")),
    }
    // Give it a moment so the reply shows the first lines.
    std::thread::sleep(Duration::from_millis(if action == "command" { 1200 } else { 2500 }));
    let mut st = status_json(&cfg, if action == "command" { 15 } else { 25 });
    st["action"] = json!(action);
    Ok(st)
}

pub fn tool_edit_server(args: &Value) -> Result<Value, String> {
    let cfg = server_or_err(args)?;
    edit_settings(&cfg.dir, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_versions_ram_and_console_parsing() {
        assert_eq!(java_major_for("1.21.1"), 21);
        assert_eq!(java_major_for("1.20.5"), 21);
        assert_eq!(java_major_for("1.20.4"), 17);
        assert_eq!(java_major_for("1.18.2"), 17);
        assert_eq!(java_major_for("1.16.5"), 8);
        assert_eq!(java_major_for("26.1"), 25);
        assert_eq!(parse_java_version("openjdk version \"17.0.9\" 2023-10-17"), Some(17));
        assert_eq!(parse_java_version("java version \"1.8.0_381\""), Some(8));
        // A 24 GB Mac used only as host can give a big pack 10 GB; a 16 GB PC also used to play keeps 10 for itself.
        assert_eq!(recommended_ram_gb(24, 300, true), 10);
        assert_eq!(recommended_ram_gb(16, 300, false), 6);
        assert_eq!(recommended_ram_gb(8, 0, false), 2);

        let h = Handle::new();
        parse_line(&h, "[12:00:01] [Server thread/INFO]: Done (4.321s)! For help, type \"help\"");
        assert_eq!(h.state(), State::Online);
        parse_line(&h, "[12:00:05] [Server thread/INFO]: Steve joined the game");
        parse_line(&h, "[12:00:06] [Server thread/INFO]: Alex joined the game");
        parse_line(&h, "[12:00:09] [Server thread/INFO]: Steve left the game");
        assert_eq!(h.players(), vec!["Alex".to_string()]);
        parse_line(&h, "[12:01:00] [Server thread/INFO]: There are 2 of a max of 20 players online: Alex, Bia");
        assert_eq!(h.players(), vec!["Alex".to_string(), "Bia".to_string()]);
        parse_line(&h, "[12:01:00] [Server thread/WARN]: **** FAILED TO BIND TO PORT!");
        assert!(h.hint().unwrap().contains("porta"));
        assert_eq!(strip_ansi("\u{1b}[32mOK\u{1b}[0m\r"), "OK");
    }

    #[test]
    fn properties_edit_keeps_other_lines_and_compose_maps_port() {
        let dir = std::env::temp_dir().join(format!("packpilot-hosting-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.properties"), "#Minecraft server properties\nmotd=Old\nmax-players=10\n").unwrap();
        set_properties(&dir, &[("motd".into(), "Novo".into()), ("pvp".into(), "false".into())]).unwrap();
        let text = std::fs::read_to_string(dir.join("server.properties")).unwrap();
        assert!(text.starts_with("#Minecraft server properties\nmotd=Novo\nmax-players=10\n"));
        assert_eq!(get_property(&dir, "pvp").as_deref(), Some("false"));
        assert!(!eula_accepted(&dir));
        accept_eula(&dir).unwrap();
        assert!(eula_accepted(&dir));
        let cfg = ServerCfg { name: "Meu Server".into(), dir: dir.clone(), mode: "docker".into(), mc_version: "1.20.1".into(), loader: "fabric".into(), port: 25570, ram_gb: 6, ..Default::default() };
        let y = compose_yaml(&cfg);
        assert!(y.contains("\"25570:25565\""));
        assert!(y.contains("itzg/minecraft-server:java17"));
        assert!(y.contains("EULA: \"TRUE\""));
        assert!(y.contains("MEMORY: \"6G\""));
        assert!(y.contains("TYPE: \"FABRIC\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
