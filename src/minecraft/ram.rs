use super::*;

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

pub(super) fn norm_path_str(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/")
}

pub(super) fn find_official_mc_dir(env: &Env, game_dir: &Path) -> Option<PathBuf> {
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

pub(super) fn find_prism_instance_dir(game_dir: &Path) -> Option<PathBuf> {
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

pub(super) fn find_modrinth_app_db(game_dir: &Path) -> Option<PathBuf> {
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
pub(super) fn update_prism_instance_cfg_memory(cfg_path: &Path, display_name: Option<&str>, ram_mb: u64) -> Result<(), String> {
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
