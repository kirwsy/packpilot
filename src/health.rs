//! Modpack health & FPS checker: inspects installed `.jar` metadata (including nested jars),
//! detects duplicate mods, missing required dependencies, incompatible/conflicting mods,
//! wrong-loader jars, missing shader loader, and suggests FPS optimization mods.

use crate::minecraft;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct VersionConflict {
    pub owner: String,
    pub dependency: String,
    pub required: String,
    pub installed: String,
}

impl VersionConflict {
    pub fn message(&self) -> String {
        crate::i18n::fmt!("{} requer {} {}. Versão instalada: {}.",
            "{} requires {} {}. Installed version: {}.",
            self.owner, self.dependency, self.required, self.installed)
    }
}

#[derive(Clone, Debug, Default)]
pub struct HealthReport {
    pub version_conflicts: Vec<VersionConflict>,
    pub score: u8,
    pub mod_count: usize,
    pub disabled_count: usize,
    pub loader: String,
    pub issues: Vec<String>,
    pub warnings: Vec<String>,
    pub fps_suggestions: Vec<(String, String)>, // (mod name, short Portuguese reason)
    pub summary: String,
    /// Required libraries that aren't installed: (mod that needs it, missing mod id).
    pub missing: Vec<(String, String)>,
}

impl HealthReport {
    pub fn to_json(&self) -> Value {
        json!({
            "score": self.score,
            "modCount": self.mod_count,
            "disabledCount": self.disabled_count,
            "loader": self.loader,
            "issues": self.issues,
            "versionConflicts": self.version_conflicts,
            "warnings": self.warnings,
            "fpsSuggestions": self.fps_suggestions.iter().map(|(m, r)| json!({"mod": m, "reason": r})).collect::<Vec<_>>(),
            "summary": self.summary,
            "missingLibraries": self.missing.iter().map(|(o, d)| json!({"neededBy": o, "modId": d})).collect::<Vec<_>>(),
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct JarMeta {
    pub version: String,
    pub ranges: Vec<(String,String,bool)>,
    pub file: String,
    pub mod_ids: Vec<String>,
    pub provides: Vec<String>,
    pub nested_ids: Vec<String>,
    pub depends: Vec<String>,
    /// Required ids from fabric.mod.json only (a jar for both loaders lists different ones).
    pub fabric_depends: Vec<String>,
    /// Required ids from mods.toml / neoforge.mods.toml only.
    pub forge_depends: Vec<String>,
    pub breaks: Vec<String>,
    /// Fabric "conflicts" is advisory, unlike "breaks".
    pub conflicts: Vec<String>,
    pub has_fabric: bool,
    pub has_forge: bool,
    pub has_neoforge: bool,
    pub client_only: bool,
    /// Lowest NeoForge version this jar asks for (from its `neoforge` dependency range).
    pub neoforge_min: Option<String>,
}

// Only report a mismatch for simple, fully numeric predicates we understand.
fn accepts_version(version:&str, rule:&str)->Option<bool>{
    let parse=|s:&str|->Option<Vec<u64>>{
        let mut parts=s.trim().split('.').map(|n|n.parse::<u64>().ok()).collect::<Option<Vec<_>>>()?;
        while parts.last()==Some(&0){parts.pop();}
        Some(parts)
    };
    let actual=parse(version)?;
    let r=rule.trim();
    if (r.starts_with('[')||r.starts_with('(')) && (r.ends_with(']')||r.ends_with(')')){
        let (lo,hi)=r[1..r.len()-1].split_once(',')?;
        let low=lo.is_empty() || if r.starts_with('['){actual>=parse(lo)?}else{actual>parse(lo)?};
        let high=hi.is_empty() || if r.ends_with(']'){actual<=parse(hi)?}else{actual<parse(hi)?};
        return Some(low && high);
    }
    for op in [">=","<=",">","<","="]{
        if let Some(n)=r.strip_prefix(op){
            let wanted=parse(n)?;
            return Some(match op{">="=>actual>=wanted,"<="=>actual<=wanted,">"=>actual>wanted,"<"=>actual<wanted,_=>actual==wanted});
        }
    }
    None
}

#[test]
fn handles_simple_required_library_versions_conservatively(){
    assert_eq!(accepts_version("1.2.0",">=1.2"),Some(true));
    assert_eq!(accepts_version("1.9","[1.10,2)"),Some(false));
    assert_eq!(accepts_version("2.0","[1.10,2)"),Some(false));
    assert_eq!(accepts_version("2.0-beta","[1.10,2)"),None);
}

fn ver_key(v: &str) -> Vec<u32> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect()
}

impl JarMeta {
    /// The dependencies that matter for a pack's loader: a jar made for both Fabric and Forge
    /// carries both lists, and only the one its loader reads counts.
    pub fn depends_for(&self, loader: &str) -> &[String] {
        match loader {
            "fabric" | "quilt" if self.has_fabric => &self.fabric_depends,
            "forge" | "neoforge" if self.has_forge || self.has_neoforge => &self.forge_depends,
            _ => &self.depends,
        }
    }
}

pub const BUILTIN_IDS: &[&str] = &[
    "minecraft", "java", "fabricloader", "fabric", "fabric-loader", "forge", "neoforge",
    "fml", "fmlcore", "quilt_loader", "mixinextras", "lowcodelanguage", "javafml",
];

/// Parse JSON the way Fabric Loader does: many real `fabric.mod.json` files have raw line
/// breaks or tabs inside strings, `//` comments or trailing commas, which Fabric accepts but a
/// strict parser refuses. Refusing them made installed mods look missing.
pub fn lenient_json(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return Some(v);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let (mut i, mut in_str, mut esc) = (0usize, false, false);
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            if esc {
                esc = false;
                out.push(c);
            } else if c == '\\' {
                esc = true;
                out.push(c);
            } else if c == '"' {
                in_str = false;
                out.push(c);
            } else if (c as u32) < 0x20 {
                match c {
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    _ => out.push_str(&format!("\\u{:04x}", c as u32)),
                }
            } else {
                out.push(c);
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            ',' => {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if !matches!(chars.get(j), Some('}') | Some(']')) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    serde_json::from_str::<Value>(&out).ok()
}

/// Fabric Loader's `config/fabric_loader_dependencies.json`: a pack can drop (`-depends`), add
/// (`+depends`) or replace (`depends`) what a mod requires. Ready-made packs use it to silence
/// requirements they don't need, so those must not be reported as missing.
fn apply_fabric_dependency_overrides(game_dir: &Path, jars: &mut [JarMeta]) -> usize {
    let Some(v) = std::fs::read_to_string(game_dir.join("config").join("fabric_loader_dependencies.json"))
        .ok()
        .and_then(|t| lenient_json(&t))
    else {
        return 0;
    };
    let Some(ov) = v["overrides"].as_object() else { return 0 };
    let mut changed = 0;
    for j in jars.iter_mut() {
        for (modid, rules) in ov {
            let modid = modid.to_lowercase();
            if !j.mod_ids.contains(&modid) {
                continue;
            }
            let keys = |k: &str| -> Vec<String> {
                rules[k].as_object().map(|o| o.keys().map(|s| s.to_lowercase()).collect()).unwrap_or_default()
            };
            if rules.get("depends").is_some() {
                let new = keys("depends");
                j.fabric_depends = new.clone();
                j.depends = new;
                changed += 1;
            }
            for d in keys("-depends") {
                j.fabric_depends.retain(|x| x != &d);
                j.depends.retain(|x| x != &d);
                changed += 1;
            }
            for d in keys("+depends") {
                if !j.fabric_depends.contains(&d) {
                    j.fabric_depends.push(d.clone());
                }
                if !j.depends.contains(&d) {
                    j.depends.push(d);
                }
                changed += 1;
            }
            for d in keys("-conflicts") {
                j.conflicts.retain(|x| x != &d);
            }
            for d in keys("-breaks") {
                j.breaks.retain(|x| x != &d);
            }
        }
    }
    changed
}

fn parse_fabric_json(text: &str, meta: &mut JarMeta) {
    let Some(v) = lenient_json(text) else { return };
    meta.has_fabric = true;
    meta.version = v["version"].as_str().unwrap_or_default().to_string();
    if let Some(id) = v["id"].as_str().filter(|s| !s.is_empty()) {
        meta.mod_ids.push(id.to_lowercase());
    }
    if let Some(arr) = v["provides"].as_array() {
        for p in arr {
            if let Some(id) = p.as_str().filter(|s| !s.is_empty()) {
                meta.provides.push(id.to_lowercase());
            }
        }
    }
    if v["environment"].as_str() == Some("client") {
        meta.client_only = true;
    }
    if let Some(deps) = v["depends"].as_object() {
        for (k, rule) in deps {
            if let Some(range)=rule.as_str(){meta.ranges.push((k.to_lowercase(),range.into(),true));}
            meta.depends.push(k.to_lowercase());
            meta.fabric_depends.push(k.to_lowercase());
        }
    }
    // Only "breaks every version" counts as a conflict: most entries name old versions only
    // (e.g. "sodium": "<0.5.0"), which the installed copy usually isn't.
    let any_version = |v: &Value| match v {
        Value::String(s) => s.trim() == "*" || s.trim().is_empty(),
        Value::Array(a) => a.iter().any(|x| x.as_str().map(|s| s.trim() == "*").unwrap_or(false)),
        _ => false,
    };
    for key in ["breaks", "conflicts"] {
        if let Some(brk) = v[key].as_object() {
            for (k, range) in brk {
                if any_version(range) {
                    if key == "conflicts" {
                        meta.conflicts.push(k.to_lowercase());
                    } else {
                        meta.breaks.push(k.to_lowercase());
                    }
                }
            }
        }
    }
}

fn parse_forge_toml(text: &str, is_neoforge: bool, meta: &mut JarMeta) {
    if is_neoforge {
        meta.has_neoforge = true;
    } else {
        meta.has_forge = true;
    }
    let mut section = "";
    let mut kv: HashMap<String, String> = HashMap::new();
    let flush = |sec: &str, kv: &mut HashMap<String, String>, meta: &mut JarMeta| {
        if sec == "mods" {
            if meta.version.is_empty() { meta.version = kv.get("version").cloned().unwrap_or_default(); }
            if let Some(id) = kv.get("modId").filter(|s| !s.is_empty() && !s.contains("${")) {
                let id = id.to_lowercase();
                if !meta.mod_ids.contains(&id) {
                    meta.mod_ids.push(id);
                }
            }
        } else if sec == "dep" {
            if let Some(id) = kv.get("modId").filter(|s| !s.is_empty() && !s.contains("${")) {
                let id = id.to_lowercase();
                let dtype = kv.get("type").map(|s| s.to_lowercase()).unwrap_or_default();
                let mandatory = kv.get("mandatory").map(|s| s == "true").unwrap_or(false) || dtype == "required";
                if id == "neoforge" && mandatory {
                    let range = kv.get("versionRange").cloned().unwrap_or_default();
                    let low = range.trim_start_matches(|c| c == '[' || c == '(').split(',').next().unwrap_or("").trim().to_string();
                    if low.chars().next().map_or(false, |c| c.is_ascii_digit()) {
                        meta.neoforge_min = Some(low);
                    }
                }
                if dtype == "incompatible" {
                    // like Fabric: only an "all versions" range counts as a conflict
                    let range = kv.get("versionRange").map(|s| s.replace(' ', "")).unwrap_or_default();
                    if range.is_empty() || range == "*" || range == "[0,)" || range == "(,)" || range == "[,)" {
                        meta.breaks.push(id);
                    }
                } else if mandatory {
                    meta.depends.push(id.clone());
                    if let Some(range)=kv.get("versionRange"){meta.ranges.push((id.clone(),range.clone(),false));}
                    meta.forge_depends.push(id);
                }
            }
        }
        kv.clear();
    };
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("clientSideOnly") && line.contains("true") {
            meta.client_only = true;
        }
        if line.starts_with("[[") {
            flush(section, &mut kv, meta);
            section = if line.starts_with("[[mods]]") {
                "mods"
            } else if line.starts_with("[[dependencies") {
                "dep"
            } else {
                ""
            };
            continue;
        }
        if line.starts_with('[') {
            flush(section, &mut kv, meta);
            section = "";
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let val = v.trim().trim_matches('"').trim_matches('\'').trim().to_string();
            kv.insert(k.trim().to_string(), val);
        }
    }
    flush(section, &mut kv, meta);
}

pub fn read_jar_meta(path: &Path) -> Option<JarMeta> {
    crate::storage::jar_cache::get_or_parse(path, parse_jar_meta_uncached)
}

pub(crate) fn parse_jar_meta_uncached(path: &Path) -> Option<JarMeta> {
    let file = path.file_name()?.to_string_lossy().to_string();
    let f = std::fs::File::open(path).ok()?;
    let mut za = zip::ZipArchive::new(f).ok()?;
    let mut meta = JarMeta { file, ..Default::default() };

    if let Ok(entry) = za.by_name("fabric.mod.json") {
        let mut s = String::new();
        if entry.take(512 * 1024).read_to_string(&mut s).is_ok() {
            parse_fabric_json(&s, &mut meta);
        }
    }
    if let Ok(entry) = za.by_name("META-INF/neoforge.mods.toml") {
        let mut s = String::new();
        if entry.take(512 * 1024).read_to_string(&mut s).is_ok() {
            parse_forge_toml(&s, true, &mut meta);
        }
    }
    if let Ok(entry) = za.by_name("META-INF/mods.toml") {
        let mut s = String::new();
        if entry.take(512 * 1024).read_to_string(&mut s).is_ok() {
            parse_forge_toml(&s, false, &mut meta);
        }
    }

    // Collect nested jar mod IDs so jar-in-jar dependencies aren't flagged as missing
    // Read the central directory once. Opening every texture/class entry to read its
    // name adds hundreds of thousands of disk seeks on large packs.
    let nested: Vec<String> = za.file_names().filter(|raw| {
        if !raw.ends_with(".jar") { return false; }
        let name = raw.replace('\\', "/");
        name.starts_with("META-INF/jars/") || name.starts_with("META-INF/jarjar/")
    }).map(str::to_owned).collect();
    for name in nested {
        let Ok(mut e) = za.by_name(&name) else { continue };
        if e.size() > 32 * 1024 * 1024 {
            continue;
        }
        let mut buf = vec![];
        if e.read_to_end(&mut buf).is_ok() {
            if let Ok(mut nza) = zip::ZipArchive::new(std::io::Cursor::new(buf)) {
                let mut sub = JarMeta::default();
                if let Ok(f) = nza.by_name("fabric.mod.json") {
                    let mut s = String::new();
                    if f.take(256 * 1024).read_to_string(&mut s).is_ok() {
                        parse_fabric_json(&s, &mut sub);
                    }
                }
                for tp in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
                    if let Ok(f) = nza.by_name(tp) {
                        let mut s = String::new();
                        if f.take(256 * 1024).read_to_string(&mut s).is_ok() {
                            parse_forge_toml(&s, tp.contains("neoforge"), &mut sub);
                        }
                    }
                }
                meta.nested_ids.extend(sub.mod_ids);
                meta.nested_ids.extend(sub.provides);
            }
        }
    }
    Some(meta)
}

/// Inspect a modpack folder and produce a plain-language health & FPS report.
pub fn check_modpack_health(game_dir: &Path, loader_hint: Option<&str>) -> HealthReport {
    inspect_pack(game_dir,loader_hint,&mut Vec::new())
}

/// Reuse the parsed metadata when the caller also needs a dependency graph.
pub fn inspect_pack(game_dir:&Path,loader_hint:Option<&str>,parsed:&mut Vec<JarMeta>)->HealthReport {
    let mods_dir = game_dir.join("mods");
    let mut jars: Vec<JarMeta> = vec![];
    let mut disabled_count = 0usize;
    if let Ok(rd) = std::fs::read_dir(&mods_dir) {
        let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        paths.sort();
        for p in paths {
            let low = p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if low.ends_with(".jar") {
                if let Some(m) = read_jar_meta(&p) {
                    jars.push(m);
                }
            } else if low.ends_with(".jar.disabled") {
                disabled_count += 1;
            }
        }
        crate::storage::jar_cache::flush();
    }

    let fabric_n = jars.iter().filter(|j| j.has_fabric).count();
    let neo_n = jars.iter().filter(|j| j.has_neoforge).count();
    let forge_n = jars.iter().filter(|j| j.has_forge && !j.has_neoforge).count();
    let loader = loader_hint
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if fabric_n >= neo_n && fabric_n >= forge_n && fabric_n > 0 {
                "fabric".into()
            } else if neo_n >= forge_n && neo_n > 0 {
                "neoforge".into()
            } else if forge_n > 0 {
                "forge".into()
            } else {
                String::new()
            }
        });
    if loader == "fabric" || loader == "quilt" {
        apply_fabric_dependency_overrides(game_dir, &mut jars);
    }

    let mut all_present: HashSet<String> = HashSet::new();
    let mut id_to_files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for j in &jars {
        for id in &j.mod_ids {
            all_present.insert(id.clone());
            id_to_files.entry(id.clone()).or_default().push(j.file.clone());
        }
        for id in &j.provides {
            all_present.insert(id.clone());
        }
        for id in &j.nested_ids {
            all_present.insert(id.clone());
        }
    }
    // Fabric API provides both `fabric-api` and `fabric`
    if all_present.contains("fabric-api") {
        all_present.insert("fabric".into());
    }
    if all_present.contains("fabric") {
        all_present.insert("fabric-api".into());
    }

    let mut issues: Vec<String> = vec![];
    let mut warnings: Vec<String> = vec![];
    let mut version_conflicts = Vec::new();

    for jar in &jars {
        for (id,range,fabric) in &jar.ranges {
            if *fabric != matches!(loader.as_str(),"fabric"|"quilt") || !jar.depends_for(&loader).contains(id){continue;}
            if let Some(lib)=jars.iter().find(|j|j.mod_ids.len()==1 && j.mod_ids.contains(id)) {
                if accepts_version(&lib.version,range)==Some(false){
                    let conflict = VersionConflict { owner: jar.file.clone(), dependency: id.clone(),
                        required: range.clone(), installed: lib.version.clone() };
                    issues.push(conflict.message());
                    version_conflicts.push(conflict);
                }
            }
        }
    }
    // 1. Duplicate mod IDs
    for (id, files) in &id_to_files {
        if files.len() > 1 && !BUILTIN_IDS.contains(&id.as_str()) {
            issues.push(crate::i18n::fmt!("Mod duplicado \"{id}\": aparece em {} arquivos ({}). Remova a cópia mais antiga.", "Duplicate mod \"{id}\" in {} files ({}). Remove the older copy.", files.len(), files.join(", ")));
        }
    }

    // 2. Wrong-loader jars
    for j in &jars {
        if loader == "fabric" && !j.has_fabric && (j.has_forge || j.has_neoforge) {
            issues.push(crate::i18n::fmt!("\"{}\" é de Forge/NeoForge, mas este perfil usa Fabric.", "\"{}\" requires Forge/NeoForge. This profile uses Fabric.", j.file));
        } else if (loader == "forge" || loader == "neoforge") && j.has_fabric && !j.has_forge && !j.has_neoforge {
            issues.push(crate::i18n::fmt!("\"{}\" é de Fabric, mas este perfil usa {}.", "\"{}\" requires Fabric. This profile uses {}.", j.file, if loader == "neoforge" { "NeoForge" } else { "Forge" }));
        }
    }

    // 3. Missing required dependencies
    let mut missing_reported: BTreeSet<(String, String)> = BTreeSet::new();
    for j in &jars {
        let owner = j.mod_ids.first().cloned().unwrap_or_else(|| j.file.clone());
        for dep in j.depends_for(&loader) {
            if BUILTIN_IDS.contains(&dep.as_str()) || dep.starts_with("fabric-") && all_present.contains("fabric-api") {
                continue;
            }
            if !all_present.contains(dep) && missing_reported.insert((owner.clone(), dep.clone())) {
                issues.push(crate::i18n::fmt!("Biblioteca faltando: \"{owner}\" precisa de \"{dep}\", que não está instalado.", "Missing library: \"{owner}\" requires \"{dep}\"."));
            }
        }
    }

    // 4. Declared incompatibilities + well-known conflict pairs
    let mut conflict_seen: BTreeSet<(String, String)> = BTreeSet::new();
    for j in &jars {
        let owner = j.mod_ids.first().cloned().unwrap_or_else(|| j.file.clone());
        if matches!(loader.as_str(), "fabric" | "quilt") {
            for other in &j.conflicts {
                if other != &owner && all_present.contains(other) && !j.breaks.contains(other) {
                    warnings.push(crate::i18n::fmt!("{owner} declara possível incompatibilidade com {other}. É um aviso do Fabric.", "{owner} reports a potential incompatibility with {other}. This is a Fabric warning."));
                }
            }
        }
        for brk in &j.breaks {
            if brk != &owner && all_present.contains(brk) && !BUILTIN_IDS.contains(&brk.as_str()) {
                let pair = if owner < *brk { (owner.clone(), brk.clone()) } else { (brk.clone(), owner.clone()) };
                if conflict_seen.insert(pair) {
                    issues.push(crate::i18n::fmt!("Conflito declarado: \"{owner}\" é incompatível com \"{brk}\".", "Declared conflict: \"{owner}\" is incompatible with \"{brk}\"."));
                }
            }
        }
    }
    let known_conflicts: &[(&str, &str, &str)] = &[
        ("optifine", "sodium", "OptiFine e Sodium não funcionam juntos — remova o OptiFine."),
        ("optifine", "iris", "OptiFine e Iris conflitam — use Iris + Sodium."),
        ("optifine", "embeddium", "OptiFine e Embeddium conflitam — remova o OptiFine."),
        ("sodium", "embeddium", "Sodium e Embeddium fazem a mesma coisa e travam se ficarem juntos."),
        ("rubidium", "embeddium", "Rubidium e Embeddium são incompatíveis — mantenha só o Embeddium."),
        ("lithium", "canary", "Lithium e Canary fazem a mesma otimização e conflitam."),
        ("lithium", "radium", "Lithium e Radium fazem a mesma otimização e conflitam."),
    ];
    for (a, b, msg) in known_conflicts {
        if all_present.contains(*a) && all_present.contains(*b) {
            issues.push(if crate::i18n::ui_language() == crate::i18n::Lang::En {
                format!("Known conflict between {a} and {b}. Choose one of these mods.")
            } else { (*msg).to_string() });
        }
    }

    // 5. NeoForge 21.1.262+ + Forgified Fabric API < 0.116.15 custom_payload crash check
    let prism_mmc = game_dir.parent().map(|p| p.join("mmc-pack.json")).filter(|p| p.is_file());
    let detected_nf_ver = prism_mmc.and_then(|p| {
        let raw = std::fs::read_to_string(p).ok()?;
        let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
        v["components"]
            .as_array()?
            .iter()
            .find(|c| c["uid"].as_str() == Some("net.neoforged"))
            .and_then(|c| c["version"].as_str())
            .map(|s| s.to_string())
    });
    if let Some((_nf_ver, why)) = minecraft::detect_neoforge_ffapi_issue(
        game_dir,
        Some(if loader.is_empty() { "neoforge" } else { loader.as_str() }),
        detected_nf_ver.as_deref(),
    ) {
        issues.push(format!("{why} Clique em ▶ Jogar no Packpilot para ajustar automaticamente para NeoForge 21.1.234."));
    }

    // 5b. A mod asks for a newer NeoForge than the profile has (game stops at load)
    if let Some(have) = detected_nf_ver.as_deref() {
        let mut worst: Option<(&str, &str)> = None;
        for j in &jars {
            if let Some(min) = j.neoforge_min.as_deref() {
                if ver_key(min) > ver_key(have) && worst.map_or(true, |(_, m)| ver_key(min) > ver_key(m)) {
                    worst = Some((j.file.as_str(), min));
                }
            }
        }
        if let Some((file, min)) = worst {
            issues.push(format!(
                "\"{file}\" exige NeoForge {min} ou mais novo, mas este perfil usa {have}, e o jogo não abre. Atualize o NeoForge para {min} (ou outra versão até 21.1.261) mantendo o mesmo Minecraft."
            ));
        }
    }

    // 6. Shaders installed without Iris / Oculus
    let (_, shader_files) = minecraft::list_files(&game_dir.join("shaderpacks").to_string_lossy(), ".zip");
    if !shader_files.is_empty() && !all_present.contains("iris") && !all_present.contains("oculus") {
        warnings.push(format!(
            "Você tem {} shader(s) instalados, mas falta o mod Iris (ou Oculus no Forge) para ativá-los.",
            shader_files.len()
        ));
    }

    // 6. FPS optimization suggestions
    let mut fps_suggestions: Vec<(String, String)> = vec![];
    if !jars.is_empty() || !loader.is_empty() {
        let has_renderer = all_present.contains("sodium") || all_present.contains("embeddium") || all_present.contains("rubidium");
        if !has_renderer {
            if loader == "forge" {
                fps_suggestions.push(("Embeddium".into(), "Aumenta muito o FPS no Forge (equivalente ao Sodium).".into()));
            } else {
                fps_suggestions.push(("Sodium".into(), "Maior ganho de FPS no Minecraft moderno.".into()));
            }
        }
        if !all_present.contains("ferritecore") {
            fps_suggestions.push(("FerriteCore".into(), "Reduz bastante o uso de memória RAM em modpacks.".into()));
        }
        if !all_present.contains("entityculling") {
            fps_suggestions.push(("Entity Culling".into(), "Para de desenhar monstros e baús escondidos atrás de paredes.".into()));
        }
        if loader != "forge" && !all_present.contains("lithium") && !all_present.contains("radium") {
            fps_suggestions.push(("Lithium".into(), "Deixa a física, mobs e ticks do mundo mais rápidos sem mudar o jogo.".into()));
        }
        if loader == "forge" && !all_present.contains("modernfix") {
            fps_suggestions.push(("ModernFix".into(), "Acelera o carregamento e reduz o uso de RAM no Forge.".into()));
        }
        if !all_present.contains("immediatelyfast") {
            fps_suggestions.push(("ImmediatelyFast".into(), "Acelera textos, partículas, baús e interface.".into()));
        }
    }

    // Hardware RAM advisory
    let specs = minecraft::system_specs();
    let ram_mb = specs["ramMb"].as_u64().unwrap_or(0);
    if ram_mb > 0 && ram_mb <= 8500 && jars.len() > 60 {
        warnings.push(format!(
            "Seu PC tem cerca de {} GB de RAM e este pack tem {} mods — usar FerriteCore e manter a distância de renderização entre 8 e 12 chunks ajuda muito.",
            (ram_mb + 512) / 1024,
            jars.len()
        ));
    }

    let penalty = (issues.len() * 25 + warnings.len() * 10 + fps_suggestions.len() * 4).min(95);
    let score = (100 - penalty) as u8;
    let summary = if issues.is_empty() && warnings.is_empty() && fps_suggestions.is_empty() {
        format!("Tudo ótimo! {} mod(s) analisados, nenhum conflito e otimização de FPS em dia.", jars.len())
    } else if issues.is_empty() {
        format!("Sem conflitos graves em {} mod(s), mas há {} dica(s) de FPS/atenção.", jars.len(), warnings.len() + fps_suggestions.len())
    } else {
        format!("Encontrados {} problema(s) em {} mod(s) que podem causar crash.", issues.len(), jars.len())
    };

    *parsed=jars;
    HealthReport {
        version_conflicts,
        score,
        mod_count: parsed.len(),
        disabled_count,
        loader,
        issues,
        warnings,
        fps_suggestions,
        summary,
        missing: missing_reported.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn dependency_requirement_is_not_a_loader_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir(&mods).unwrap();
        make_fabric_jar(&mods.join("CameraOverhaul-neoforge-1.jar"),
            json!({"id":"camera", "depends":{"cloth_config":">=16.0.0"}}));
        make_fabric_jar(&mods.join("cloth.jar"),json!({"id":"cloth_config","version":"15.0.140"}));
        let report = check_modpack_health(dir.path(),Some("fabric"));
        assert_eq!(report.version_conflicts.len(),1);
        let c = &report.version_conflicts[0];
        assert_eq!((&*c.dependency,&*c.required,&*c.installed),("cloth_config",">=16.0.0","15.0.140"));
        assert!(crate::packs::analyze_crash("", &report).is_empty());
        let hints = crate::packs::analyze_crash(&c.message(), &report);
        assert!(hints.iter().all(|h| !h.cause.contains("loader")));
    }

    fn make_fabric_jar(path: &Path, json_val: Value) {
        let f = std::fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(json_val.to_string().as_bytes()).unwrap();
        zw.finish().unwrap();
    }

    #[test]
    fn fabric_advisory_is_not_a_launch_blocker() {
        let root=std::env::temp_dir().join(format!("packpilot-advisory-{}-{}", std::process::id(),crate::storage::now_secs()));
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(root.join("mods")).unwrap();
        make_fabric_jar(&root.join("mods/a.jar"),json!({"id":"first","conflicts":{"other":"*"}}));
        make_fabric_jar(&root.join("mods/b.jar"),json!({"id":"other"}));
        let report=check_modpack_health(&root,Some("fabric"));
        assert!(report.issues.is_empty());
        assert!(report.warnings.iter().any(|m|m.contains("first") && m.contains("other")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detects_duplicates_missing_deps_conflicts_and_fps_tips() {
        let root = std::env::temp_dir().join(format!("mbl-health-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("mods")).unwrap();

        make_fabric_jar(&root.join("mods/alpha-1.jar"), json!({"id": "alpha", "depends": {"missing_lib": ">=1.0"}, "breaks": {"beta": "*"}}));
        make_fabric_jar(&root.join("mods/alpha-2.jar"), json!({"id": "alpha"}));
        make_fabric_jar(&root.join("mods/beta.jar"), json!({"id": "beta"}));

        let rep = check_modpack_health(&root, Some("fabric"));
        assert_eq!(rep.mod_count, 3);
        assert!(rep.issues.iter().any(|s| s.contains("duplicado") && s.contains("alpha")));
        assert!(rep.issues.iter().any(|s| s.contains("missing_lib")));
        assert!(rep.issues.iter().any(|s| s.contains("Conflito")));
        assert!(rep.fps_suggestions.iter().any(|(m, _)| m == "Sodium"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_fabric_json_the_way_fabric_does() {
        // Raw line break inside a string (Better End, Mob Health Bar), comments, trailing comma.
        let raw = "{\n  \"id\": \"betterend\",\n  \"description\": \"line one\nline two\",\n  // a comment\n  \"depends\": {\"fabric\": \"*\",},\n}";
        let v = lenient_json(raw).expect("lenient parse");
        assert_eq!(v["id"], json!("betterend"));
        assert_eq!(v["description"], json!("line one\nline two"));
        assert!(v["depends"]["fabric"].is_string());
        let mut meta = JarMeta::default();
        parse_fabric_json(raw, &mut meta);
        assert_eq!(meta.mod_ids, vec!["betterend".to_string()]);
        // "//" inside a string is text, not a comment.
        assert_eq!(lenient_json("{\"url\": \"https://x.y\",\n\"a\":\"b\tc\"}").unwrap()["url"], json!("https://x.y"));
    }

    #[test]
    fn honours_fabric_loader_dependency_overrides() {
        let root = std::env::temp_dir().join(format!("mbl-health-ovr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::create_dir_all(root.join("config")).unwrap();
        make_fabric_jar(&root.join("mods/cq.jar"), json!({"id": "create_questing", "depends": {"ftbquests": "*"}}));
        make_fabric_jar(&root.join("mods/cyn.jar"), json!({"id": "cynosure", "depends": {"other": "*"}}));
        std::fs::write(
            root.join("config/fabric_loader_dependencies.json"),
            r#"{"version": 1, "overrides": {"create_questing": {"-depends": {"ftbquests": "IGNORED"}}, "cynosure": {"depends": {"fabric-language-kotlin": "*"}}}}"#,
        )
        .unwrap();
        let rep = check_modpack_health(&root, Some("fabric"));
        assert!(!rep.missing.iter().any(|(_, d)| d == "ftbquests"), "{:?}", rep.missing);
        assert!(!rep.missing.iter().any(|(_, d)| d == "other"), "{:?}", rep.missing);
        assert!(rep.missing.iter().any(|(_, d)| d == "fabric-language-kotlin"), "{:?}", rep.missing);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn rc_stress_jar_metadata() {
    for text in crate::rc_stress::corpus() {
        let mut meta = JarMeta::default();
        parse_fabric_json(&text, &mut meta);
        for neo in [false, true] {
            parse_forge_toml(&format!("[[mods]]\nmodId={text}\n[[dependencies.test]]\nversionRange=\"{text}"), neo, &mut meta);
        }
    }
}
