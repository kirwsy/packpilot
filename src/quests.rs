//! Quest creation and inspection for modpacks:
//! - `read_mod_registry`: scan installed mod jars for real item/block/entity/data IDs.
//! - Odyssey Quests / Heracles (`write_quests`, `list_quests`): JSON files in `config/heracles/`.
//! - FTB Quests (`write_ftb_quests`, `list_ftb_quests`): SNBT files in `config/ftbquests/quests/`.

pub mod edit;
pub mod translate;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

// ---------- limits (from original Modbot) ----------

const HERACLES_MAX_CHAPTERS: usize = 12;
const HERACLES_MAX_QUESTS_PER_CALL: usize = 16;
const HERACLES_MAX_TASKS: usize = 4;
const HERACLES_MAX_REWARDS: usize = 3;
const HERACLES_MAX_DEPS: usize = 6;
const HERACLES_MAX_CHOICE: usize = 4;
const HERACLES_MAX_AMOUNT: i64 = 999;

const FTB_MAX_CHAPTERS: usize = 40;
const FTB_MAX_QUESTS_PER_CALL: usize = 24;
const FTB_MAX_QUESTS_PER_CHAPTER: usize = 96;
const FTB_MAX_SECTIONS: usize = 10;
const FTB_MAX_TASKS: usize = 5;
const FTB_MAX_REWARDS: usize = 4;
const FTB_MAX_DEPS: usize = 6;
const FTB_MAX_CHOICE: usize = 6;
const FTB_MAX_AMOUNT: i64 = 9999;

const VANILLA_DIMS: [&str; 3] = ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"];
const CONVENTION_TAG_NS: [&str; 3] = ["c", "forge", "fabric"];

// ---------- shared helpers ----------

fn assert_game_dir(raw: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(raw.trim());
    if raw.trim().is_empty() || !p.is_absolute() {
        return Err("game_dir must be an absolute path (a profile's gameDir from detect_mod_loaders).".into());
    }
    if !p.is_dir() {
        return Err(format!("The game folder {} doesn't exist.", p.display()));
    }
    Ok(p)
}

fn strip_mc_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
    }
    let tmp = PathBuf::from(format!("{}.modbot-tmp", path.to_string_lossy()));
    std::fs::write(&tmp, text.as_bytes()).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Could not save {}: {e}", path.display()));
    }
    Ok(())
}

fn humanise(id: &str) -> String {
    let body = id.trim_start_matches('#');
    let path = body.rsplit(':').next().unwrap_or(body);
    path.split(['_', '/'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut ch = w.chars();
            match ch.next() {
                Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn slugify(s: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_us = true;
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_us = false;
        } else if !prev_us {
            out.push('_');
            prev_us = true;
        }
    }
    let trimmed = out.trim_matches('_');
    let cut: String = trimmed.chars().take(max_len).collect();
    let cut = cut.trim_end_matches('_').to_string();
    if cut.is_empty() { "chapter".into() } else { cut }
}

fn heracles_folder_name(chapter: &str) -> String {
    let f: String = chapter.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if f.is_empty() { "main".into() } else { f }
}

fn is_valid_local_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_valid_resource_id(s: &str, allow_tag: bool) -> bool {
    let body = if allow_tag { s.strip_prefix('#').unwrap_or(s) } else { s };
    let Some((ns, path)) = body.split_once(':') else { return false };
    !ns.is_empty()
        && !path.is_empty()
        && ns.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'))
        && path.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '/' | '-'))
}

// ---------- mod registry scanner ----------

#[derive(Clone, Debug)]
struct RegEntry {
    id: String,
    name: String,
    kind: &'static str, // "item" | "block" | "entity"
    mod_id: String,
}

#[derive(Clone, Debug)]
struct ModSummary {
    mod_id: String,
    file: String,
    items: usize,
    blocks: usize,
    entities: usize,
}

struct Registry {
    mods: Vec<ModSummary>,
    entries: Vec<RegEntry>,
    name_map: HashMap<String, String>,
    mod_ids: HashSet<String>,
    namespaces: HashSet<String>,
    data: HashSet<String>, // "<kind>:<ns>:<path>"
    vanilla_checked: bool,
}

fn parse_toml_mod_ids(text: &str) -> Vec<String> {
    let mut ids = vec![];
    let mut in_mods = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with("[[") {
            in_mods = line.starts_with("[[mods]]");
            continue;
        }
        if line.starts_with('[') {
            in_mods = false;
            continue;
        }
        if in_mods {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "modId" {
                    let id = v.trim().trim_matches('"').trim_matches('\'').trim();
                    if !id.is_empty() && !id.contains("${") && !ids.contains(&id.to_string()) {
                        ids.push(id.to_string());
                    }
                }
            }
        }
    }
    ids
}

fn extract_jar_mod_ids<R: std::io::Read + std::io::Seek>(za: &mut zip::ZipArchive<R>) -> Vec<String> {
    let mut ids = vec![];
    if let Ok(f) = za.by_name("fabric.mod.json") {
        let mut s = String::new();
        if f.take(512 * 1024).read_to_string(&mut s).is_ok() {
            if let Some(v) = crate::health::lenient_json(&s) {
                if let Some(id) = v["id"].as_str().filter(|x| !x.is_empty()) {
                    ids.push(id.to_string());
                }
                if let Some(arr) = v["provides"].as_array() {
                    for p in arr {
                        if let Some(id) = p.as_str().filter(|x| !x.is_empty()) {
                            if !ids.contains(&id.to_string()) {
                                ids.push(id.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    for toml_path in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Ok(f) = za.by_name(toml_path) {
            let mut s = String::new();
            if f.take(512 * 1024).read_to_string(&mut s).is_ok() {
                for id in parse_toml_mod_ids(&s) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
    }
    ids
}

fn scan_jar_file(path: &Path, file_label: &str, force_mod_id: Option<&str>) -> Option<(ModSummary, Vec<String>, Vec<RegEntry>, HashSet<String>, HashSet<String>)> {
    let f = std::fs::File::open(path).ok()?;
    let mut za = zip::ZipArchive::new(f).ok()?;
    let mut mod_ids = extract_jar_mod_ids(&mut za);
    let primary_mod = force_mod_id
        .map(|s| s.to_string())
        .or_else(|| mod_ids.first().cloned())
        .unwrap_or_else(|| file_label.trim_end_matches(".jar").to_string());
    if !mod_ids.contains(&primary_mod) {
        mod_ids.push(primary_mod.clone());
    }

    let mut entries: Vec<RegEntry> = vec![];
    let mut namespaces: HashSet<String> = HashSet::new();
    let mut data: HashSet<String> = HashSet::new();
    let mut nested_indices = vec![];
    let mut lang_indices = vec![];

    for i in 0..za.len() {
        let Ok(e) = za.by_index(i) else { continue };
        if !e.is_file() {
            continue;
        }
        let name = e.name().replace('\\', "/");
        if name.starts_with("assets/") && name.ends_with("/lang/en_us.json") {
            let parts: Vec<&str> = name.split('/').collect();
            if parts.len() == 4 {
                lang_indices.push((i, parts[1].to_string()));
            }
        } else if name.starts_with("data/") && name.ends_with(".json") {
            if let Some(rest) = name.strip_prefix("data/") {
                if let Some((ns, tail)) = rest.split_once('/') {
                    let tail_no_ext = tail.trim_end_matches(".json");
                    let mapped = if let Some(p) = tail_no_ext.strip_prefix("worldgen/structure/") {
                        Some(("structure", p))
                    } else if let Some(p) = tail_no_ext.strip_prefix("worldgen/biome/") {
                        Some(("biome", p))
                    } else if let Some(p) = tail_no_ext.strip_prefix("advancements/").or_else(|| tail_no_ext.strip_prefix("advancement/")) {
                        Some(("advancement", p))
                    } else if let Some(p) = tail_no_ext.strip_prefix("dimension/") {
                        Some(("dimension", p))
                    } else if let Some(p) = tail_no_ext.strip_prefix("tags/items/").or_else(|| tail_no_ext.strip_prefix("tags/item/")) {
                        Some(("item_tag", p))
                    } else if let Some(p) = tail_no_ext.strip_prefix("loot_tables/").or_else(|| tail_no_ext.strip_prefix("loot_table/")) {
                        Some(("loot_table", p))
                    } else {
                        None
                    };
                    if let Some((k, p)) = mapped {
                        namespaces.insert(ns.to_string());
                        data.insert(format!("{k}:{ns}:{p}"));
                    }
                }
            }
        } else if (name.starts_with("META-INF/jars/") || name.starts_with("META-INF/jarjar/")) && name.to_lowercase().ends_with(".jar") {
            nested_indices.push(i);
        }
    }

    for (idx, default_ns) in lang_indices {
        let Ok(e) = za.by_index(idx) else { continue };
        let mut text = String::new();
        if e.take(4 * 1024 * 1024).read_to_string(&mut text).is_err() {
            continue;
        }
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else { continue };
        for (k, v) in map {
            let Some(val) = v.as_str() else { continue };
            let mut parts = k.split('.');
            let (Some(p0), Some(p1), Some(p2), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
            let kind = match p0 {
                "item" => "item",
                "block" => "block",
                "entity" => "entity",
                _ => continue,
            };
            let key_ns = if p1.is_empty() { default_ns.as_str() } else { p1 };
            if p2.is_empty() {
                continue;
            }
            namespaces.insert(key_ns.to_string());
            entries.push(RegEntry {
                id: format!("{key_ns}:{p2}"),
                name: strip_mc_codes(val),
                kind,
                mod_id: primary_mod.clone(),
            });
        }
    }

    // Check nested jar-in-jar mod IDs (Fabric META-INF/jars, Forge/NeoForge META-INF/jarjar)
    for idx in nested_indices {
        let Ok(mut e) = za.by_index(idx) else { continue };
        if e.size() > 32 * 1024 * 1024 {
            continue;
        }
        let mut buf = Vec::new();
        if e.read_to_end(&mut buf).is_ok() {
            if let Ok(mut nza) = zip::ZipArchive::new(std::io::Cursor::new(buf)) {
                for id in extract_jar_mod_ids(&mut nza) {
                    if !mod_ids.contains(&id) {
                        mod_ids.push(id);
                    }
                }
            }
        }
    }

    let items = entries.iter().filter(|e| e.kind == "item").count();
    let blocks = entries.iter().filter(|e| e.kind == "block").count();
    let entities = entries.iter().filter(|e| e.kind == "entity").count();
    let summary = ModSummary {
        mod_id: primary_mod,
        file: file_label.to_string(),
        items,
        blocks,
        entities,
    };
    Some((summary, mod_ids, entries, namespaces, data))
}

fn find_vanilla_jar(game_dir: &Path, mc_version: &str) -> Option<PathBuf> {
    let v = mc_version.trim();
    if v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return None;
    }
    let mut bases = vec![game_dir.to_path_buf()];
    if let Some(p) = game_dir.parent() {
        bases.push(p.to_path_buf());
        if let Some(gp) = p.parent() {
            bases.push(gp.to_path_buf());
            if let Some(ggp) = gp.parent() {
                let prism_jar = ggp.join("libraries").join("com").join("mojang").join("minecraft").join(v).join(format!("minecraft-{v}-client.jar"));
                if prism_jar.is_file() {
                    return Some(prism_jar);
                }
            }
        }
    }
    for b in bases {
        let p = b.join("versions").join(v).join(format!("{v}.jar"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn scan_registry(game_dir: &Path, mc_version: Option<&str>) -> Registry {
    let mut reg = Registry {
        mods: vec![],
        entries: vec![],
        name_map: HashMap::new(),
        mod_ids: HashSet::new(),
        namespaces: HashSet::new(),
        data: HashSet::new(),
        vanilla_checked: false,
    };
    let mut jar_files: Vec<PathBuf> = std::fs::read_dir(game_dir.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("jar")).unwrap_or(false))
        .collect();
    jar_files.sort();

    for p in jar_files {
        let label = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if let Some((sum, ids, entries, nss, data)) = scan_jar_file(&p, &label, None) {
            reg.mods.push(sum);
            reg.mod_ids.extend(ids);
            reg.namespaces.extend(nss);
            reg.data.extend(data);
            for e in entries {
                reg.name_map.entry(e.id.clone()).or_insert_with(|| e.name.clone());
                reg.entries.push(e);
            }
        }
    }
    if let Some(v) = mc_version.and_then(|v| find_vanilla_jar(game_dir, v)) {
        if let Some((sum, ids, entries, nss, data)) = scan_jar_file(&v, "minecraft", Some("minecraft")) {
            reg.vanilla_checked = true;
            reg.mods.push(sum);
            reg.mod_ids.extend(ids);
            reg.namespaces.extend(nss);
            reg.data.extend(data);
            for e in entries {
                reg.name_map.entry(e.id.clone()).or_insert_with(|| e.name.clone());
                reg.entries.push(e);
            }
        }
    }
    reg
}

impl Registry {
    fn has_item_or_block(&self, id: &str) -> bool {
        self.entries.iter().any(|e| (e.kind == "item" || e.kind == "block") && e.id == id)
    }
    fn has_entity(&self, id: &str) -> bool {
        self.entries.iter().any(|e| e.kind == "entity" && e.id == id)
    }
    fn name_of(&self, id: &str) -> String {
        if id.starts_with('#') {
            return format!("any {}", humanise(id));
        }
        self.name_map.get(id).cloned().unwrap_or_else(|| humanise(id))
    }
    fn suggest(&self, kind: &str, ns: &str, path: &str) -> Vec<String> {
        let tokens: Vec<&str> = path.split(['_', '/']).filter(|t| t.len() >= 3).collect();
        let mut hits: Vec<(usize, String)> = vec![];
        if kind == "item" || kind == "entity" {
            for e in &self.entries {
                if (kind == "item" && e.kind != "item" && e.kind != "block") || (kind == "entity" && e.kind != "entity") {
                    continue;
                }
                let Some((cns, cpath)) = e.id.split_once(':') else { continue };
                let shared = tokens.iter().filter(|t| cpath.contains(**t) || e.name.to_lowercase().contains(**t)).count();
                if cpath == path || (cns == ns && shared > 0) || (tokens.len() > 0 && shared == tokens.len()) {
                    let score = (if cpath == path { 100 } else { 0 }) + (if cns == ns { 20 } else { 0 }) + shared * 5;
                    hits.push((score, e.id.clone()));
                }
            }
        } else {
            let prefix = format!("{kind}:");
            for d in &self.data {
                let Some(rest) = d.strip_prefix(&prefix) else { continue };
                let Some((cns, cpath)) = rest.split_once(':') else { continue };
                let shared = tokens.iter().filter(|t| cpath.contains(**t)).count();
                if cpath == path || (cns == ns && shared > 0) {
                    let score = (if cpath == path { 100 } else { 0 }) + (if cns == ns { 20 } else { 0 }) + shared * 5;
                    hits.push((score, rest.to_string()));
                }
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut out = vec![];
        for (_, id) in hits {
            if !out.contains(&id) {
                out.push(id);
                if out.len() >= 3 {
                    break;
                }
            }
        }
        out
    }
    fn check_resource(&self, kind: &str, raw: &str, where_: &str, allow_tag: bool) -> Result<String, String> {
        let s = raw.trim();
        if s.is_empty() {
            return Err(format!("{where_}: missing {kind} id (use \"namespace:path\")."));
        }
        if !is_valid_resource_id(s, allow_tag) {
            return Err(format!("{where_}: \"{s}\" is not a valid id (use \"namespace:path\")."));
        }
        if let Some(tag_body) = s.strip_prefix('#') {
            if !allow_tag || !matches!(kind, "item" | "structure" | "biome") {
                return Err(format!("{where_}: tags (#…) are not allowed for {kind}."));
            }
            if kind == "item" {
                if let Some((ns, path)) = tag_body.split_once(':') {
                    let known_ns = if ns == "minecraft" {
                        self.vanilla_checked
                    } else {
                        self.data.iter().any(|d| d.starts_with(&format!("item_tag:{ns}:")))
                    };
                    if known_ns && !self.data.contains(&format!("item_tag:{ns}:{path}")) {
                        return Err(format!("{where_}: \"{s}\" isn't an item tag defined by installed jars."));
                    }
                }
            }
            return Ok(s.to_string());
        }
        if kind == "dimension" && VANILLA_DIMS.contains(&s) {
            return Ok(s.to_string());
        }
        let (ns, path) = s.split_once(':').unwrap();
        if ns == "minecraft" {
            if !self.vanilla_checked {
                return Ok(s.to_string());
            }
        } else if !self.namespaces.contains(ns) && !self.mod_ids.contains(ns) {
            if CONVENTION_TAG_NS.contains(&ns) {
                return Err(format!("{where_}: \"{s}\" uses tag namespace {ns}: — prefix with # or name a specific item."));
            }
            let sug = self.suggest(kind, ns, path);
            let hint = if sug.is_empty() { String::new() } else { format!(" Did you mean {}?", sug.join(", ")) };
            return Err(format!("{where_}: \"{s}\" — no installed mod uses namespace \"{ns}\".{hint} Call read_mod_registry to see installed mods."));
        }
        let ok = match kind {
            "item" => self.has_item_or_block(s),
            "entity" => self.has_entity(s),
            _ => self.data.contains(&format!("{kind}:{ns}:{path}")),
        };
        if ok {
            return Ok(s.to_string());
        }
        let sug = self.suggest(kind, ns, path);
        let hint = if sug.is_empty() { String::new() } else { format!(" Did you mean {}?", sug.join(", ")) };
        Err(format!("{where_}: \"{s}\" was not found in installed mods.{hint} Use read_mod_registry to find real ids."))
    }
}

/// Tool: `read_mod_registry`
pub fn read_mod_registry(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let mc_version = args["mc_version"].as_str().filter(|s| !s.trim().is_empty());
    let reg = scan_registry(&game_dir, mc_version);
    let query = args["query"].as_str().unwrap_or("").trim().to_lowercase();
    let mod_filter = args["mod"].as_str().unwrap_or("").trim().to_lowercase();

    if query.is_empty() && mod_filter.is_empty() {
        let content_mods = reg.mods.iter().filter(|m| m.items + m.blocks + m.entities > 0).count();
        let mods_json: Vec<Value> = reg
            .mods
            .iter()
            .map(|m| json!({"modId": m.mod_id, "file": m.file, "items": m.items, "blocks": m.blocks, "entities": m.entities}))
            .collect();
        return Ok(json!({
            "mode": "summary",
            "gameDir": game_dir.to_string_lossy(),
            "mods": mods_json,
            "vanillaIncluded": reg.vanilla_checked,
            "heraclesInstalled": reg.mod_ids.contains("heracles"),
            "ftbQuestsInstalled": reg.mod_ids.contains("ftbquests"),
            "note": format!("{} jars read, {} add items/blocks/entities. Call again with a query (e.g. 'ingot', 'machine', 'sword', 'boss') or a mod id to get real ids.", reg.mods.len(), content_mods),
        }));
    }

    let allowed_kinds: HashSet<String> = match args["kinds"].as_array() {
        Some(a) if !a.is_empty() => a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
        _ => ["item", "block", "entity"].iter().map(|s| s.to_string()).collect(),
    };

    let mut matched: Vec<&RegEntry> = reg
        .entries
        .iter()
        .filter(|e| {
            if !allowed_kinds.contains(e.kind) {
                return false;
            }
            if !mod_filter.is_empty() && e.mod_id.to_lowercase() != mod_filter && !e.id.starts_with(&format!("{mod_filter}:")) {
                return false;
            }
            if !query.is_empty() && !e.id.to_lowercase().contains(&query) && !e.name.to_lowercase().contains(&query) {
                return false;
            }
            true
        })
        .collect();
    matched.sort_by(|a, b| a.id.cmp(&b.id));
    let total = matched.len();
    let truncated = total > 300;
    let rows: Vec<Value> = matched
        .into_iter()
        .take(300)
        .map(|e| json!({"id": e.id, "name": e.name, "kind": e.kind, "mod": e.mod_id}))
        .collect();
    Ok(json!({
        "mode": "rows",
        "gameDir": game_dir.to_string_lossy(),
        "query": query,
        "mod": mod_filter,
        "rows": rows,
        "total": total,
        "truncated": truncated,
        "vanillaIncluded": reg.vanilla_checked,
    }))
}

// ---------- cycle detection + DAG layout ----------

fn detect_cycle(edges: &HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    let mut state: HashMap<String, u8> = HashMap::new(); // 1 = visiting, 2 = done
    let mut stack: Vec<String> = vec![];
    fn dfs(node: &str, edges: &HashMap<String, Vec<String>>, state: &mut HashMap<String, u8>, stack: &mut Vec<String>) -> Option<Vec<String>> {
        match state.get(node).copied().unwrap_or(0) {
            2 => return None,
            1 => {
                let pos = stack.iter().position(|x| x == node).unwrap_or(0);
                let mut cyc = stack[pos..].to_vec();
                cyc.push(node.to_string());
                return Some(cyc);
            }
            _ => {}
        }
        state.insert(node.to_string(), 1);
        stack.push(node.to_string());
        if let Some(deps) = edges.get(node) {
            for d in deps {
                if let Some(cyc) = dfs(d, edges, state, stack) {
                    return Some(cyc);
                }
            }
        }
        stack.pop();
        state.insert(node.to_string(), 2);
        None
    }
    let mut keys: Vec<&String> = edges.keys().collect();
    keys.sort();
    for k in keys {
        if let Some(cyc) = dfs(k, edges, &mut state, &mut stack) {
            return Some(cyc);
        }
    }
    None
}

fn layout_dag(order: &[String], deps_map: &HashMap<String, Vec<String>>, col_step: f64, row_step: f64) -> HashMap<String, (f64, f64)> {
    let id_set: HashSet<&str> = order.iter().map(|s| s.as_str()).collect();
    let mut depth: HashMap<String, usize> = HashMap::new();
    fn calc_depth(id: &str, deps_map: &HashMap<String, Vec<String>>, id_set: &HashSet<&str>, depth: &mut HashMap<String, usize>, seen: &mut HashSet<String>) -> usize {
        if let Some(&d) = depth.get(id) {
            return d;
        }
        if !seen.insert(id.to_string()) {
            return 0;
        }
        let d = deps_map
            .get(id)
            .map(|ds| {
                ds.iter()
                    .filter(|p| id_set.contains(p.as_str()))
                    .map(|p| calc_depth(p, deps_map, id_set, depth, seen) + 1)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        depth.insert(id.to_string(), d);
        d
    }
    for id in order {
        calc_depth(id, deps_map, &id_set, &mut depth, &mut HashSet::new());
    }
    let mut cols: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for id in order {
        cols.entry(*depth.get(id).unwrap_or(&0)).or_default().push(id.clone());
    }
    let mut row_of: HashMap<String, usize> = HashMap::new();
    let mut pos: HashMap<String, (f64, f64)> = HashMap::new();
    for (col, members) in cols {
        let declared: HashMap<String, usize> = members.iter().enumerate().map(|(i, id)| (id.clone(), i)).collect();
        let mut sorted = members;
        sorted.sort_by(|a, b| {
            let bary = |id: &str| -> f64 {
                let rows: Vec<f64> = deps_map
                    .get(id)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| row_of.get(p).map(|&r| r as f64))
                    .collect();
                if rows.is_empty() { f64::INFINITY } else { rows.iter().sum::<f64>() / rows.len() as f64 }
            };
            let (ba, bb) = (bary(a), bary(b));
            ba.partial_cmp(&bb).unwrap_or(std::cmp::Ordering::Equal).then_with(|| declared[a].cmp(&declared[b]))
        });
        let n = sorted.len() as f64;
        for (i, id) in sorted.into_iter().enumerate() {
            row_of.insert(id.clone(), i);
            let x = col as f64 * col_step;
            let y = (i as f64 - (n - 1.0) / 2.0) * row_step;
            pos.insert(id, (x, y));
        }
    }
    pos
}

// ---------- Odyssey Quests / Heracles ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct HeraclesChapterRec {
    folder: String,
    slug: String,
    order: usize,
    quest_ids: Vec<String>,
    depends_on: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct HeraclesManifest {
    version: u32,
    chapters: BTreeMap<String, HeraclesChapterRec>,
}

impl Default for HeraclesManifest {
    fn default() -> Self {
        HeraclesManifest { version: 1, chapters: BTreeMap::new() }
    }
}

fn read_heracles_manifest(heracles_dir: &Path) -> HeraclesManifest {
    std::fs::read_to_string(heracles_dir.join(".modbot-quests.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn read_heracles_groups(heracles_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(heracles_dir.join("groups.txt"))
        .map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

fn merge_heracles_groups(existing: &[String], manifest: &HeraclesManifest, dropped: &[String]) -> Vec<String> {
    let mut ours: Vec<(&String, &HeraclesChapterRec)> = manifest.chapters.iter().collect();
    ours.sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.0.cmp(b.0)));
    let our_names: Vec<String> = ours.into_iter().map(|(k, _)| k.clone()).collect();
    let skip: HashSet<&str> = our_names.iter().map(|s| s.as_str()).chain(dropped.iter().map(|s| s.as_str())).collect();
    let mut out = vec![];
    for line in existing {
        if !skip.contains(line.as_str()) && !out.contains(line) {
            out.push(line.clone());
        }
    }
    out.extend(our_names);
    out
}

fn scan_heracles_disk(quests_dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    fn walk(dir: &Path, depth: usize, out: &mut BTreeMap<String, PathBuf>) {
        if depth > 4 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                walk(&p, depth + 1, out);
            } else if ft.is_file() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(stem) = name.strip_suffix(".json") {
                    out.insert(stem.to_string(), p);
                }
            }
        }
    }
    walk(quests_dir, 0, &mut out);
    out
}

fn heracles_quest_id(chapter: &str, local_id: &str) -> String {
    format!("mb_{}_{}", slugify(chapter, 24), local_id)
}

fn translate_heracles_task(t: &Value, reg: &Registry, where_: &str) -> Result<Value, String> {
    let kind = t["kind"].as_str().unwrap_or("");
    match kind {
        "collect" => {
            let item = reg.check_resource("item", t["item"].as_str().unwrap_or(""), &format!("{where_}.item"), true)?;
            let amount = t["amount"].as_i64().unwrap_or(1).clamp(1, HERACLES_MAX_AMOUNT);
            let consume = t["consume"].as_bool().unwrap_or(false);
            let suffix = if amount > 1 { format!(" ×{amount}") } else { String::new() };
            Ok(json!({
                "type": "heracles:item",
                "title": format!("Collect {}{}", reg.name_of(&item), suffix),
                "item": item,
                "amount": amount,
                "collection": if consume { "CONSUME" } else { "AUTOMATIC" }
            }))
        }
        "kill" => {
            let entity = reg.check_resource("entity", t["entity"].as_str().unwrap_or(""), &format!("{where_}.entity"), false)?;
            let amount = t["amount"].as_i64().unwrap_or(1).clamp(1, HERACLES_MAX_AMOUNT);
            let suffix = if amount > 1 { format!(" ×{amount}") } else { String::new() };
            Ok(json!({
                "type": "heracles:kill_entity",
                "title": format!("Defeat {}{}", reg.name_of(&entity), suffix),
                "entity": {"type": entity},
                "amount": amount
            }))
        }
        "advancement" => {
            let id = reg.check_resource("advancement", t["id"].as_str().or(t["advancement"].as_str()).unwrap_or(""), &format!("{where_}.id"), false)?;
            Ok(json!({
                "type": "heracles:advancement",
                "title": format!("Earn \"{}\"", humanise(&id)),
                "advancements": [id]
            }))
        }
        "structure" => {
            let id = reg.check_resource("structure", t["id"].as_str().or(t["structure"].as_str()).unwrap_or(""), &format!("{where_}.id"), true)?;
            Ok(json!({
                "type": "heracles:structure",
                "title": format!("Find {}", humanise(&id)),
                "structures": id
            }))
        }
        "biome" => {
            let id = reg.check_resource("biome", t["id"].as_str().or(t["biome"].as_str()).unwrap_or(""), &format!("{where_}.id"), true)?;
            Ok(json!({
                "type": "heracles:biome",
                "title": format!("Visit {}", humanise(&id)),
                "biomes": id
            }))
        }
        "dimension" => {
            let to = reg.check_resource("dimension", t["to"].as_str().or(t["dimension"].as_str()).or(t["id"].as_str()).unwrap_or(""), &format!("{where_}.to"), false)?;
            Ok(json!({
                "type": "heracles:changed_dimension",
                "title": format!("Enter {}", humanise(&to)),
                "to": to
            }))
        }
        "xp" => {
            let levels = t["levels"].as_i64().unwrap_or(1).clamp(1, 100);
            Ok(json!({
                "type": "heracles:xp",
                "title": format!("Hand in {levels} XP level{}", if levels == 1 { "" } else { "s" }),
                "amount": levels,
                "xpType": "level",
                "collectionType": "CONSUME"
            }))
        }
        "manual" => {
            let text = strip_mc_codes(t["text"].as_str().unwrap_or(""));
            if text.is_empty() {
                return Err(format!("{where_}.text: required for manual task."));
            }
            Ok(json!({"type": "heracles:check", "title": text.chars().take(80).collect::<String>()}))
        }
        other => Err(format!("{where_}.kind: unknown task kind \"{other}\". Use collect, kill, advancement, structure, biome, dimension, xp, or manual.")),
    }
}

fn translate_heracles_reward(r: &Value, reg: &Registry, where_: &str) -> Result<Value, String> {
    let kind = r["kind"].as_str().unwrap_or("");
    match kind {
        "item" => {
            let item = reg.check_resource("item", r["item"].as_str().unwrap_or(""), &format!("{where_}.item"), false)?;
            let count = r["count"].as_i64().unwrap_or(1).clamp(1, 64);
            let suffix = if count > 1 { format!(" ×{count}") } else { String::new() };
            Ok(json!({
                "type": "heracles:item",
                "title": format!("{}{}", reg.name_of(&item), suffix),
                "item": {"id": item, "count": count}
            }))
        }
        "choice" => {
            let opts = r["options"].as_array().ok_or_else(|| format!("{where_}.options: must be 2–{HERACLES_MAX_CHOICE} items."))?;
            if opts.len() < 2 || opts.len() > HERACLES_MAX_CHOICE {
                return Err(format!("{where_}.options: choice needs 2–{HERACLES_MAX_CHOICE} items."));
            }
            let mut map = serde_json::Map::new();
            for (j, o) in opts.iter().enumerate() {
                let mut item_obj = o.clone();
                if let Some(m) = item_obj.as_object_mut() {
                    m.insert("kind".into(), json!("item"));
                }
                map.insert(format!("option_{}", j + 1), translate_heracles_reward(&item_obj, reg, &format!("{where_}.options[{j}]"))?);
            }
            Ok(json!({"type": "heracles:selectable", "title": "Pick one", "amount": 1, "rewards": map}))
        }
        "loot" => {
            let table = reg.check_resource("loot_table", r["table"].as_str().unwrap_or(""), &format!("{where_}.table"), false)?;
            Ok(json!({
                "type": "heracles:loottable",
                "title": format!("Mystery loot ({})", humanise(table.rsplit('/').next().unwrap_or(&table))),
                "loot_table": table
            }))
        }
        "xp" => {
            if let Some(pts) = r["points"].as_i64() {
                let pts = pts.clamp(1, 10_000);
                Ok(json!({"type": "heracles:xp", "title": format!("{pts} XP"), "xptype": "points", "amount": pts}))
            } else {
                let lvl = r["levels"].as_i64().unwrap_or(1).clamp(1, 100);
                Ok(json!({"type": "heracles:xp", "title": format!("{lvl} XP level{}", if lvl == 1 { "" } else { "s" }), "xptype": "level", "amount": lvl}))
            }
        }
        other => Err(format!("{where_}.kind: unknown reward kind \"{other}\". Use item, xp, choice, or loot.")),
    }
}

/// Tool: `write_quests` (Odyssey Quests / Heracles)
pub fn write_quests(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let chapter = strip_mc_codes(args["chapter"].as_str().unwrap_or(""));
    if chapter.is_empty() || chapter.len() > 40 || chapter.contains('/') || chapter.contains('\\') {
        return Err("chapter must be 1–40 characters with no slashes.".into());
    }
    let mc_version = args["mc_version"].as_str().filter(|s| !s.trim().is_empty());
    let reg = scan_registry(&game_dir, mc_version);
    if !reg.mod_ids.contains("heracles") {
        return Err("Odyssey Quests (Heracles) isn't installed in this profile's mods folder yet. Install 'odyssey-quests' (1.20.1 Fabric/Forge) or 'heracles-quests-unofficial' (26.2 NeoForge) from Modrinth first, then write quests.".into());
    }
    let quests_arr = args["quests"].as_array().ok_or("quests must be an array (empty [] to remove the chapter).")?;
    if quests_arr.len() > HERACLES_MAX_QUESTS_PER_CALL {
        return Err(format!("At most {HERACLES_MAX_QUESTS_PER_CALL} quests per call (got {}). Use append:true for larger chapters.", quests_arr.len()));
    }
    let append = args["append"].as_bool().unwrap_or(false);
    let heracles_dir = game_dir.join("config").join("heracles");
    let quests_dir = heracles_dir.join("quests");
    let mut manifest = read_heracles_manifest(&heracles_dir);
    let on_disk = scan_heracles_disk(&quests_dir);
    let prev = manifest.chapters.get(&chapter).cloned();
    // Appending to a chapter that doesn't exist yet simply starts it.
    let append = append && prev.is_some();
    if append && quests_arr.is_empty() {
        return Err("append:true requires at least one quest.".into());
    }
    if prev.is_none() && !quests_arr.is_empty() && manifest.chapters.len() >= HERACLES_MAX_CHAPTERS {
        return Err(format!("Quest line already has {HERACLES_MAX_CHAPTERS} chapters (maximum)."));
    }

    // Handle chapter removal (`quests: []`)
    if quests_arr.is_empty() {
        let mut removed = 0usize;
        if let Some(p) = prev {
            for id in &p.quest_ids {
                if let Some(path) = on_disk.get(id) {
                    if std::fs::remove_file(path).is_ok() {
                        removed += 1;
                    }
                }
            }
            let folder_dir = quests_dir.join(&p.folder);
            if let Ok(mut rd) = std::fs::read_dir(&folder_dir) {
                if rd.next().is_none() {
                    let _ = std::fs::remove_dir(&folder_dir);
                }
            }
            manifest.chapters.remove(&chapter);
            let existing_groups = read_heracles_groups(&heracles_dir);
            let merged = merge_heracles_groups(&existing_groups, &manifest, &[chapter.clone()]);
            write_atomic(&heracles_dir.join("groups.txt"), &if merged.is_empty() { String::new() } else { format!("{}\n", merged.join("\n")) })?;
            write_atomic(&heracles_dir.join(".modbot-quests.json"), &format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap_or_default()))?;
        }
        return Ok(json!({"success": true, "removed": true, "chapter": chapter, "questsRemoved": removed}));
    }

    let owned_ids: HashSet<String> = manifest.chapters.values().flat_map(|c| c.quest_ids.iter().cloned()).collect();
    let foreign_ids: HashSet<String> = on_disk.keys().filter(|id| !owned_ids.contains(*id)).cloned().collect();
    let mut existing_edges: HashMap<String, Vec<String>> = HashMap::new();
    for (name, c) in &manifest.chapters {
        if name == &chapter && !append {
            continue;
        }
        for id in &c.quest_ids {
            existing_edges.insert(id.clone(), c.depends_on.get(id).cloned().unwrap_or_default());
        }
    }

    let mut local_ids: HashSet<String> = HashSet::new();
    for (i, q) in quests_arr.iter().enumerate() {
        let lid = q["id"].as_str().unwrap_or("");
        if !is_valid_local_id(lid) {
            return Err(format!("quests[{i}].id: \"{lid}\" must be lowercase letters/digits/underscores (1–40 chars)."));
        }
        if !local_ids.insert(lid.to_string()) {
            return Err(format!("quests[{i}].id: \"{lid}\" is duplicated in this chapter."));
        }
        let fid = heracles_quest_id(&chapter, lid);
        if foreign_ids.contains(&fid) {
            return Err(format!("quest \"{lid}\": id \"{fid}\" belongs to a non-Modbot quest."));
        }
        if append && prev.as_ref().map(|p| p.quest_ids.contains(&fid)).unwrap_or(false) {
            return Err(format!("quest \"{lid}\" already exists in \"{chapter}\" — pick a new id or rewrite without append."));
        }
    }

    // Validate and translate every quest before touching disk
    struct BuiltQuest {
        final_id: String,
        depends_on: Vec<String>,
        body: Value,
    }
    let mut built: Vec<BuiltQuest> = vec![];
    for q in quests_arr {
        let lid = q["id"].as_str().unwrap();
        let fid = heracles_quest_id(&chapter, lid);
        let where_ = format!("quest \"{lid}\"");
        let title = strip_mc_codes(q["title"].as_str().unwrap_or(""));
        if title.is_empty() || title.len() > 48 {
            return Err(format!("{where_}.title: required, max 48 chars."));
        }
        let subtitle = q["subtitle"].as_str().map(strip_mc_codes).filter(|s| !s.is_empty()).map(|s| s.chars().take(64).collect::<String>());
        let desc: Vec<String> = q["description"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(strip_mc_codes).filter(|s| !s.is_empty()).take(8).collect())
            .unwrap_or_default();
        let tasks_raw = q["tasks"].as_array().filter(|a| !a.is_empty() && a.len() <= HERACLES_MAX_TASKS)
            .ok_or_else(|| format!("{where_}.tasks: needs 1–{HERACLES_MAX_TASKS} tasks."))?;
        let mut tasks_obj = serde_json::Map::new();
        let mut first_collect_item: Option<String> = None;
        for (j, t) in tasks_raw.iter().enumerate() {
            let tt = translate_heracles_task(t, &reg, &format!("{where_}.tasks[{j}]"))?;
            if first_collect_item.is_none() && t["kind"].as_str() == Some("collect") {
                if let Some(it) = t["item"].as_str().filter(|s| !s.starts_with('#')) {
                    first_collect_item = Some(it.to_string());
                }
            }
            tasks_obj.insert(format!("task_{}", j + 1), tt);
        }
        let mut rewards_obj = serde_json::Map::new();
        let mut first_reward_item: Option<String> = None;
        if let Some(rews) = q["rewards"].as_array() {
            if rews.len() > HERACLES_MAX_REWARDS {
                return Err(format!("{where_}.rewards: max {HERACLES_MAX_REWARDS} rewards."));
            }
            for (j, r) in rews.iter().enumerate() {
                let tr = translate_heracles_reward(r, &reg, &format!("{where_}.rewards[{j}]"))?;
                if first_reward_item.is_none() {
                    if r["kind"].as_str() == Some("item") {
                        first_reward_item = r["item"].as_str().map(|s| s.to_string());
                    } else if r["kind"].as_str() == Some("choice") {
                        first_reward_item = r["options"][0]["item"].as_str().map(|s| s.to_string());
                    }
                }
                rewards_obj.insert(format!("reward_{}", j + 1), tr);
            }
        }
        let icon = if let Some(ic) = q["icon"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(reg.check_resource("item", ic, &format!("{where_}.icon"), false)?)
        } else {
            first_collect_item.or(first_reward_item)
        };
        let mut deps: Vec<String> = vec![];
        if let Some(ds) = q["depends_on"].as_array() {
            if ds.len() > HERACLES_MAX_DEPS {
                return Err(format!("{where_}.depends_on: max {HERACLES_MAX_DEPS} dependencies."));
            }
            for d in ds {
                let d_str = d.as_str().unwrap_or("");
                if d_str == lid || d_str == fid {
                    return Err(format!("{where_}.depends_on: quest cannot depend on itself."));
                }
                let resolved = if local_ids.contains(d_str) {
                    heracles_quest_id(&chapter, d_str)
                } else if existing_edges.contains_key(d_str) {
                    d_str.to_string()
                } else {
                    return Err(format!("{where_}.depends_on: \"{d_str}\" is not in this chapter or an earlier Modbot chapter."));
                };
                if !deps.contains(&resolved) {
                    deps.push(resolved);
                }
            }
        }
        let hidden = if q["hidden_until_unlocked"].as_bool() == Some(true) { "IN_PROGRESS" } else { "LOCKED" };
        let repeatable = q["repeatable"].as_bool().unwrap_or(false);
        let mut display = json!({
            "title": {"text": title},
            "description": desc,
            "groups": { chapter.clone(): { "position": [0, 0] } }
        });
        if let Some(ic) = icon {
            display["icon"] = json!({"type": "heracles:item", "item": ic});
        }
        if let Some(sub) = subtitle {
            display["subtitle"] = json!({"text": sub});
        }
        let body = json!({
            "display": display,
            "settings": {
                "individual_progress": false,
                "hidden": hidden,
                "unlockNotification": true,
                "showDependencyArrow": true,
                "repeatable": repeatable,
                "autoClaimRewards": false
            },
            "dependencies": deps,
            "tasks": tasks_obj,
            "rewards": rewards_obj
        });
        built.push(BuiltQuest { final_id: fid, depends_on: deps, body });
    }

    // Combine with previous chapter quests when appending, and check cycles
    let mut all_edges = existing_edges.clone();
    for b in &built {
        all_edges.insert(b.final_id.clone(), b.depends_on.clone());
    }
    if let Some(cyc) = detect_cycle(&all_edges) {
        return Err(format!("Quest dependencies form a loop: {}.", cyc.join(" → ")));
    }

    let folder = heracles_folder_name(&chapter);
    let folder_dir = quests_dir.join(&folder);
    std::fs::create_dir_all(&folder_dir).map_err(|e| format!("Could not create quests folder: {e}"))?;

    // If appending, load existing quests of this chapter to re-layout together
    let mut chapter_order_ids: Vec<String> = vec![];
    let mut chapter_deps: HashMap<String, Vec<String>> = HashMap::new();
    let mut chapter_bodies: HashMap<String, Value> = HashMap::new();
    if append {
        if let Some(p) = &prev {
            for id in &p.quest_ids {
                if let Some(path) = on_disk.get(id) {
                    if let Ok(t) = std::fs::read_to_string(path) {
                        if let Ok(v) = serde_json::from_str::<Value>(&t) {
                            chapter_order_ids.push(id.clone());
                            chapter_deps.insert(id.clone(), p.depends_on.get(id).cloned().unwrap_or_default());
                            chapter_bodies.insert(id.clone(), v);
                        }
                    }
                }
            }
        }
    } else if let Some(p) = &prev {
        // Replacing chapter: remove previous Modbot files for this chapter
        for id in &p.quest_ids {
            if let Some(path) = on_disk.get(id) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    for b in built {
        chapter_order_ids.push(b.final_id.clone());
        chapter_deps.insert(b.final_id.clone(), b.depends_on);
        chapter_bodies.insert(b.final_id, b.body);
    }

    let positions = layout_dag(&chapter_order_ids, &chapter_deps, 64.0, 40.0);
    for id in &chapter_order_ids {
        let mut body = chapter_bodies.remove(id).unwrap();
        let (x, y) = positions.get(id).copied().unwrap_or((0.0, 0.0));
        body["display"]["groups"][&chapter]["position"] = json!([x.round() as i64, y.round() as i64]);
        let path = folder_dir.join(format!("{id}.json"));
        write_atomic(&path, &format!("{}\n", serde_json::to_string_pretty(&body).unwrap_or_default()))?;
    }

    let next_order = args["chapter_order"]
        .as_u64()
        .map(|n| n as usize)
        .or_else(|| prev.as_ref().map(|p| p.order))
        .unwrap_or_else(|| manifest.chapters.values().map(|c| c.order).max().unwrap_or(0) + 1);
    manifest.chapters.insert(
        chapter.clone(),
        HeraclesChapterRec {
            folder,
            slug: slugify(&chapter, 24),
            order: next_order,
            quest_ids: chapter_order_ids.clone(),
            depends_on: chapter_deps,
        },
    );
    let existing_groups = read_heracles_groups(&heracles_dir);
    let merged = merge_heracles_groups(&existing_groups, &manifest, &[]);
    write_atomic(&heracles_dir.join("groups.txt"), &format!("{}\n", merged.join("\n")))?;
    write_atomic(&heracles_dir.join(".modbot-quests.json"), &format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap_or_default()))?;

    Ok(json!({
        "success": true,
        "system": "heracles",
        "chapter": chapter,
        "questsWritten": chapter_order_ids.len(),
        "questIds": chapter_order_ids,
        "bookKey": "U (or Quest Book item)",
    }))
}

fn scan_log_errors(game_dir: &Path, needle: &str) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(game_dir.join("logs").join("latest.log")) else { return vec![] };
    text.lines()
        .filter(|l| {
            let low = l.to_lowercase();
            low.contains(needle) && (low.contains("error") || low.contains("failed") || low.contains("exception"))
        })
        .take(20)
        .map(|l| l.chars().take(220).collect())
        .collect()
}

/// Tool: `list_quests` (Odyssey Quests / Heracles)
pub fn list_quests(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let reg = scan_registry(&game_dir, None);
    let heracles_dir = game_dir.join("config").join("heracles");
    let quests_dir = heracles_dir.join("quests");
    let manifest = read_heracles_manifest(&heracles_dir);
    let groups = read_heracles_groups(&heracles_dir);
    let on_disk = scan_heracles_disk(&quests_dir);
    let owned: HashSet<String> = manifest.chapters.values().flat_map(|c| c.quest_ids.iter().cloned()).collect();

    let mut by_chapter: BTreeMap<String, (Vec<Value>, usize)> = BTreeMap::new();
    for (id, path) in &on_disk {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        let title = v["display"]["title"]["text"].as_str().or_else(||v["display"]["title"].as_str()).unwrap_or("(untitled)").to_string();
        let deps: Vec<String> = v["dependencies"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        let tasks: Vec<String> = v["tasks"]
            .as_object()
            .map(|m| m.values().map(|t| t["title"].as_str().or(t["type"].as_str()).unwrap_or("task").to_string()).collect())
            .unwrap_or_default();
        let ch_names: Vec<String> = v["display"]["groups"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| vec!["Main".into()]);
        let q_json = json!({"id": id, "title": title, "dependsOn": deps, "tasks": tasks});
        for ch in ch_names {
            let entry = by_chapter.entry(ch).or_insert_with(|| (vec![], 0));
            entry.0.push(q_json.clone());
            if !owned.contains(id) {
                entry.1 += 1;
            }
        }
    }
    let mut chapters: Vec<Value> = by_chapter
        .into_iter()
        .map(|(name, (qs, foreign))| {
            json!({
                "name": name,
                "modbot": foreign == 0 && manifest.chapters.contains_key(&name),
                "quests": qs
            })
        })
        .collect();
    chapters.sort_by_key(|c| {
        let n = c["name"].as_str().unwrap_or("");
        groups.iter().position(|g| g == n).unwrap_or(999)
    });
    let load_errors = scan_log_errors(&game_dir, "heracles");
    Ok(json!({
        "gameDir": game_dir.to_string_lossy(),
        "heraclesInstalled": reg.mod_ids.contains("heracles"),
        "groups": groups,
        "chapters": chapters,
        "totalQuests": on_disk.len(),
        "loadErrors": load_errors,
    }))
}

// ---------- FTB Quests (SNBT, MC 1.20.x & 1.21.x) ----------

#[derive(Clone, Debug, PartialEq)]
enum Snbt {
    Bool(bool),
    Byte(i8),
    Int(i32),
    Long(i64),
    Double(f64),
    Str(String),
    List(Vec<Snbt>),
    Obj(Vec<(String, Snbt)>),
}

fn snbt_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn snbt_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.')) {
        k.to_string()
    } else {
        snbt_quote(k)
    }
}

fn format_snbt(v: &Snbt, indent: usize) -> String {
    let pad = "\t".repeat(indent);
    let pad_in = "\t".repeat(indent + 1);
    match v {
        Snbt::Bool(b) => if *b { "true".into() } else { "false".into() },
        Snbt::Byte(n) => format!("{n}b"),
        Snbt::Int(n) => n.to_string(),
        Snbt::Long(n) => format!("{n}L"),
        Snbt::Double(d) => {
            if d.fract() == 0.0 {
                format!("{:.1}d", d)
            } else {
                format!("{d}d")
            }
        }
        Snbt::Str(s) => snbt_quote(s),
        Snbt::List(items) => {
            if items.is_empty() {
                return "[ ]".into();
            }
            let mut out = String::from("[\n");
            for it in items {
                out.push_str(&pad_in);
                out.push_str(&format_snbt(it, indent + 1));
                out.push('\n');
            }
            out.push_str(&pad);
            out.push(']');
            out
        }
        Snbt::Obj(fields) => {
            if fields.is_empty() {
                return "{ }".into();
            }
            let mut out = String::from("{\n");
            for (k, val) in fields {
                out.push_str(&pad_in);
                out.push_str(&snbt_key(k));
                out.push_str(": ");
                out.push_str(&format_snbt(val, indent + 1));
                out.push('\n');
            }
            out.push_str(&pad);
            out.push('}');
            out
        }
    }
}

fn ftb_is_v21(mc_version: &str) -> bool {
    let nums: Vec<u32> = mc_version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.parse().ok())
        .collect();
    match (nums.first().copied(), nums.get(1).copied()) {
        (Some(1), Some(minor)) => minor >= 21,
        (Some(major), _) if major >= 2 => true,
        _ => false,
    }
}

/// Deterministic unique 16-char uppercase hex id avoiding `taken`.
fn alloc_ftb_id(seed: &str, taken: &mut HashSet<String>) -> String {
    let mut salt = 0u32;
    loop {
        let mut h = sha1_smol::Sha1::new();
        h.update(seed.as_bytes());
        if salt > 0 {
            h.update(format!("#{salt}").as_bytes());
        }
        let d = h.digest().bytes();
        // FTB Quests hex ids are positive 64-bit longs (clear top sign bit so hexToDecimal is positive)
        let b0 = d[0] & 0x7F;
        let id = format!(
            "{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            b0, d[1], d[2], d[3], d[4], d[5], d[6], d[7]
        );
        if id != "0000000000000000" && taken.insert(id.clone()) {
            return id;
        }
        salt += 1;
    }
}

fn hex_id_to_i64(hex: &str) -> i64 {
    i64::from_str_radix(hex, 16).unwrap_or(1)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct FtbChapterRec {
    file: String,
    chapter_id: String,
    group: String,
    order: usize,
    tables: Vec<String>,
    quest_ids: BTreeMap<String, String>, // local_id -> hex_id
    lang_keys: Vec<String>,
    /// The quests as the AI sent them ({role, section, quest}), so `append` can grow the chapter.
    #[serde(default)]
    inputs: Vec<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FtbManifest {
    version: u32,
    chapters: BTreeMap<String, FtbChapterRec>,
    groups: BTreeMap<String, String>, // group_name -> hex_id
}

impl Default for FtbManifest {
    fn default() -> Self {
        FtbManifest { version: 1, chapters: BTreeMap::new(), groups: BTreeMap::new() }
    }
}

fn load_ftb_manifest(root: &Path) -> FtbManifest {
    std::fs::read_to_string(root.join(".modbot-ftbquests.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn collect_hex_ids_in_text(text: &str, out: &mut HashSet<String>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 18 <= bytes.len() {
        if bytes[i] == b'"' && bytes[i + 17] == b'"' {
            let slice = &bytes[i + 1..i + 17];
            if slice.iter().all(|b| b.is_ascii_hexdigit()) {
                if let Ok(s) = std::str::from_utf8(slice) {
                    out.insert(s.to_uppercase());
                }
                i += 18;
                continue;
            }
        }
        i += 1;
    }
}

fn collect_all_ftb_ids(root: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    for sub in ["chapters", "reward_tables"] {
        if let Ok(rd) = std::fs::read_dir(root.join(sub)) {
            for e in rd.flatten() {
                if let Ok(t) = std::fs::read_to_string(e.path()) {
                    collect_hex_ids_in_text(&t, &mut out);
                }
            }
        }
    }
    if let Ok(t) = std::fs::read_to_string(root.join("chapter_groups.snbt")) {
        collect_hex_ids_in_text(&t, &mut out);
    }
    out
}

fn ensure_ftb_data_snbt(root: &Path, v21: bool) -> Result<(), String> {
    let p = root.join("data.snbt");
    if p.exists() {
        return Ok(());
    }
    let icon = if v21 {
        Snbt::Obj(vec![("id".into(), Snbt::Str("minecraft:book".into()))])
    } else {
        Snbt::Obj(vec![("id".into(), Snbt::Str("minecraft:book".into())), ("Count".into(), Snbt::Byte(1))])
    };
    let mut fields = vec![
        ("version".into(), Snbt::Int(13)),
        ("default_reward_team".into(), Snbt::Bool(false)),
        ("default_consume_items".into(), Snbt::Bool(false)),
        ("default_autoclaim_rewards".into(), Snbt::Str("disabled".into())),
        ("default_quest_shape".into(), Snbt::Str("circle".into())),
        ("default_quest_disable_jei".into(), Snbt::Bool(false)),
        ("emergency_items_cooldown".into(), Snbt::Int(300)),
        ("drop_loot_crates".into(), Snbt::Bool(false)),
        ("disable_gui".into(), Snbt::Bool(false)),
        ("grid_scale".into(), Snbt::Double(0.5)),
        ("pause_game".into(), Snbt::Bool(false)),
        ("lock_message".into(), Snbt::Str(String::new())),
        ("progression_mode".into(), Snbt::Str("flexible".into())),
        ("detection_delay".into(), Snbt::Int(20)),
        ("icon".into(), icon),
    ];
    if !v21 {
        fields.push(("title".into(), Snbt::Str("Quests".into())));
    }
    write_atomic(&p, &format!("{}\n", format_snbt(&Snbt::Obj(fields), 0)))
}

fn ftb_item_stack(v21: bool, id: &str) -> Snbt {
    if v21 {
        Snbt::Obj(vec![("id".into(), Snbt::Str(id.into())), ("count".into(), Snbt::Int(1))])
    } else {
        Snbt::Str(id.into())
    }
}

fn ftb_icon_val(v21: bool, id: &str) -> Snbt {
    if v21 {
        Snbt::Obj(vec![("id".into(), Snbt::Str(id.into()))])
    } else {
        Snbt::Str(id.into())
    }
}

// ---------- FTB Quests translation files (lang/<locale>.snbt, lang/<locale>/**/*.snbt) ----------
//
// FTB Quests 1.21 (and late 1.20.1 builds) keep quest texts in translation files instead of the
// chapter files. These helpers change one entry at a time in place, so every other line of the
// pack's own files (texts written on one line, other languages, comments) stays exactly as it was.

/// Every quoted string in `s`, unescaped (`["a" "b"]`, `["a", "b"]` or `"a"`).
fn snbt_strings(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut end = None;
        let mut esc = false;
        for (j, d) in chars.by_ref() {
            if esc {
                esc = false;
            } else if d == '\\' {
                esc = true;
            } else if d == '"' {
                end = Some(j);
                break;
            }
        }
        let Some(j) = end else { break };
        let raw = &s[i..=j];
        out.push(serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw[1..raw.len() - 1].replace("\\\"", "\"")));
    }
    out
}

/// One entry of a translation file: its key, value and the lines it takes (inclusive).
struct LangEntry {
    key: String,
    val: Snbt,
    start: usize,
    end: usize,
}

fn parse_ftb_lang(lines: &[String]) -> Vec<LangEntry> {
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i].trim();
        if l.is_empty() || l == "{" || l == "}" || l.starts_with("//") {
            i += 1;
            continue;
        }
        let (key, rest) = if l.starts_with('"') {
            let Some(k) = snbt_strings(l).into_iter().next() else {
                i += 1;
                continue;
            };
            let after = l[1..].find("\":").map(|p| &l[p + 3..]).unwrap_or("");
            (k, after)
        } else {
            match l.split_once(':') {
                Some((k, r)) => (k.trim().to_string(), r),
                None => {
                    i += 1;
                    continue;
                }
            }
        };
        let v = rest.trim();
        let start = i;
        let mut end = i;
        let val = if v.starts_with('[') && !v.trim_end_matches(',').ends_with(']') {
            let mut items = snbt_strings(&v[1..]);
            let mut j = i + 1;
            while j < lines.len() {
                let t = lines[j].trim();
                if t.starts_with(']') {
                    break;
                }
                items.extend(snbt_strings(t));
                j += 1;
            }
            end = j.min(lines.len().saturating_sub(1));
            Snbt::List(items.into_iter().map(Snbt::Str).collect())
        } else if v.starts_with('[') {
            Snbt::List(snbt_strings(v).into_iter().map(Snbt::Str).collect())
        } else if v.starts_with('"') {
            Snbt::Str(snbt_strings(v).into_iter().next().unwrap_or_default())
        } else {
            Snbt::Str(v.trim_end_matches(',').to_string())
        };
        if !key.is_empty() {
            out.push(LangEntry { key, val, start, end });
        }
        i = end + 1;
    }
    out
}

fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).map(|t| t.lines().map(String::from).collect()).unwrap_or_default()
}

/// The entries of one translation file as a map.
fn read_ftb_lang_file(path: &Path, map: &mut BTreeMap<String, Snbt>) {
    for e in parse_ftb_lang(&read_lines(path)) {
        map.insert(e.key, e.val);
    }
}

/// The entries of `lang/en_us.snbt`.
fn read_ftb_lang_lines(root: &Path) -> BTreeMap<String, Snbt> {
    let mut map = BTreeMap::new();
    read_ftb_lang_file(&root.join("lang").join("en_us.snbt"), &mut map);
    map
}

/// Every translation file of the quest book, in every language and layout.
fn ftb_lang_files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 4 {
                walk(&p, depth + 1, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("snbt") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    walk(&root.join("lang"), 0, &mut out);
    out.sort();
    out
}

/// Whether the book keeps its texts in translation files (FTB Quests 1.21 layout).
fn ftb_uses_lang(root: &Path) -> bool {
    root.join("lang").is_dir()
}

/// Where new texts for the chapter file `file_base` go: `lang/en_us.snbt`, or the chapter's own file
/// when the pack splits its translations per chapter (`lang/en_us/chapters/`).
fn ftb_lang_target(root: &Path, file_base: &str) -> PathBuf {
    let single = root.join("lang").join("en_us.snbt");
    let split = root.join("lang").join("en_us");
    if split.is_dir() && !single.is_file() {
        split.join("chapters").join(format!("{file_base}.snbt"))
    } else {
        single
    }
}

fn render_lang_entry(key: &str, val: &Snbt, level: usize) -> Vec<String> {
    let pad = "\t".repeat(level);
    format!("{pad}{}: {}", snbt_key(key), format_snbt(val, level)).lines().map(String::from).collect()
}

/// Set (`Some`) or remove (`None`) translation keys. A key is changed in every translation file
/// that has it (English, Portuguese, per-chapter files); a key that's nowhere yet goes to `target`.
fn ftb_lang_apply(root: &Path, changes: &[(String, Option<Snbt>)], target: &Path) -> Result<(), String> {
    if changes.is_empty() {
        return Ok(());
    }
    let mut files: Vec<(PathBuf, Vec<String>, bool)> = ftb_lang_files(root).into_iter().map(|p| {
        let l = read_lines(&p);
        (p, l, false)
    }).collect();
    if !files.iter().any(|(p, _, _)| p == target) {
        files.push((target.to_path_buf(), read_lines(target), false));
    }
    for (key, val) in changes {
        let mut found = false;
        for (_, lines, dirty) in files.iter_mut() {
            let Some(e) = parse_ftb_lang(lines).into_iter().find(|e| &e.key == key) else { continue };
            found = true;
            let level = lines[e.start].bytes().take_while(|&b| b == b'\t').count().max(1);
            let new_lines = val.as_ref().map(|v| render_lang_entry(key, v, level)).unwrap_or_default();
            lines.splice(e.start..=e.end, new_lines);
            *dirty = true;
        }
        if found {
            continue;
        }
        let Some(v) = val else { continue };
        let (_, lines, dirty) = files.iter_mut().find(|(p, _, _)| p == target).expect("target is listed");
        if lines.iter().all(|l| l.trim().is_empty()) {
            *lines = vec!["{".into(), "}".into()];
        }
        let close = lines.iter().rposition(|l| l.trim() == "}").unwrap_or(lines.len());
        lines.splice(close..close, render_lang_entry(key, v, 1));
        *dirty = true;
    }
    for (path, lines, dirty) in files {
        if dirty {
            write_atomic(&path, &format!("{}\n", lines.join("\n")))?;
        }
    }
    Ok(())
}

fn write_ftb_chapter_groups(root: &Path, manifest: &FtbManifest, use_lang: bool, lang: &mut Vec<(String, Option<Snbt>)>) -> Result<(), String> {
    // Preserve any existing group ids from chapter_groups.snbt that aren't in manifest.groups
    let mut entries: Vec<Snbt> = vec![];
    let our_ids: HashSet<&str> = manifest.groups.values().map(|s| s.as_str()).collect();
    if let Ok(text) = std::fs::read_to_string(root.join("chapter_groups.snbt")) {
        // Simple preservation of foreign { id: "...", title: "..." } blocks
        let mut cur_id: Option<String> = None;
        let mut cur_title: Option<String> = None;
        for l in text.lines().map(|x| x.trim()) {
            if let Some(rest) = l.strip_prefix("id:") {
                cur_id = Some(rest.trim().trim_matches('"').to_string());
            } else if let Some(rest) = l.strip_prefix("title:") {
                let r = rest.trim();
                cur_title = serde_json::from_str::<String>(r).ok().or_else(|| Some(r.trim_matches('"').to_string()));
            } else if l == "}" {
                if let Some(id) = cur_id.take() {
                    if !our_ids.contains(id.as_str()) {
                        let mut f = vec![("id".into(), Snbt::Str(id))];
                        if let Some(t) = cur_title.take() {
                            f.push(("title".into(), Snbt::Str(t)));
                        }
                        entries.push(Snbt::Obj(f));
                    } else {
                        cur_title = None;
                    }
                }
            }
        }
    }
    for (name, id) in &manifest.groups {
        let mut f = vec![("id".into(), Snbt::Str(id.clone()))];
        if use_lang {
            lang.push((format!("chapter_group.{id}.title"), Some(Snbt::Str(name.clone()))));
        } else {
            f.push(("title".into(), Snbt::Str(name.clone())));
        }
        entries.push(Snbt::Obj(f));
    }
    let root_obj = Snbt::Obj(vec![("chapter_groups".into(), Snbt::List(entries))]);
    write_atomic(&root.join("chapter_groups.snbt"), &format!("{}\n", format_snbt(&root_obj, 0)))
}

/// Tool: `write_ftb_quests` (FTB Quests SNBT for MC 1.20.x & 1.21.x)
pub fn write_ftb_quests(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    // The pack's own version wins over the one the AI passed (a wrong guess would write the wrong format).
    let pack_mc = crate::libfix::pack_versions(&game_dir).0;
    let mc_arg = args["mc_version"].as_str().unwrap_or("").trim().to_string();
    let mc_owned = pack_mc.clone().filter(|s| !s.trim().is_empty()).unwrap_or(mc_arg);
    let mc_version = mc_owned.as_str();
    if mc_version.is_empty() {
        return Err("mc_version is required (e.g. '1.20.1' or '1.21.1') to pick the FTB Quests file format.".into());
    }
    let chapter = args["chapter"].as_str().unwrap_or("").trim().to_string();
    if chapter.is_empty() || chapter.chars().count() > 48 || chapter.contains('/') || chapter.contains('\\') {
        return Err("chapter must be 1–48 characters with no slashes.".into());
    }
    let root = game_dir.join("config").join("ftbquests").join("quests");
    let reg = scan_registry(&game_dir, Some(mc_version));
    let has_ftb = reg.mod_ids.contains("ftbquests") || root.exists();
    if !has_ftb {
        return Err("FTB Quests isn't installed in this profile's mods folder yet. On 1.20.1 Fabric/Forge you can install Odyssey Quests ('odyssey-quests') from Modrinth and use write_quests, or ask the user to put FTB Quests (from CurseForge) in their mods folder first.".into());
    }
    // Item stacks change shape in 1.21; texts live in translation files when the book has a lang folder.
    let v21 = ftb_is_v21(mc_version);
    let use_lang = v21 || ftb_uses_lang(&root);
    let mut manifest = load_ftb_manifest(&root);
    let mut lang_changes: Vec<(String, Option<Snbt>)> = vec![];

    // Remove Modbot chapter
    if args["remove"].as_bool() == Some(true) {
        if let Some(rec) = manifest.chapters.remove(&chapter) {
            let _ = std::fs::remove_file(root.join("chapters").join(format!("{}.snbt", rec.file)));
            for t in &rec.tables {
                let _ = std::fs::remove_file(root.join("reward_tables").join(format!("{t}.snbt")));
            }
            let changes: Vec<(String, Option<Snbt>)> = rec.lang_keys.iter().map(|k| (k.clone(), None)).collect();
            ftb_lang_apply(&root, &changes, &ftb_lang_target(&root, &rec.file))?;
            write_atomic(&root.join(".modbot-ftbquests.json"), &format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap_or_default()))?;
            return Ok(json!({"success": true, "removed": true, "chapter": chapter}));
        }
        return Ok(json!({"success": true, "removed": false, "chapter": chapter, "note": "No chapter Packpilot wrote has that name. Chapters that came with the pack are changed with edit_quest (remove:true deletes one quest)."}));
    }

    // A chapter that came with the pack keeps its name: writing would add a second chapter with the same title.
    if !manifest.chapters.contains_key(&chapter) {
        let tree = load_quest_tree(&game_dir);
        if let Some(c) = tree.chapters.iter().find(|c| c.system == "FTB Quests" && strip_ftb_codes(&c.name).eq_ignore_ascii_case(&chapter)) {
            return Err(format!(
                "The pack already has a chapter called \"{}\" (it came with the pack). Don't rewrite it: change its quests with edit_quest, or write your new quests in a chapter with another name (they can depend on its quests by their 16-character ids from read_quest_book).",
                c.name
            ));
        }
    }

    let prev = manifest.chapters.get(&chapter).cloned();
    let append = args["append"].as_bool() == Some(true);
    let archetype = args["archetype"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("ladder");
    let group_name = args["group"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| prev.as_ref().map(|p| p.group.clone()).filter(|g| !g.is_empty()))
        .unwrap_or_else(|| "Main Questline".to_string());

    // Collect quests from `start`, `sections[].quests`, `finale`
    struct FtbQInput {
        local_id: String,
        role: &'static str, // "start" | "normal" | "finale"
        section_name: Option<String>,
        raw: Value,
    }
    let role_of = |r: &str| -> &'static str {
        match r {
            "start" => "start",
            "finale" => "finale",
            _ => "normal",
        }
    };
    let mut new_inputs: Vec<FtbQInput> = vec![];
    if let Some(st) = args["start"].as_object() {
        let lid = st.get("id").and_then(|v| v.as_str()).unwrap_or("start").to_string();
        new_inputs.push(FtbQInput { local_id: lid, role: "start", section_name: None, raw: args["start"].clone() });
    }
    if let Some(secs) = args["sections"].as_array() {
        if secs.len() > FTB_MAX_SECTIONS {
            return Err(format!("Too many sections (max {FTB_MAX_SECTIONS})."));
        }
        for s in secs {
            let sname = s["name"].as_str().unwrap_or("").trim().to_string();
            if let Some(qs) = s["quests"].as_array() {
                for (qi, q) in qs.iter().enumerate() {
                    let lid = q["id"].as_str().unwrap_or("").to_string();
                    new_inputs.push(FtbQInput {
                        local_id: lid,
                        role: "normal",
                        section_name: if qi == 0 && !sname.is_empty() { Some(sname.clone()) } else { None },
                        raw: q.clone(),
                    });
                }
            }
        }
    }
    // Some models send a flat `quests` list (like write_quests): take it as one section.
    if let Some(qs) = args["quests"].as_array() {
        for q in qs {
            let lid = q["id"].as_str().unwrap_or("").to_string();
            new_inputs.push(FtbQInput { local_id: lid, role: "normal", section_name: None, raw: q.clone() });
        }
    }
    if let Some(fin) = args["finale"].as_object() {
        let lid = fin.get("id").and_then(|v| v.as_str()).unwrap_or("finale").to_string();
        new_inputs.push(FtbQInput { local_id: lid, role: "finale", section_name: None, raw: args["finale"].clone() });
    }
    if new_inputs.is_empty() {
        return Err("Provide at least one quest in start, sections, or finale (or pass remove:true).".into());
    }
    if new_inputs.len() > FTB_MAX_QUESTS_PER_CALL {
        return Err(format!(
            "At most {FTB_MAX_QUESTS_PER_CALL} quests per call (got {}). Send the first part now and the rest in more calls with the same chapter and append:true.",
            new_inputs.len()
        ));
    }
    if !manifest.chapters.contains_key(&chapter) && manifest.chapters.len() >= FTB_MAX_CHAPTERS {
        return Err(format!("Book already has {FTB_MAX_CHAPTERS} chapters (maximum)."));
    }

    // append:true keeps the quests this chapter already has; a quest sent again with the same id replaces its old version.
    let mut q_inputs: Vec<FtbQInput> = vec![];
    if append {
        if let Some(p) = &prev {
            if p.inputs.is_empty() && !p.quest_ids.is_empty() {
                return Err(format!(
                    "Chapter \"{chapter}\" was written by an older Packpilot and can't be grown with append. Write the whole chapter again in one call (up to {FTB_MAX_QUESTS_PER_CALL} quests), or put the new quests in a new chapter."
                ));
            }
            let sent: HashSet<String> = new_inputs.iter().map(|q| q.local_id.clone()).collect();
            for v in &p.inputs {
                let raw = v["quest"].clone();
                let lid = raw["id"].as_str().unwrap_or("").to_string();
                if sent.contains(&lid) {
                    continue;
                }
                q_inputs.push(FtbQInput {
                    local_id: lid,
                    role: role_of(v["role"].as_str().unwrap_or("")),
                    section_name: v["section"].as_str().map(String::from),
                    raw,
                });
            }
        }
    }
    q_inputs.extend(new_inputs);
    if q_inputs.len() > FTB_MAX_QUESTS_PER_CHAPTER {
        return Err(format!("A chapter can hold at most {FTB_MAX_QUESTS_PER_CHAPTER} quests: start a new chapter for the rest."));
    }

    let mut local_ids: HashSet<String> = HashSet::new();
    for (i, qi) in q_inputs.iter().enumerate() {
        if !is_valid_local_id(&qi.local_id) {
            return Err(format!("quest #{}: id \"{}\" must be lowercase letters/digits/underscores.", i + 1, qi.local_id));
        }
        if !local_ids.insert(qi.local_id.clone()) {
            return Err(format!("quest id \"{}\" is duplicated in this chapter.", qi.local_id));
        }
    }

    // Allocate hex IDs. Writing a chapter again frees its own old ids first, so every quest keeps its
    // id (players keep their progress and other chapters' links to it still work).
    let mut taken = collect_all_ftb_ids(&root);
    if let Some(p) = &prev {
        let mut own = HashSet::new();
        if let Ok(t) = std::fs::read_to_string(root.join("chapters").join(format!("{}.snbt", p.file))) {
            collect_hex_ids_in_text(&t, &mut own);
        }
        for t in &p.tables {
            if let Ok(text) = std::fs::read_to_string(root.join("reward_tables").join(format!("{t}.snbt"))) {
                collect_hex_ids_in_text(&text, &mut own);
            }
        }
        own.remove(&p.chapter_id.to_uppercase());
        for id in own {
            taken.remove(&id);
        }
    }
    // Quests that came with the pack (any chapter), so new quests can continue its progression.
    let book_quest_ids: HashMap<String, String> = if root.join("chapters").is_dir() {
        load_quest_tree(&game_dir)
            .chapters
            .iter()
            .filter(|c| c.system == "FTB Quests")
            .flat_map(|c| c.quests.iter().map(|q| (q.id.to_uppercase(), q.id.clone())))
            .collect()
    } else {
        HashMap::new()
    };
    let chapter_id = manifest
        .chapters
        .get(&chapter)
        .map(|c| c.chapter_id.clone())
        .unwrap_or_else(|| alloc_ftb_id(&format!("chapter:{chapter}"), &mut taken));
    let group_id = manifest
        .groups
        .get(&group_name)
        .cloned()
        .unwrap_or_else(|| alloc_ftb_id(&format!("group:{group_name}"), &mut taken));
    manifest.groups.insert(group_name.clone(), group_id.clone());

    let mut q_hex: BTreeMap<String, String> = BTreeMap::new();
    for qi in &q_inputs {
        let old = prev.as_ref().and_then(|p| p.quest_ids.get(&qi.local_id)).cloned();
        let hex = match old {
            Some(h) => {
                taken.insert(h.to_uppercase());
                h
            }
            None => alloc_ftb_id(&format!("quest:{chapter}:{}", qi.local_id), &mut taken),
        };
        q_hex.insert(qi.local_id.clone(), hex);
    }

    // Resolve dependencies and build edges for layout + cycle check
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    let mut resolved_deps: HashMap<String, Vec<String>> = HashMap::new();
    for qi in &q_inputs {
        let mut deps_hex = vec![];
        let mut local_deps = vec![];
        if let Some(arr) = qi.raw["depends_on"].as_array() {
            if arr.len() > FTB_MAX_DEPS {
                return Err(format!("quest \"{}\": max {FTB_MAX_DEPS} dependencies.", qi.local_id));
            }
            for d in arr {
                let ds = d.as_str().unwrap_or("");
                if ds == qi.local_id {
                    return Err(format!("quest \"{}\": cannot depend on itself.", qi.local_id));
                }
                let ds = ds.trim();
                if let Some(h) = q_hex.get(ds) {
                    deps_hex.push(h.clone());
                    local_deps.push(ds.to_string());
                } else if let Some(h) = book_quest_ids.get(&ds.to_uppercase()).filter(|_| ds.len() == 16) {
                    // A quest that's already in the book (from read_quest_book), e.g. one that came with the pack.
                    deps_hex.push(h.clone());
                } else if let Some((other_ch, other_q)) = ds.split_once('/') {
                    let h = manifest
                        .chapters
                        .get(other_ch)
                        .and_then(|c| c.quest_ids.get(other_q))
                        .ok_or_else(|| format!("quest \"{}\": cross-chapter dependency \"{ds}\" not found. Use \"Chapter/quest_id\" for a chapter Packpilot wrote, or the 16-character id from read_quest_book for any other quest.", qi.local_id))?;
                    deps_hex.push(h.clone());
                } else {
                    let ids: Vec<&str> = q_hex.keys().map(String::as_str).collect();
                    return Err(format!(
                        "quest \"{}\": dependency \"{ds}\" not found. In this chapter use one of: {}; a quest in another chapter needs its 16-character id from read_quest_book.",
                        qi.local_id,
                        ids.join(", ")
                    ));
                }
            }
        }
        edges.insert(qi.local_id.clone(), local_deps);
        resolved_deps.insert(qi.local_id.clone(), deps_hex);
    }
    if let Some(cyc) = detect_cycle(&edges) {
        return Err(format!("Quest dependencies form a loop: {}.", cyc.join(" → ")));
    }

    let order_list: Vec<String> = q_inputs.iter().map(|q| q.local_id.clone()).collect();
    let positions = layout_dag(&order_list, &edges, 2.0, 1.5);

    // Build quest SNBT objects + choice reward tables
    let file_base = manifest
        .chapters
        .get(&chapter)
        .map(|c| c.file.clone())
        .unwrap_or_else(|| format!("mb_{}", slugify(&chapter, 40)));
    let mut tables_written: Vec<(String, Snbt)> = vec![];
    let mut lang_keys_added: Vec<String> = vec![];
    let mut quests_snbt: Vec<Snbt> = vec![];
    let mut fallback_chapter_icon: Option<String> = None;

    for qi in &q_inputs {
        let qid = q_hex[&qi.local_id].clone();
        let where_ = format!("quest \"{}\"", qi.local_id);
        let (x, y) = positions.get(&qi.local_id).copied().unwrap_or((0.0, 0.0));
        let tasks_raw = qi.raw["tasks"].as_array().filter(|a| !a.is_empty() && a.len() <= FTB_MAX_TASKS)
            .ok_or_else(|| format!("{where_}.tasks: needs 1–{FTB_MAX_TASKS} tasks."))?;
        let mut tasks_snbt: Vec<Snbt> = vec![];
        let mut first_item: Option<String> = None;
        for (ti, t) in tasks_raw.iter().enumerate() {
            let tid = alloc_ftb_id(&format!("task:{chapter}:{}:{ti}", qi.local_id), &mut taken);
            let twhere = format!("{where_}.tasks[{ti}]");
            let kind = t["kind"].as_str().unwrap_or("");
            let obj = match kind {
                "collect" => {
                    let item = reg.check_resource("item", t["item"].as_str().unwrap_or(""), &format!("{twhere}.item"), false)?;
                    if first_item.is_none() {
                        first_item = Some(item.clone());
                    }
                    let count = t["count"].as_i64().or(t["amount"].as_i64()).unwrap_or(1).clamp(1, FTB_MAX_AMOUNT);
                    let mut f = vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("item".into())),
                        ("item".into(), ftb_item_stack(v21, &item)),
                        ("count".into(), Snbt::Long(count)),
                    ];
                    if t["consume"].as_bool() == Some(true) {
                        f.push(("consume_items".into(), Snbt::Bool(true)));
                    }
                    Snbt::Obj(f)
                }
                "kill" => {
                    let ent = reg.check_resource("entity", t["entity"].as_str().unwrap_or(""), &format!("{twhere}.entity"), false)?;
                    let count = t["count"].as_i64().or(t["amount"].as_i64()).unwrap_or(1).clamp(1, FTB_MAX_AMOUNT);
                    Snbt::Obj(vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("kill".into())),
                        ("entity".into(), Snbt::Str(ent)),
                        ("value".into(), Snbt::Long(count)),
                    ])
                }
                "advancement" => {
                    let id = reg.check_resource("advancement", t["id"].as_str().unwrap_or(""), &format!("{twhere}.id"), false)?;
                    Snbt::Obj(vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("advancement".into())),
                        ("advancement".into(), Snbt::Str(id)),
                        ("criterion".into(), Snbt::Str(String::new())),
                    ])
                }
                "structure" => {
                    let id = reg.check_resource("structure", t["id"].as_str().unwrap_or(""), &format!("{twhere}.id"), false)?;
                    Snbt::Obj(vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("structure".into())),
                        ("structure".into(), Snbt::Str(id)),
                    ])
                }
                "biome" => {
                    let id = reg.check_resource("biome", t["id"].as_str().unwrap_or(""), &format!("{twhere}.id"), false)?;
                    Snbt::Obj(vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("biome".into())),
                        ("biome".into(), Snbt::Str(id)),
                    ])
                }
                "dimension" => {
                    let id = reg.check_resource("dimension", t["id"].as_str().or(t["to"].as_str()).unwrap_or(""), &format!("{twhere}.id"), false)?;
                    Snbt::Obj(vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("dimension".into())),
                        ("dimension".into(), Snbt::Str(id)),
                    ])
                }
                "xp" => {
                    let lvl = t["levels"].as_i64().unwrap_or(1).clamp(1, 100);
                    Snbt::Obj(vec![
                        ("id".into(), Snbt::Str(tid)),
                        ("type".into(), Snbt::Str("xp".into())),
                        ("value".into(), Snbt::Long(lvl)),
                        ("points".into(), Snbt::Bool(false)),
                    ])
                }
                "checkmark" | "manual" => Snbt::Obj(vec![
                    ("id".into(), Snbt::Str(tid)),
                    ("type".into(), Snbt::Str("checkmark".into())),
                ]),
                other => return Err(format!("{twhere}.kind: unknown FTB task kind \"{other}\".")),
            };
            tasks_snbt.push(obj);
        }

        let mut rewards_snbt: Vec<Snbt> = vec![];
        if let Some(rews) = qi.raw["rewards"].as_array() {
            if rews.len() > FTB_MAX_REWARDS {
                return Err(format!("{where_}.rewards: max {FTB_MAX_REWARDS} rewards."));
            }
            for (ri, r) in rews.iter().enumerate() {
                let rid = alloc_ftb_id(&format!("reward:{chapter}:{}:{ri}", qi.local_id), &mut taken);
                let rwhere = format!("{where_}.rewards[{ri}]");
                match r["kind"].as_str().unwrap_or("") {
                    "item" => {
                        let item = reg.check_resource("item", r["item"].as_str().unwrap_or(""), &format!("{rwhere}.item"), false)?;
                        let count = r["count"].as_i64().unwrap_or(1).clamp(1, 64) as i32;
                        let mut f = vec![
                            ("id".into(), Snbt::Str(rid)),
                            ("type".into(), Snbt::Str("item".into())),
                            ("item".into(), ftb_item_stack(v21, &item)),
                        ];
                        if count > 1 {
                            f.push(("count".into(), Snbt::Int(count)));
                        }
                        rewards_snbt.push(Snbt::Obj(f));
                    }
                    "xp" => {
                        if let Some(lvl) = r["levels"].as_i64() {
                            rewards_snbt.push(Snbt::Obj(vec![
                                ("id".into(), Snbt::Str(rid)),
                                ("type".into(), Snbt::Str("xp_levels".into())),
                                ("xp_levels".into(), Snbt::Int(lvl.clamp(1, 100) as i32)),
                            ]));
                        } else {
                            let pts = r["points"].as_i64().unwrap_or(50).clamp(1, 10_000) as i32;
                            rewards_snbt.push(Snbt::Obj(vec![
                                ("id".into(), Snbt::Str(rid)),
                                ("type".into(), Snbt::Str("xp".into())),
                                ("xp".into(), Snbt::Int(pts)),
                            ]));
                        }
                    }
                    "choice" => {
                        let opts = r["options"].as_array().ok_or_else(|| format!("{rwhere}.options: need 2–{FTB_MAX_CHOICE} items."))?;
                        if opts.len() < 2 || opts.len() > FTB_MAX_CHOICE {
                            return Err(format!("{rwhere}.options: need 2–{FTB_MAX_CHOICE} items."));
                        }
                        let tid = alloc_ftb_id(&format!("choice:{chapter}:{}:{ri}", qi.local_id), &mut taken);
                        let mut t_rews = vec![];
                        for (oi, o) in opts.iter().enumerate() {
                            let item = reg.check_resource("item", o["item"].as_str().unwrap_or(""), &format!("{rwhere}.options[{oi}].item"), false)?;
                            let count = o["count"].as_i64().unwrap_or(1).clamp(1, 64) as i32;
                            let eid = alloc_ftb_id(&format!("choice_e:{chapter}:{}:{ri}:{oi}", qi.local_id), &mut taken);
                            let mut ef = vec![("id".into(), Snbt::Str(eid)), ("item".into(), ftb_item_stack(v21, &item))];
                            if count > 1 {
                                ef.push(("count".into(), Snbt::Int(count)));
                            }
                            t_rews.push(Snbt::Obj(ef));
                        }
                        let tname = format!("{file_base}_{}_choice{ri}", qi.local_id).chars().take(80).collect::<String>();
                        let mut tfields = vec![
                            ("id".into(), Snbt::Str(tid.clone())),
                            ("order_index".into(), Snbt::Int(0)),
                            ("loot_size".into(), Snbt::Int(1)),
                            ("rewards".into(), Snbt::List(t_rews)),
                        ];
                        if use_lang {
                            let lk = format!("reward_table.{tid}.title");
                            lang_changes.push((lk.clone(), Some(Snbt::Str(format!("{chapter}: Choice")))));
                            lang_keys_added.push(lk);
                        } else {
                            tfields.push(("title".into(), Snbt::Str(format!("{chapter}: Choice"))));
                        }
                        tables_written.push((tname, Snbt::Obj(tfields)));
                        rewards_snbt.push(Snbt::Obj(vec![
                            ("id".into(), Snbt::Str(rid)),
                            ("type".into(), Snbt::Str("choice".into())),
                            ("table_id".into(), Snbt::Long(hex_id_to_i64(&tid))),
                        ]));
                    }
                    other => return Err(format!("{rwhere}.kind: unknown FTB reward kind \"{other}\".")),
                }
            }
        } else {
            // Default small XP reward so every quest gives feedback
            let rid = alloc_ftb_id(&format!("reward_xp:{chapter}:{}", qi.local_id), &mut taken);
            rewards_snbt.push(Snbt::Obj(vec![
                ("id".into(), Snbt::Str(rid)),
                ("type".into(), Snbt::Str("xp".into())),
                ("xp".into(), Snbt::Int(if qi.role == "finale" { 250 } else { 50 })),
            ]));
        }

        if fallback_chapter_icon.is_none() || qi.role == "finale" {
            if let Some(it) = first_item.clone() {
                fallback_chapter_icon = Some(it);
            }
        }

        let mut qfields = vec![
            ("id".into(), Snbt::Str(qid.clone())),
            ("x".into(), Snbt::Double(x)),
            ("y".into(), Snbt::Double(y)),
        ];
        if qi.role == "start" {
            qfields.push(("shape".into(), Snbt::Str("hexagon".into())));
            qfields.push(("size".into(), Snbt::Double(1.3)));
        } else if qi.role == "finale" || qi.raw["boss"].as_bool() == Some(true) {
            qfields.push(("shape".into(), Snbt::Str("octagon".into())));
            qfields.push(("size".into(), Snbt::Double(1.5)));
        }
        let title = qi.raw["title"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string());
        let subtitle = qi.raw["subtitle"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string()).or_else(|| qi.section_name.clone());
        let desc: Vec<String> = qi.raw["description"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(|s| s.to_string()).take(12).collect())
            .unwrap_or_default();

        if use_lang {
            if let Some(t) = title {
                let k = format!("quest.{qid}.title");
                lang_changes.push((k.clone(), Some(Snbt::Str(t))));
                lang_keys_added.push(k);
            }
            if let Some(s) = subtitle {
                let k = format!("quest.{qid}.quest_subtitle");
                lang_changes.push((k.clone(), Some(Snbt::Str(s))));
                lang_keys_added.push(k);
            }
            if !desc.is_empty() {
                let k = format!("quest.{qid}.quest_desc");
                lang_changes.push((k.clone(), Some(Snbt::List(desc.into_iter().map(Snbt::Str).collect()))));
                lang_keys_added.push(k);
            }
        } else {
            if let Some(t) = title {
                qfields.push(("title".into(), Snbt::Str(t)));
            }
            if let Some(s) = subtitle {
                qfields.push(("subtitle".into(), Snbt::Str(s)));
            }
            if !desc.is_empty() {
                qfields.push(("description".into(), Snbt::List(desc.into_iter().map(Snbt::Str).collect())));
            }
        }
        if let Some(ic) = qi.raw["icon"].as_str().filter(|s| !s.trim().is_empty()) {
            let ic = reg.check_resource("item", ic, &format!("{where_}.icon"), false)?;
            qfields.push(("icon".into(), ftb_icon_val(v21, &ic)));
        }
        let deps_hex = &resolved_deps[&qi.local_id];
        if !deps_hex.is_empty() {
            qfields.push(("dependencies".into(), Snbt::List(deps_hex.iter().cloned().map(Snbt::Str).collect())));
        }
        if qi.raw["optional"].as_bool() == Some(true) {
            qfields.push(("optional".into(), Snbt::Bool(true)));
        }
        if qi.raw["hidden"].as_bool() == Some(true) {
            qfields.push(("hide_until_deps_visible".into(), Snbt::Bool(true)));
        }
        qfields.push(("tasks".into(), Snbt::List(tasks_snbt)));
        if !rewards_snbt.is_empty() {
            qfields.push(("rewards".into(), Snbt::List(rewards_snbt)));
        }
        quests_snbt.push(Snbt::Obj(qfields));
    }

    let order_idx = args["order"]
        .as_u64()
        .map(|n| n.saturating_sub(1) as usize)
        .or_else(|| manifest.chapters.get(&chapter).map(|c| c.order))
        .unwrap_or(manifest.chapters.len());
    let shape = match archetype {
        "welcome" | "catalog" => "rsquare",
        "bosses" => "octagon",
        "finale" => "diamond",
        _ => "circle",
    };
    let chapter_icon = if let Some(ic) = args["icon"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(reg.check_resource("item", ic, "chapter.icon", false)?)
    } else {
        fallback_chapter_icon
    };

    let mut ch_fields = vec![
        ("id".into(), Snbt::Str(chapter_id.clone())),
        ("group".into(), Snbt::Str(group_id)),
        ("order_index".into(), Snbt::Int(order_idx as i32)),
        ("filename".into(), Snbt::Str(file_base.clone())),
        ("default_quest_shape".into(), Snbt::Str(shape.into())),
        ("default_hide_dependency_lines".into(), Snbt::Bool(false)),
        ("images".into(), Snbt::List(vec![])),
        ("quest_links".into(), Snbt::List(vec![])),
        ("quests".into(), Snbt::List(quests_snbt)),
    ];
    if let Some(ic) = chapter_icon {
        ch_fields.push(("icon".into(), ftb_icon_val(v21, &ic)));
    }
    if use_lang {
        let lk = format!("chapter.{chapter_id}.title");
        lang_changes.push((lk.clone(), Some(Snbt::Str(chapter.clone()))));
        lang_keys_added.push(lk);
    } else {
        ch_fields.push(("title".into(), Snbt::Str(chapter.clone())));
    }

    // Write files atomically
    ensure_ftb_data_snbt(&root, v21)?;
    let mut table_names = vec![];
    for (tname, tobj) in tables_written {
        write_atomic(&root.join("reward_tables").join(format!("{tname}.snbt")), &format!("{}\n", format_snbt(&tobj, 0)))?;
        table_names.push(tname);
    }
    write_atomic(&root.join("chapters").join(format!("{file_base}.snbt")), &format!("{}\n", format_snbt(&Snbt::Obj(ch_fields), 0)))?;
    // What the earlier version of this chapter left behind: choice tables and texts it no longer uses.
    if let Some(p) = &prev {
        for t in p.tables.iter().filter(|t| !table_names.contains(t)) {
            let _ = std::fs::remove_file(root.join("reward_tables").join(format!("{t}.snbt")));
        }
        for k in p.lang_keys.iter().filter(|k| !lang_keys_added.contains(k)) {
            lang_changes.push((k.clone(), None));
        }
    }
    write_ftb_chapter_groups(&root, &manifest, use_lang, &mut lang_changes)?;
    if use_lang {
        ftb_lang_apply(&root, &lang_changes, &ftb_lang_target(&root, &file_base))?;
    }

    let inputs: Vec<Value> = q_inputs
        .iter()
        .map(|q| json!({"role": q.role, "section": q.section_name, "quest": q.raw}))
        .collect();
    manifest.chapters.insert(
        chapter.clone(),
        FtbChapterRec {
            file: file_base,
            chapter_id: chapter_id.clone(),
            group: group_name.clone(),
            order: order_idx,
            tables: table_names,
            quest_ids: q_hex.clone(),
            lang_keys: lang_keys_added,
            inputs,
        },
    );
    write_atomic(&root.join(".modbot-ftbquests.json"), &format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap_or_default()))?;

    Ok(json!({
        "success": true,
        "system": "ftbquests",
        "format": if v21 { "v2101 (1.21+)" } else { "v2001 (1.20.x)" },
        "textsIn": if use_lang { "translation files (lang/)" } else { "chapter file" },
        "chapter": chapter,
        "chapterId": chapter_id,
        "group": group_name,
        "questsInChapter": q_hex.len(),
        "questsWritten": q_hex.len(),
        "questIds": q_hex,
        "next": "Call read_quest_book with this chapter to confirm it, then tell the user to open a world (close the game first if it was open). To add more quests to this chapter later call write_ftb_quests again with the same chapter and append:true.",
    }))
}

/// Tool: `list_ftb_quests`
pub fn list_ftb_quests(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let root = game_dir.join("config").join("ftbquests").join("quests");
    let reg = scan_registry(&game_dir, args["mc_version"].as_str());
    let manifest = load_ftb_manifest(&root);
    let lang = read_ftb_lang_lines(&root);

    let modbot_files: HashSet<&str> = manifest.chapters.values().map(|c| c.file.as_str()).collect();
    let mut chapters = vec![];
    if let Ok(rd) = std::fs::read_dir(root.join("chapters")) {
        let mut files: Vec<_> = rd.flatten().collect();
        files.sort_by_key(|e| e.file_name());
        for e in files {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(stem) = name.strip_suffix(".snbt") else { continue };
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let mut ch_id = String::new();
            let mut title = String::new();
            let mut quest_count = 0usize;
            for l in text.lines() {
                let t = l.trim();
                if ch_id.is_empty() {
                    if let Some(rest) = t.strip_prefix("id:") {
                        ch_id = rest.trim().trim_matches('"').to_string();
                    }
                }
                if title.is_empty() && !l.starts_with("\t\t") {
                    if let Some(rest) = t.strip_prefix("title:") {
                        title = serde_json::from_str::<String>(rest.trim()).unwrap_or_else(|_| rest.trim().trim_matches('"').to_string());
                    }
                }
                if t == "tasks: [" {
                    quest_count += 1;
                }
            }
            if title.is_empty() && !ch_id.is_empty() {
                if let Some(Snbt::Str(s)) = lang.get(&format!("chapter.{ch_id}.title")) {
                    title = s.clone();
                }
            }
            if title.is_empty() {
                title = stem.to_string();
            }
            chapters.push(json!({
                "file": stem,
                "id": ch_id,
                "title": title,
                "questCount": quest_count,
                "modbot": modbot_files.contains(stem),
            }));
        }
    }
    let load_errors = scan_log_errors(&game_dir, "ftbquests");
    Ok(json!({
        "gameDir": game_dir.to_string_lossy(),
        "ftbQuestsInstalled": reg.mod_ids.contains("ftbquests"),
        "groups": manifest.groups.keys().cloned().collect::<Vec<_>>(),
        "chapters": chapters,
        "loadErrors": load_errors,
    }))
}

// ---------- Unified Quest Tree loader for the in-app "Missões" viewer ----------

#[derive(Clone, Debug)]
pub struct QuestNodeView {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub description: Vec<String>,
    pub icon_id: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub depends_on: Vec<String>,
    pub tasks: Vec<String>,
    pub rewards: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct QuestChapterView {
    pub id: String,
    pub name: String,
    pub system: String, // "Odyssey Quests" | "FTB Quests"
    pub source_file: String,
    pub quests: Vec<QuestNodeView>,
}

#[derive(Clone, Debug, Default)]
pub struct QuestTreeView {
    pub chapters: Vec<QuestChapterView>,
    pub heracles_installed: bool,
    pub ftb_installed: bool,
}

fn unquote_snbt(s: &str) -> String {
    let t = s.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        serde_json::from_str::<String>(t).unwrap_or_else(|_| t[1..t.len() - 1].to_string())
    } else {
        t.trim_matches('"').to_string()
    }
}

fn strip_ftb_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(&next) = chars.peek() {
                if next == '&' || next == '"' || next == '\\' {
                    chars.next();
                    out.push(next);
                    continue;
                }
            }
        }
        if c == '&' || c == '§' {
            if let Some(&n) = chars.peek() {
                if n.is_ascii_alphanumeric() {
                    chars.next();
                    continue;
                }
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// Extract `field: "value"` from a single-line SNBT object like `{ id: "abc", item: "minecraft:stone", type: "item" }`.
fn inline_snbt_field(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}:");
    let idx = line.find(&needle)?;
    let rest = line[idx + needle.len()..].trim_start();
    if let Some(after_q) = rest.strip_prefix('"') {
        let mut val = String::new();
        let mut esc = false;
        for ch in after_q.chars() {
            if esc {
                val.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                break;
            } else {
                val.push(ch);
            }
        }
        return Some(val);
    }
    let end = rest.find(|c: char| matches!(c, ',' | '}' | ']' | ' ' | '\t')).unwrap_or(rest.len());
    let raw = rest[..end].trim();
    (!raw.is_empty() && raw != "{" && raw != "[").then(|| raw.to_string())
}

/// Load FTB Quests texts: English first, then Portuguese over it (single files and per-chapter folders).
fn load_ftb_view_lang(root: &Path) -> BTreeMap<String, Snbt> {
    let mut map = BTreeMap::new();
    let files = ftb_lang_files(root);
    for locale in ["en_us", "pt_br"] {
        let dir = root.join("lang").join(locale);
        for f in files.iter().filter(|f| f.file_stem().and_then(|s| s.to_str()) == Some(locale) && f.parent() == Some(&root.join("lang"))) {
            read_ftb_lang_file(f, &mut map);
        }
        for f in files.iter().filter(|f| f.starts_with(&dir)) {
            read_ftb_lang_file(f, &mut map);
        }
    }
    map
}

/// Fast check whether `mods/` contains a jar matching any of `needles` without unzipping every jar.
fn mods_has_hint(game_dir: &Path, needles: &[&str]) -> bool {
    let Ok(rd) = std::fs::read_dir(game_dir.join("mods")) else { return false };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if (name.ends_with(".jar") || name.ends_with(".jar.disabled"))
            && needles.iter().any(|n| name.contains(n))
        {
            return true;
        }
    }
    false
}

/// Read `chapter_groups.snbt` so FTB Quests chapters sort in the pack's real group order.
fn load_ftb_chapter_groups(ftb_root: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(ftb_root.join("chapter_groups.snbt")) else {
        return vec![];
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('{') {
            let id = inline_snbt_field(t, "id").unwrap_or_default();
            let title = inline_snbt_field(t, "title").map(|s| strip_ftb_codes(&s)).unwrap_or_default();
            if !id.is_empty() {
                out.push((id, title));
            }
        }
    }
    out
}

fn parse_ftb_chapter_for_view(path: &Path, lang: &BTreeMap<String, Snbt>) -> Option<(String, i32, QuestChapterView)> {
    let text = std::fs::read_to_string(path).ok()?;
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let mut ch_id = String::new();
    let mut ch_title = String::new();
    let mut ch_group = String::new();
    let mut ch_order: i32 = 999;
    let mut quests: Vec<QuestNodeView> = vec![];

    // Walk lines with tab-indent tracking to parse top-level chapter fields and `quests: [ { ... } ]`
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    let mut in_quests = false;
    while i < lines.len() {
        let raw = lines[i];
        let indent = raw.bytes().take_while(|&b| b == b'\t').count();
        let t = raw.trim();
        if indent == 1 {
            if let Some(rest) = t.strip_prefix("id:") {
                ch_id = unquote_snbt(rest);
            } else if let Some(rest) = t.strip_prefix("title:") {
                ch_title = strip_ftb_codes(&unquote_snbt(rest));
            } else if let Some(rest) = t.strip_prefix("group:") {
                ch_group = unquote_snbt(rest);
            } else if let Some(rest) = t.strip_prefix("order_index:") {
                ch_order = rest.trim().parse().unwrap_or(999);
            } else if t == "quests: [" {
                in_quests = true;
            } else if t == "]" {
                in_quests = false;
            }
        } else if in_quests && indent == 2 && t == "{" {
            // Parse one quest object until matching indent == 2 "}"
            let mut qid = String::new();
            let mut qtitle = String::new();
            let mut qsub = String::new();
            let mut qicon = String::new();
            let mut qicon_id = String::new();
            let mut qdesc: Vec<String> = vec![];
            let mut qx = 0.0f32;
            let mut qy = 0.0f32;
            let mut qsize = 1.0f32;
            let mut deps: Vec<String> = vec![];
            let mut tasks: Vec<String> = vec![];
            let mut task_titles: Vec<String> = vec![];
            let mut rewards: Vec<String> = vec![];
            let mut sub_section = ""; // "deps" | "desc" | "tasks" | "rewards" | "icon"
            let mut single_block_array = false;
            let mut nested_depth: usize = 0;
            let mut cur_task_type = String::new();
            let mut cur_task_detail = String::new();
            let mut cur_task_title = String::new();
            let mut first_item_id = String::new();
            let mut cur_rew_type = String::new();
            let mut cur_rew_detail = String::new();
            let flush_task = |tt: &mut String, td: &mut String, ttit: &mut String, tasks: &mut Vec<String>, task_titles: &mut Vec<String>| {
                if !ttit.is_empty() {
                    task_titles.push(ttit.clone());
                    tasks.push(ttit.clone());
                } else if !td.is_empty() {
                    task_titles.push(td.clone());
                    tasks.push(if tt.is_empty() { td.clone() } else { format!("{tt}: {td}") });
                } else if !tt.is_empty() {
                    tasks.push(tt.clone());
                } else {
                    tasks.push("Tarefa".into());
                }
                tt.clear();
                td.clear();
                ttit.clear();
            };
            let flush_reward = |rt: &mut String, rd: &mut String, rewards: &mut Vec<String>| {
                let label = if !rd.is_empty() {
                    if rt.is_empty() { rd.clone() } else { format!("{rt}: {rd}") }
                } else if !rt.is_empty() {
                    rt.clone()
                } else {
                    "Recompensa".into()
                };
                rewards.push(label);
                rt.clear();
                rd.clear();
            };
            i += 1;
            while i < lines.len() {
                let l = lines[i];
                let ind = l.bytes().take_while(|&b| b == b'\t').count();
                let lt = l.trim();
                if ind == 2 && lt == "}" {
                    break;
                }
                if ind == 3 {
                    if lt == "}]" && single_block_array {
                        if sub_section == "tasks" {
                            flush_task(&mut cur_task_type, &mut cur_task_detail, &mut cur_task_title, &mut tasks, &mut task_titles);
                        } else if sub_section == "rewards" {
                            flush_reward(&mut cur_rew_type, &mut cur_rew_detail, &mut rewards);
                        }
                        sub_section = "";
                        single_block_array = false;
                    } else if lt == "]" || lt == "}" {
                        sub_section = "";
                        single_block_array = false;
                    } else if let Some(r) = lt.strip_prefix("id:") {
                        qid = unquote_snbt(r);
                    } else if let Some(r) = lt.strip_prefix("title:") {
                        qtitle = strip_ftb_codes(&unquote_snbt(r));
                    } else if let Some(r) = lt.strip_prefix("subtitle:") {
                        qsub = strip_ftb_codes(&unquote_snbt(r));
                    } else if let Some(r) = lt.strip_prefix("icon:") {
                        let u = unquote_snbt(r);
                        if u == "{" {
                            sub_section = "icon";
                        } else if !u.is_empty() {
                            if qicon_id.is_empty() && u.contains(':') {
                                qicon_id = u.clone();
                            }
                            qicon = humanise(&u);
                        }
                    } else if let Some(r) = lt.strip_prefix("x:") {
                        qx = r.trim().trim_end_matches(['d', 'D', 'f', 'F']).parse().unwrap_or(0.0);
                    } else if let Some(r) = lt.strip_prefix("y:") {
                        qy = r.trim().trim_end_matches(['d', 'D', 'f', 'F']).parse().unwrap_or(0.0);
                    } else if let Some(r) = lt.strip_prefix("size:") {
                        qsize = r.trim().trim_end_matches(['d', 'D', 'f', 'F']).parse().unwrap_or(1.0);
                    } else if lt == "dependencies: [" {
                        sub_section = "deps";
                    } else if let Some(rest) = lt.strip_prefix("dependencies: [") {
                        for tok in rest.trim_end_matches(']').split(',') {
                            let d = unquote_snbt(tok);
                            if !d.is_empty() {
                                deps.push(d);
                            }
                        }
                    } else if lt == "description: [" {
                        sub_section = "desc";
                    } else if let Some(rest) = lt.strip_prefix("description: [") {
                        qdesc.extend(snbt_strings(rest).iter().map(|s|strip_ftb_codes(s)));
                    } else if lt == "tasks: [" {
                        sub_section = "tasks";
                        single_block_array = false;
                        nested_depth = 0;
                    } else if lt == "tasks: [{" {
                        sub_section = "tasks";
                        single_block_array = true;
                        nested_depth = 0;
                        cur_task_type.clear();
                        cur_task_detail.clear();
                        cur_task_title.clear();
                    } else if lt.starts_with("tasks: [{") {
                        let tt = inline_snbt_field(lt, "type").unwrap_or_default();
                        let t_title = inline_snbt_field(lt, "title").map(|s| strip_ftb_codes(&s)).unwrap_or_default();
                        if first_item_id.is_empty() {
                            if let Some(raw_item) = inline_snbt_field(lt, "item") {
                                if raw_item.contains(':') {
                                    first_item_id = raw_item;
                                }
                            }
                        }
                        let detail = inline_snbt_field(lt, "item")
                            .or_else(|| inline_snbt_field(lt, "entity"))
                            .or_else(|| inline_snbt_field(lt, "advancement"))
                            .or_else(|| inline_snbt_field(lt, "structure"))
                            .or_else(|| inline_snbt_field(lt, "biome"))
                            .or_else(|| inline_snbt_field(lt, "dimension"))
                            .or_else(|| inline_snbt_field(lt, "stat"))
                            .map(|s| humanise(&s))
                            .unwrap_or_default();
                        if !t_title.is_empty() {
                            task_titles.push(t_title.clone());
                            tasks.push(t_title);
                        } else if !detail.is_empty() {
                            task_titles.push(detail.clone());
                            tasks.push(if tt.is_empty() { detail } else { format!("{tt}: {detail}") });
                        } else if !tt.is_empty() {
                            tasks.push(tt);
                        }
                    } else if lt == "rewards: [" {
                        sub_section = "rewards";
                        single_block_array = false;
                        nested_depth = 0;
                    } else if lt == "rewards: [{" {
                        sub_section = "rewards";
                        single_block_array = true;
                        nested_depth = 0;
                        cur_rew_type.clear();
                        cur_rew_detail.clear();
                    } else if lt.starts_with("rewards: [{") {
                        let rt = inline_snbt_field(lt, "type").unwrap_or_default();
                        let detail = inline_snbt_field(lt, "item")
                            .map(|s| humanise(&s))
                            .or_else(|| inline_snbt_field(lt, "xp").map(|s| format!("{s} XP")))
                            .or_else(|| inline_snbt_field(lt, "xp_levels").map(|s| format!("{s} níveis XP")))
                            .unwrap_or_default();
                        if !detail.is_empty() {
                            rewards.push(if rt.is_empty() { detail } else { format!("{rt}: {detail}") });
                        } else if !rt.is_empty() {
                            rewards.push(rt);
                        }
                    }
                } else if ind >= 4 {
                    match sub_section {
                        "icon" => {
                            if qicon.is_empty() {
                                if let Some(r) = lt.strip_prefix("id:") {
                                    let u = unquote_snbt(r);
                                    if qicon_id.is_empty() && u.contains(':') {
                                        qicon_id = u.clone();
                                    }
                                    qicon = humanise(&u);
                                }
                            }
                        }
                        "deps" => {
                            let d = unquote_snbt(lt);
                            if !d.is_empty() && d != "[" && d != "]" {
                                deps.push(d);
                            }
                        }
                        "desc" => {
                            let d = strip_ftb_codes(&unquote_snbt(lt));
                            if !d.is_empty() {
                                qdesc.push(d);
                            }
                        }
                        "tasks" => {
                            if ind == 4 && lt.starts_with('{') && lt.ends_with('}') && nested_depth == 0 {
                                let tt = inline_snbt_field(lt, "type").unwrap_or_default();
                                let t_title = inline_snbt_field(lt, "title").map(|s| strip_ftb_codes(&s)).unwrap_or_default();
                                let detail = inline_snbt_field(lt, "item")
                                    .or_else(|| inline_snbt_field(lt, "entity"))
                                    .or_else(|| inline_snbt_field(lt, "advancement"))
                                    .or_else(|| inline_snbt_field(lt, "structure"))
                                    .or_else(|| inline_snbt_field(lt, "biome"))
                                    .or_else(|| inline_snbt_field(lt, "dimension"))
                                    .or_else(|| inline_snbt_field(lt, "stat"))
                                    .map(|s| humanise(&s))
                                    .unwrap_or_default();
                                if !t_title.is_empty() {
                                    task_titles.push(t_title.clone());
                                    tasks.push(t_title);
                                } else if !detail.is_empty() {
                                    task_titles.push(detail.clone());
                                    tasks.push(if tt.is_empty() { detail } else { format!("{tt}: {detail}") });
                                } else if !tt.is_empty() {
                                    tasks.push(tt);
                                }
                            } else if !single_block_array && ind == 4 && lt == "{" && nested_depth == 0 {
                                cur_task_type.clear();
                                cur_task_detail.clear();
                                cur_task_title.clear();
                            } else if !single_block_array && ind == 4 && lt == "}" && nested_depth == 0 {
                                flush_task(&mut cur_task_type, &mut cur_task_detail, &mut cur_task_title, &mut tasks, &mut task_titles);
                            } else if lt.ends_with('{') {
                                nested_depth += 1;
                            } else if lt == "}" && nested_depth > 0 {
                                nested_depth -= 1;
                            } else if let Some(r) = lt.strip_prefix("type:") {
                                cur_task_type = unquote_snbt(r);
                            } else if let Some(r) = lt.strip_prefix("title:") {
                                cur_task_title = strip_ftb_codes(&unquote_snbt(r));
                            } else if let Some(r) = lt.strip_prefix("item:") {
                                let u = unquote_snbt(r);
                                if u != "{" && !u.is_empty() {
                                    if first_item_id.is_empty() && u.contains(':') {
                                        first_item_id = u.clone();
                                    }
                                    cur_task_detail = humanise(&u);
                                }
                            } else if ind >= 5 && cur_task_detail.is_empty() {
                                if let Some(r) = lt.strip_prefix("id:") {
                                    let u = unquote_snbt(r);
                                    if u.contains(':') && u != "itemfilters:or" {
                                        if first_item_id.is_empty() {
                                            first_item_id = u.clone();
                                        }
                                        cur_task_detail = humanise(&u);
                                    }
                                }
                            } else if let Some(r) = lt
                                .strip_prefix("entity:")
                                .or_else(|| lt.strip_prefix("advancement:"))
                                .or_else(|| lt.strip_prefix("structure:"))
                                .or_else(|| lt.strip_prefix("biome:"))
                                .or_else(|| lt.strip_prefix("dimension:"))
                                .or_else(|| lt.strip_prefix("stat:"))
                            {
                                cur_task_detail = humanise(&unquote_snbt(r));
                            }
                        }
                        "rewards" => {
                            if !single_block_array && ind == 4 && lt == "{" && nested_depth == 0 {
                                cur_rew_type.clear();
                                cur_rew_detail.clear();
                            } else if !single_block_array && ind == 4 && lt == "}" && nested_depth == 0 {
                                flush_reward(&mut cur_rew_type, &mut cur_rew_detail, &mut rewards);
                            } else if lt.ends_with('{') {
                                nested_depth += 1;
                            } else if lt == "}" && nested_depth > 0 {
                                nested_depth -= 1;
                            } else if let Some(r) = lt.strip_prefix("type:") {
                                cur_rew_type = unquote_snbt(r);
                            } else if let Some(r) = lt.strip_prefix("item:") {
                                let u = unquote_snbt(r);
                                if u != "{" && !u.is_empty() {
                                    cur_rew_detail = humanise(&u);
                                }
                            } else if ind >= 5 && cur_rew_detail.is_empty() {
                                if let Some(r) = lt.strip_prefix("id:") {
                                    let u = unquote_snbt(r);
                                    if u.contains(':') {
                                        cur_rew_detail = humanise(&u);
                                    }
                                }
                            } else if let Some(r) = lt.strip_prefix("xp:") {
                                cur_rew_detail = format!("{} XP", r.trim());
                            } else if let Some(r) = lt.strip_prefix("xp_levels:") {
                                cur_rew_detail = format!("{} níveis XP", r.trim());
                            }
                        }
                        _ => {}
                    }
                }
                i += 1;
            }
            if !qid.is_empty() {
                if qtitle.is_empty() {
                    if let Some(Snbt::Str(s)) = lang.get(&format!("quest.{qid}.title")) {
                        qtitle = strip_ftb_codes(s);
                    }
                }
                if qsub.is_empty() {
                    if let Some(Snbt::Str(s)) = lang.get(&format!("quest.{qid}.quest_subtitle")) {
                        qsub = strip_ftb_codes(s);
                    }
                }
                if qdesc.is_empty() {
                    if let Some(Snbt::List(arr)) = lang.get(&format!("quest.{qid}.quest_desc")) {
                        for it in arr {
                            if let Snbt::Str(s) = it {
                                let c = strip_ftb_codes(s);
                                if !c.is_empty() {
                                    qdesc.push(c);
                                }
                            }
                        }
                    }
                }
                if qtitle.is_empty() {
                    qtitle = task_titles
                        .first()
                        .cloned()
                        .or_else(|| (!qicon.is_empty()).then_some(qicon.clone()))
                        .or_else(|| tasks.first().cloned())
                        .unwrap_or_else(|| qid.clone());
                }
                if qicon_id.is_empty() {
                    qicon_id = first_item_id;
                }
                quests.push(QuestNodeView {
                    id: qid,
                    title: qtitle,
                    subtitle: qsub,
                    description: qdesc,
                    icon_id: qicon_id,
                    x: qx * 58.0,
                    y: qy * 54.0,
                    size: qsize,
                    depends_on: deps,
                    tasks,
                    rewards,
                });
            }
        }
        i += 1;
    }

    if ch_title.is_empty() && !ch_id.is_empty() {
        if let Some(Snbt::Str(s)) = lang.get(&format!("chapter.{ch_id}.title")) {
            ch_title = strip_ftb_codes(s);
        }
    }
    if ch_title.is_empty() {
        ch_title = humanise(&stem);
    }
    Some((
        ch_group,
        ch_order,
        QuestChapterView {
            id: if ch_id.is_empty() { stem } else { ch_id },
            name: ch_title,
            system: "FTB Quests".into(),
            source_file: path.to_string_lossy().to_string(),
            quests,
        },
    ))
}

/// Load every Odyssey Quests (Heracles) and FTB Quests chapter in `game_dir` for the in-app viewer.
/// Uses lightweight filesystem checks rather than unzipping every mod jar so opening quests is instant.
pub fn load_quest_tree(game_dir: &Path) -> QuestTreeView {
    let heracles_dir = game_dir.join("config").join("heracles");
    let ftb_root = game_dir.join("config").join("ftbquests").join("quests");
    let mut tree = QuestTreeView {
        chapters: vec![],
        heracles_installed: heracles_dir.is_dir() || mods_has_hint(game_dir, &["heracles", "odyssey-quests"]),
        ftb_installed: ftb_root.is_dir() || mods_has_hint(game_dir, &["ftb-quests", "ftbquests"]),
    };

    // 1. Odyssey Quests (Heracles)
    let groups = read_heracles_groups(&heracles_dir);
    let on_disk = scan_heracles_disk(&heracles_dir.join("quests"));
    let mut by_ch: BTreeMap<String, Vec<QuestNodeView>> = BTreeMap::new();
    for (id, path) in &on_disk {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        let title = v["display"]["title"]["text"].as_str().or_else(||v["display"]["title"].as_str()).unwrap_or("(sem título)").to_string();
        let subtitle = v["display"]["subtitle"]["text"].as_str().or_else(||v["display"]["subtitle"].as_str()).unwrap_or("").to_string();
        let description: Vec<String> = v["description"]
            .as_array()
            .or_else(|| v["display"]["description"].as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let deps: Vec<String> = v["dependencies"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        let tasks: Vec<String> = v["tasks"]
            .as_object()
            .map(|m| m.values().map(|t| t["title"].as_str().or(t["type"].as_str()).unwrap_or("Tarefa").to_string()).collect())
            .unwrap_or_default();
        let rewards: Vec<String> = v["rewards"]
            .as_object()
            .map(|m| m.values().map(|r| r["title"].as_str().or(r["type"].as_str()).unwrap_or("Recompensa").to_string()).collect())
            .unwrap_or_default();
        let icon_id = v["display"]["icon"]["item"]
            .as_str()
            .or_else(|| v["display"]["icon"]["id"].as_str())
            .unwrap_or("")
            .to_string();
        if let Some(gmap) = v["display"]["groups"].as_object() {
            for (gname, gval) in gmap {
                let pos = gval["position"].as_array();
                let x = pos.and_then(|a| a.first()).and_then(|n| n.as_f64()).unwrap_or(0.0) as f32 * 1.9;
                let y = pos.and_then(|a| a.get(1)).and_then(|n| n.as_f64()).unwrap_or(0.0) as f32 * 1.9;
                by_ch.entry(gname.clone()).or_default().push(QuestNodeView {
                    id: id.clone(),
                    title: title.clone(),
                    subtitle: subtitle.clone(),
                    description: description.clone(),
                    icon_id: icon_id.clone(),
                    x,
                    y,
                    size: 1.0,
                    depends_on: deps.clone(),
                    tasks: tasks.clone(),
                    rewards: rewards.clone(),
                });
            }
        }
    }
    let mut heracles_chs: Vec<QuestChapterView> = by_ch
        .into_iter()
        .map(|(name, quests)| QuestChapterView {
            id: heracles_folder_name(&name),
            name: name.clone(),
            system: "Odyssey Quests".into(),
            source_file: heracles_folder_name(&name),
            quests,
        })
        .collect();
    heracles_chs.sort_by_key(|c| groups.iter().position(|g| g == &c.name).unwrap_or(999));
    tree.chapters.extend(heracles_chs);

    // 2. FTB Quests
    let lang = load_ftb_view_lang(&ftb_root);
    let ch_groups = load_ftb_chapter_groups(&ftb_root);
    let mut ftb_chs: Vec<(usize, i32, QuestChapterView)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(ftb_root.join("chapters")) {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|s| s.to_str()) == Some("snbt")).collect();
        files.sort();
        for p in files {
            if let Some((gid, order, ch)) = parse_ftb_chapter_for_view(&p, &lang) {
                if !ch.quests.is_empty() {
                    let g_idx = ch_groups.iter().position(|(id, _)| id == &gid).unwrap_or(999);
                    ftb_chs.push((g_idx, order, ch));
                }
            }
        }
    }
    ftb_chs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.name.cmp(&b.2.name)));
    tree.chapters.extend(ftb_chs.into_iter().map(|(_, _, ch)| ch));
    tree
}

/// Update one quest's title, subtitle and description directly on disk (FTB Quests SNBT or Heracles JSON).
pub fn update_quest_text(
    game_dir: &Path,
    system: &str,
    source_file: &str,
    quest_id: &str,
    new_title: &str,
    new_subtitle: &str,
    new_desc: &str,
) -> Result<(), String> {
    if system == "Odyssey Quests" {
        let on_disk = scan_heracles_disk(&game_dir.join("config/heracles/quests"));
        let path = on_disk
            .get(quest_id)
            .ok_or_else(|| format!("Missão '{quest_id}' não encontrada no disco."))?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("Falha ao ler missão: {e}"))?;
        let mut v: Value = serde_json::from_str(&text).map_err(|e| format!("JSON inválido: {e}"))?;
        v["display"]["title"]["text"] = json!(new_title.trim());
        v["display"]["subtitle"]["text"] = json!(new_subtitle.trim());
        let lines: Vec<String> = new_desc.lines().map(|l| l.to_string()).collect();
        v["display"]["description"] = json!(lines);
        return write_atomic(path, &format!("{}\n", serde_json::to_string_pretty(&v).unwrap_or_default()));
    }

    // FTB Quests SNBT: locate the quest block with `id: "<quest_id>"` and rewrite title/subtitle/description.
    let path = Path::new(source_file);
    let text = std::fs::read_to_string(path).map_err(|e| format!("Falha ao ler capítulo: {e}"))?;
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let mut i = 0;
    let mut in_quests = false;
    let mut found_range: Option<(usize, usize)> = None;
    while i < lines.len() {
        let indent = lines[i].bytes().take_while(|&b| b == b'\t').count();
        let t = lines[i].trim();
        if indent == 1 {
            if t == "quests: [" {
                in_quests = true;
            } else if t == "]" {
                in_quests = false;
            }
        } else if in_quests && indent == 2 && t == "{" {
            let start = i;
            let mut end = i;
            let mut matched = false;
            let mut j = i + 1;
            while j < lines.len() {
                let ind = lines[j].bytes().take_while(|&b| b == b'\t').count();
                let lt = lines[j].trim();
                if ind == 2 && lt == "}" {
                    end = j;
                    break;
                }
                if ind == 3 {
                    if let Some(r) = lt.strip_prefix("id:") {
                        if unquote_snbt(r) == quest_id {
                            matched = true;
                        }
                    }
                }
                j += 1;
            }
            if matched && end > start {
                found_range = Some((start, end));
                break;
            }
            i = j;
        }
        i += 1;
    }
    let (start, end) = found_range.ok_or_else(|| format!("Missão '{quest_id}' não encontrada no capítulo."))?;
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len() + 8);
    out_lines.extend_from_slice(&lines[..=start]);
    let mut k = start + 1;
    let mut skip_desc = false;
    while k < end {
        let ind = lines[k].bytes().take_while(|&b| b == b'\t').count();
        let lt = lines[k].trim();
        if skip_desc {
            if ind == 3 && lt == "]" {
                skip_desc = false;
            }
            k += 1;
            continue;
        }
        if ind == 3 {
            if lt.starts_with("title:") || lt.starts_with("subtitle:") {
                k += 1;
                continue;
            }
            if lt == "description: [" {
                skip_desc = true;
                k += 1;
                continue;
            }
            if lt.starts_with("description: [") && lt.ends_with(']') {
                k += 1;
                continue;
            }
        }
        out_lines.push(lines[k].clone());
        k += 1;
    }
    if !new_title.trim().is_empty() {
        out_lines.push(format!("\t\t\ttitle: {}", snbt_quote(new_title.trim())));
    }
    if !new_subtitle.trim().is_empty() {
        out_lines.push(format!("\t\t\tsubtitle: {}", snbt_quote(new_subtitle.trim())));
    }
    let desc_lines: Vec<&str> = new_desc.lines().collect();
    if !desc_lines.is_empty() && !(desc_lines.len() == 1 && desc_lines[0].trim().is_empty()) {
        out_lines.push("\t\t\tdescription: [".to_string());
        for dl in desc_lines {
            out_lines.push(format!("\t\t\t\t{}", snbt_quote(dl)));
        }
        out_lines.push("\t\t\t]".to_string());
    }
    out_lines.extend_from_slice(&lines[end..]);
    write_atomic(path, &format!("{}\n", out_lines.join("\n")))
}

/// Rename an FTB Quests chapter directly in its `.snbt` file.
pub fn rename_chapter(game_dir: &Path, system: &str, source_file: &str, new_name: &str) -> Result<(), String> {
    let clean = new_name.trim();
    if clean.is_empty() {
        return Err("Digite um nome para o capítulo.".into());
    }
    if system != "FTB Quests" {
        return Err("Para renomear capítulos do Odyssey Quests, peça à IA.".into());
    }
    let _ = game_dir;
    let path = Path::new(source_file);
    let text = std::fs::read_to_string(path).map_err(|e| format!("Falha ao ler capítulo: {e}"))?;
    let mut out: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in text.lines() {
        let ind = line.bytes().take_while(|&b| b == b'\t').count();
        if ind == 1 && line.trim().starts_with("title:") {
            out.push(format!("\ttitle: {}", snbt_quote(clean)));
            replaced = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !replaced {
        if let Some(pos) = out.iter().position(|l| l.trim().starts_with("id:")) {
            out.insert(pos + 1, format!("\ttitle: {}", snbt_quote(clean)));
        }
    }
    write_atomic(path, &format!("{}\n", out.join("\n")))
}

// ---------- AI tools: read the whole quest book and edit existing quests ----------

fn chapter_stem(c: &QuestChapterView) -> String {
    Path::new(&c.source_file).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn find_chapter<'a>(tree: &'a QuestTreeView, wanted: &str) -> Result<&'a QuestChapterView, String> {
    let w = strip_mc_codes(wanted).trim().to_lowercase();
    let all = || tree.chapters.iter().map(|c| format!("\"{}\" ({})", c.name, c.system)).collect::<Vec<_>>().join(", ");
    if tree.chapters.is_empty() {
        return Err("This pack has no quest chapters yet. Create one with write_ftb_quests (FTB Quests) or write_quests (Odyssey Quests).".into());
    }
    let exact: Vec<&QuestChapterView> =
        tree.chapters.iter().filter(|c| strip_mc_codes(&c.name).to_lowercase() == w || c.id.to_lowercase() == w || chapter_stem(c) == w).collect();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    let part: Vec<&QuestChapterView> = tree.chapters.iter().filter(|c| strip_mc_codes(&c.name).to_lowercase().contains(&w)).collect();
    if part.len() == 1 {
        return Ok(part[0]);
    }
    if exact.len() > 1 || part.len() > 1 {
        return Err(format!("More than one chapter matches \"{wanted}\". Use the exact name or file. Chapters: {}", all()));
    }
    Err(format!("No chapter called \"{wanted}\". Chapters in this pack: {}", all()))
}

fn find_quest<'a>(ch: &'a QuestChapterView, id: &str, title: &str) -> Result<&'a QuestNodeView, String> {
    let id = id.trim();
    if !id.is_empty() {
        if let Some(q) = ch.quests.iter().find(|q| q.id.eq_ignore_ascii_case(id)) {
            return Ok(q);
        }
    }
    let key = if title.trim().is_empty() { id.to_lowercase() } else { strip_mc_codes(title).trim().to_lowercase() };
    if key.is_empty() {
        return Err("Pass quest_id (from read_quest_book) or quest (the quest's title).".into());
    }
    let exact: Vec<&QuestNodeView> = ch.quests.iter().filter(|q| strip_mc_codes(&q.title).to_lowercase() == key).collect();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    let part: Vec<&QuestNodeView> = ch.quests.iter().filter(|q| strip_mc_codes(&q.title).to_lowercase().contains(&key)).collect();
    if part.len() == 1 {
        return Ok(part[0]);
    }
    let list: Vec<String> = ch.quests.iter().take(60).map(|q| format!("{} = \"{}\"", q.id, q.title)).collect();
    Err(format!(
        "{} quest in \"{}\" matches \"{}\". Use quest_id. Quests: {}",
        if exact.len() + part.len() > 1 { "More than one" } else { "No" },
        ch.name,
        if title.trim().is_empty() { id } else { title.trim() },
        list.join("; ")
    ))
}

/// Keep a copy of a quest file before the AI changes it (`.packpilot-backups/quests/`).
fn backup_quest_file(game_dir: &Path, path: &Path) -> Option<String> {
    let dir = game_dir.join(".packpilot-backups").join("quests");
    std::fs::create_dir_all(&dir).ok()?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let mut name = format!("{}-{nanos:09}-{}", crate::storage::now_secs(), path.file_name()?.to_string_lossy());
    let mut n = 1;
    while dir.join(&name).exists() {
        name = format!("{}-{nanos:09}-{n}-{}", crate::storage::now_secs(), path.file_name()?.to_string_lossy());
        n += 1;
    }
    std::fs::copy(path, dir.join(&name)).ok()?;
    Some(name)
}

/// Lines (start "{", end "}") of the FTB quest block whose `id` is `quest_id`.
fn ftb_quest_range(lines: &[String], quest_id: &str) -> Option<(usize, usize)> {
    let mut i = 0;
    let mut in_quests = false;
    while i < lines.len() {
        let indent = lines[i].bytes().take_while(|&b| b == b'\t').count();
        let t = lines[i].trim();
        if indent == 1 {
            if t == "quests: [" {
                in_quests = true;
            } else if t == "]" {
                in_quests = false;
            }
        } else if in_quests && indent == 2 && t == "{" {
            let start = i;
            let mut j = i + 1;
            let mut matched = false;
            while j < lines.len() {
                let ind = lines[j].bytes().take_while(|&b| b == b'\t').count();
                let lt = lines[j].trim();
                if ind == 2 && lt == "}" {
                    break;
                }
                if ind == 3 {
                    if let Some(r) = lt.strip_prefix("id:") {
                        if unquote_snbt(r).eq_ignore_ascii_case(quest_id) {
                            matched = true;
                        }
                    }
                }
                j += 1;
            }
            if matched && j < lines.len() {
                return Some((start, j));
            }
            i = j;
        }
        i += 1;
    }
    None
}

/// Tool: `read_quest_book` — every chapter of every quest system, with real quest ids.
pub fn read_quest_book(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let tree = load_quest_tree(&game_dir);
    let wanted = args["chapter"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let mut chapters = vec![];
    match wanted {
        Some(w) => {
            let ch = find_chapter(&tree, w)?;
            let quests: Vec<Value> = ch
                .quests
                .iter()
                .map(|q| {
                    json!({
                        "id": q.id, "title": q.title, "subtitle": q.subtitle, "description": q.description,
                        "icon": q.icon_id, "dependsOn": q.depends_on, "tasks": q.tasks, "rewards": q.rewards,
                    })
                })
                .collect();
            chapters.push(json!({"name": ch.name, "system": ch.system, "file": chapter_stem(ch), "questCount": ch.quests.len(), "quests": quests}));
        }
        None => {
            for ch in &tree.chapters {
                let titles: Vec<String> = ch.quests.iter().take(40).map(|q| format!("{} = {}", q.id, q.title)).collect();
                chapters.push(json!({
                    "name": ch.name, "system": ch.system, "file": chapter_stem(ch),
                    "questCount": ch.quests.len(), "quests": titles,
                }));
            }
        }
    }
    let mut log_errors = scan_log_errors(&game_dir, "ftbquests");
    log_errors.extend(scan_log_errors(&game_dir, "heracles"));
    Ok(json!({
        "gameDir": game_dir.to_string_lossy(),
        "ftbQuestsInstalled": tree.ftb_installed,
        "odysseyQuestsInstalled": tree.heracles_installed,
        "chapters": chapters,
        "loadErrors": log_errors,
        "next": if wanted.is_some() {
            "To change one of these quests use edit_quest with its id. To add quests to an FTB chapter Packpilot made, call write_ftb_quests again with the same chapter name; for a chapter that came with the pack, create a new chapter instead of rewriting it."
        } else {
            "Call read_quest_book again with chapter for full details (tasks, rewards, texts) before editing."
        },
    }))
}

/// Tool: `edit_quest` — change an existing quest (any chapter, including ones that came with the
/// pack): its texts, an item it asks for or gives, remove it, or rename its chapter.
pub fn edit_quest(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let chapter = args["chapter"].as_str().unwrap_or("").trim();
    if chapter.is_empty() {
        return Err("Pass chapter (its name from read_quest_book).".into());
    }
    let tree = load_quest_tree(&game_dir);
    let ch = find_chapter(&tree, chapter)?.clone();
    let is_ftb = ch.system == "FTB Quests";
    let mut done: Vec<String> = vec![];
    let mut backups: Vec<String> = vec![];

    // Rename the chapter.
    if let Some(new_name) = args["new_chapter_name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        if !is_ftb {
            return Err("Odyssey Quests chapters are renamed with write_quests (write the chapter under the new name, then quests:[] on the old one).".into());
        }
        backups.extend(backup_quest_file(&game_dir, Path::new(&ch.source_file)));
        rename_chapter(&game_dir, &ch.system, &ch.source_file, new_name)?;
        let root = game_dir.join("config").join("ftbquests").join("quests");
        if ftb_uses_lang(&root) {
            let stem = Path::new(&ch.source_file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            ftb_lang_apply(&root, &[(format!("chapter.{}.title", ch.id), Some(Snbt::Str(new_name.to_string())))], &ftb_lang_target(&root, &stem))?;
        }
        // Keep Packpilot's own record in step, so later writes find the chapter under its new name.
        let mut manifest = load_ftb_manifest(&root);
        if let Some(old_key) = manifest.chapters.iter().find(|(_, r)| r.chapter_id.eq_ignore_ascii_case(&ch.id)).map(|(k, _)| k.clone()) {
            if let Some(rec) = manifest.chapters.remove(&old_key) {
                manifest.chapters.insert(new_name.to_string(), rec);
                write_atomic(&root.join(".modbot-ftbquests.json"), &format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap_or_default()))?;
            }
        }
        done.push(format!("chapter renamed to \"{new_name}\""));
    }

    let has_quest_arg = args["quest_id"].as_str().map_or(false, |s| !s.trim().is_empty()) || args["quest"].as_str().map_or(false, |s| !s.trim().is_empty());
    if !has_quest_arg {
        if done.is_empty() {
            return Err("Say which quest to change (quest_id or quest), or pass new_chapter_name.".into());
        }
        return Ok(json!({"success": true, "chapter": ch.name, "changed": done, "backups": backups, "next": "Restart the game (or /reload in FTB edit mode) to see it."}));
    }
    let q = find_quest(&ch, args["quest_id"].as_str().unwrap_or(""), args["quest"].as_str().unwrap_or(""))?.clone();

    // Remove the quest (and every link to it).
    if args["remove"].as_bool() == Some(true) {
        if is_ftb {
            let path = Path::new(&ch.source_file);
            backups.extend(backup_quest_file(&game_dir, path));
            let text = std::fs::read_to_string(path).map_err(|e| format!("Falha ao ler capítulo: {e}"))?;
            let lines: Vec<String> = text.lines().map(String::from).collect();
            let (start, end) = ftb_quest_range(&lines, &q.id).ok_or_else(|| format!("Quest {} not found in the chapter file.", q.id))?;
            let quoted = format!("\"{}\"", q.id);
            let mut out: Vec<String> = vec![];
            for (n, l) in lines.iter().enumerate() {
                if n >= start && n <= end {
                    continue;
                }
                if l.trim().eq_ignore_ascii_case(&quoted) {
                    continue;
                }
                if l.contains("dependencies:") && l.contains(&quoted) {
                    let cleaned = l.replace(&format!("{quoted}, "), "").replace(&format!(", {quoted}"), "").replace(&quoted, "");
                    out.push(cleaned);
                    continue;
                }
                out.push(l.clone());
            }
            write_atomic(path, &format!("{}\n", out.join("\n")))?;
        } else {
            let on_disk = scan_heracles_disk(&game_dir.join("config/heracles/quests"));
            let path = on_disk.get(&q.id).ok_or_else(|| format!("Quest {} not found on disk.", q.id))?.clone();
            backups.extend(backup_quest_file(&game_dir, &path));
            std::fs::remove_file(&path).map_err(|e| format!("Não consegui remover a missão: {e}"))?;
            for (_, other) in on_disk.iter().filter(|(id, _)| **id != q.id) {
                let Ok(t) = std::fs::read_to_string(other) else { continue };
                let Ok(mut v) = serde_json::from_str::<Value>(&t) else { continue };
                if let Some(deps) = v["dependencies"].as_array_mut() {
                    let before = deps.len();
                    deps.retain(|d| d.as_str() != Some(q.id.as_str()));
                    if deps.len() != before {
                        let _ = write_atomic(other, &format!("{}\n", serde_json::to_string_pretty(&v).unwrap_or_default()));
                    }
                }
            }
        }
        done.push(format!("quest \"{}\" removed", q.title));
        return Ok(json!({"success": true, "chapter": ch.name, "quest": q.id, "changed": done, "backups": backups, "next": "Restart the game to see it."}));
    }

    // Swap an item the quest asks for or gives (checked against the installed mods).
    if let Some(rep) = args["replace_item"].as_object() {
        let from = rep.get("from").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let to_raw = rep.get("to").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if from.is_empty() || to_raw.is_empty() {
            return Err("replace_item needs from and to (item ids like minecraft:iron_ingot).".into());
        }
        // "iron_ingot" means "minecraft:iron_ingot", as in the game.
        let from = if from.contains(':') { from } else { format!("minecraft:{from}") };
        let reg = scan_registry(&game_dir, args["mc_version"].as_str());
        let to = reg.check_resource("item", &to_raw, "replace_item.to", false)?;
        let (from_q, to_q) = (format!("\"{from}\""), format!("\"{to}\""));
        if is_ftb {
            let path = Path::new(&ch.source_file);
            let text = std::fs::read_to_string(path).map_err(|e| format!("Falha ao ler capítulo: {e}"))?;
            let mut lines: Vec<String> = text.lines().map(String::from).collect();
            let (start, end) = ftb_quest_range(&lines, &q.id).ok_or_else(|| format!("Quest {} not found in the chapter file.", q.id))?;
            let mut hits = 0;
            for l in lines.iter_mut().take(end + 1).skip(start) {
                if l.contains(&from_q) {
                    hits += l.matches(&from_q).count();
                    *l = l.replace(&from_q, &to_q);
                }
            }
            if hits == 0 {
                return Err(format!("Quest \"{}\" doesn't use {from}. Its tasks: {:?}; rewards: {:?}", q.title, q.tasks, q.rewards));
            }
            backups.extend(backup_quest_file(&game_dir, path));
            write_atomic(path, &format!("{}\n", lines.join("\n")))?;
        } else {
            let on_disk = scan_heracles_disk(&game_dir.join("config/heracles/quests"));
            let path = on_disk.get(&q.id).ok_or_else(|| format!("Quest {} not found on disk.", q.id))?.clone();
            let text = std::fs::read_to_string(&path).map_err(|e| format!("Falha ao ler missão: {e}"))?;
            if !text.contains(&from_q) {
                return Err(format!("Quest \"{}\" doesn't use {from}.", q.title));
            }
            backups.extend(backup_quest_file(&game_dir, &path));
            write_atomic(&path, &text.replace(&from_q, &to_q))?;
        }
        done.push(format!("{from} → {to}"));
    }

    // Texts: whatever isn't given stays as it is.
    let new_title = args["title"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let new_sub = args["subtitle"].as_str().map(str::trim);
    let new_desc: Option<String> = match &args["description"] {
        Value::Array(a) => Some(a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n")),
        Value::String(s) => Some(s.clone()),
        _ => None,
    };
    if new_title.is_some() || new_sub.is_some() || new_desc.is_some() {
        let title = new_title.map(String::from).unwrap_or_else(|| q.title.clone());
        let sub = new_sub.map(String::from).unwrap_or_else(|| q.subtitle.clone());
        let desc = new_desc.clone().unwrap_or_else(|| q.description.join("\n"));
        if is_ftb {
            backups.extend(backup_quest_file(&game_dir, Path::new(&ch.source_file)));
        }
        update_quest_text(&game_dir, &ch.system, &ch.source_file, &q.id, &title, &sub, &desc)?;
        if is_ftb {
            // FTB Quests 1.21 keeps texts in translation files (English, Portuguese, sometimes one file
            // per chapter), and those win over the chapter file: change the text in every one that has it.
            let root = game_dir.join("config").join("ftbquests").join("quests");
            if ftb_uses_lang(&root) {
                let mut changes: Vec<(String, Option<Snbt>)> = vec![];
                if let Some(t) = new_title {
                    changes.push((format!("quest.{}.title", q.id), Some(Snbt::Str(t.to_string()))));
                }
                if let Some(s) = new_sub {
                    let k = format!("quest.{}.quest_subtitle", q.id);
                    changes.push((k, if s.is_empty() { None } else { Some(Snbt::Str(s.to_string())) }));
                }
                if let Some(d) = new_desc.as_ref() {
                    let k = format!("quest.{}.quest_desc", q.id);
                    let lines: Vec<Snbt> = d.lines().map(|l| Snbt::Str(l.to_string())).collect();
                    changes.push((k, if d.trim().is_empty() { None } else { Some(Snbt::List(lines)) }));
                }
                let stem = Path::new(&ch.source_file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                ftb_lang_apply(&root, &changes, &ftb_lang_target(&root, &stem))?;
            }
        }
        done.push("texts updated".into());
    }
    if done.is_empty() {
        return Err("Nothing to change: pass title, subtitle, description, replace_item, remove or new_chapter_name.".into());
    }
    Ok(json!({"success": true, "chapter": ch.name, "quest": q.id, "title": new_title.unwrap_or(&q.title), "changed": done, "backups": backups, "next": "Restart the game to see the change."}))
}

fn hex16(seed: &str) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(seed.as_bytes());
    h.digest().to_string()[..16].to_ascii_uppercase()
}

/// Create a starter chapter directly on disk (FTB Quests by default, or Heracles if already in use).
pub fn create_chapter_starter(game_dir: &Path, title: &str) -> Result<String, String> {
    let clean = title.trim();
    if clean.is_empty() {
        return Err("Digite o nome do novo capítulo.".into());
    }
    let heracles_dir = game_dir.join("config/heracles");
    let ftb_dir = game_dir.join("config/ftbquests/quests");
    if heracles_dir.is_dir() && !ftb_dir.is_dir() {
        write_quests(&json!({
            "game_dir": game_dir.to_string_lossy(),
            "chapter": clean,
            "append": true,
            "quests": [{
                "id": "inicio",
                "title": clean,
                "subtitle": "Primeiro passo deste capítulo",
                "description": ["Complete esta etapa para abrir o restante da trilha."],
                "icon": "minecraft:book",
                "tasks": [{"kind": "manual", "text": "Ler e começar o capítulo"}],
                "rewards": [{"kind": "xp", "points": 25}]
            }]
        }))?;
        return Ok(clean.to_string());
    }
    // The chapter goes through the same writer the AI uses, so the AI can grow it later (append).
    let ftb_root = game_dir.join("config/ftbquests/quests");
    let manifest = load_ftb_manifest(&ftb_root);
    let taken_by_pack = load_quest_tree(game_dir).chapters.iter().any(|c| c.system == "FTB Quests" && strip_ftb_codes(&c.name).eq_ignore_ascii_case(clean));
    if manifest.chapters.contains_key(clean) || taken_by_pack {
        return Err(format!("Já existe um capítulo chamado \"{clean}\". Escolha outro nome."));
    }
    let (pack_mc, _) = crate::libfix::pack_versions(game_dir);
    if let Some(mc) = pack_mc.filter(|_| clean.chars().count() <= 48 && !clean.contains('/') && !clean.contains('\\')) {
        let written = write_ftb_quests(&json!({
            "game_dir": game_dir.to_string_lossy(),
            "mc_version": mc,
            "chapter": clean,
            "archetype": "ladder",
            "start": {
                "id": "inicio",
                "title": clean,
                "subtitle": "Primeiro passo",
                "description": ["Complete esta missão para iniciar o capítulo."],
                "tasks": [{"kind": "checkmark"}],
                "rewards": [{"kind": "xp", "points": 25}]
            }
        }));
        if written.is_ok() {
            return Ok(clean.to_string());
        }
    }
    // FTB Quests starter SNBT chapter
    std::fs::create_dir_all(ftb_dir.join("chapters")).map_err(|e| format!("Falha ao criar pasta: {e}"))?;
    let slug: String = clean
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let slug = if slug.is_empty() { "novo_capitulo".into() } else { slug };
    let mut path = ftb_dir.join("chapters").join(format!("{slug}.snbt"));
    let mut suffix = 2usize;
    while path.exists() {
        path = ftb_dir.join("chapters").join(format!("{slug}_{suffix}.snbt"));
        suffix += 1;
    }
    let ch_id = hex16(&format!("ch:{clean}:{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1)));
    let q_id = hex16(&format!("q1:{clean}:{ch_id}"));
    let t_id = hex16(&format!("t1:{clean}:{q_id}"));
    let r_id = hex16(&format!("r1:{clean}:{q_id}"));
    let snbt = format!(
        "{{\n\tdefault_hide_dependency_lines: false\n\tdefault_quest_shape: \"rsquare\"\n\tfilename: {}\n\tgroup: \"\"\n\ticon: \"minecraft:book\"\n\tid: {}\n\torder_index: 99\n\tquest_links: [ ]\n\tquests: [\n\t\t{{\n\t\t\tdescription: [\n\t\t\t\t\"Complete esta missão para iniciar o capítulo.\"\n\t\t\t]\n\t\t\tid: {}\n\t\t\trewards: [{{\n\t\t\t\tid: {}\n\t\t\t\ttype: \"xp\"\n\t\t\t\txp: 25\n\t\t\t}}]\n\t\t\tsubtitle: \"Primeiro passo\"\n\t\t\ttasks: [{{\n\t\t\t\tid: {}\n\t\t\t\ttitle: \"Começar\"\n\t\t\t\ttype: \"checkmark\"\n\t\t\t}}]\n\t\t\ttitle: {}\n\t\t\tx: 0.0d\n\t\t\ty: 0.0d\n\t\t}}\n\t]\n\ttitle: {}\n}}\n",
        snbt_quote(path.file_stem().and_then(|s| s.to_str()).unwrap_or("chapter")),
        snbt_quote(&ch_id),
        snbt_quote(&q_id),
        snbt_quote(&r_id),
        snbt_quote(&t_id),
        snbt_quote(clean),
        snbt_quote(clean),
    );
    write_atomic(&path, &snbt)?;
    Ok(clean.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mbl-quests-unit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_fake_jar(path: &Path, mod_id: &str, ns: &str, lang: Value, extra_files: &[(&str, &str)]) {
        let f = std::fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(json!({"id": mod_id}).to_string().as_bytes()).unwrap();
        zw.start_file(format!("assets/{ns}/lang/en_us.json"), zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(lang.to_string().as_bytes()).unwrap();
        for (p, body) in extra_files {
            zw.start_file(*p, zip::write::SimpleFileOptions::default()).unwrap();
            zw.write_all(body.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn registry_and_heracles_quests_work_end_to_end() {
        let root = tmp_dir("heracles");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        write_fake_jar(&root.join("mods/odyssey-quests.jar"), "heracles", "heracles", json!({}), &[]);
        write_fake_jar(
            &root.join("mods/create.jar"),
            "create",
            "create",
            json!({
                "item.create.andesite_alloy": "Andesite Alloy",
                "block.create.mechanical_press": "Mechanical Press",
                "entity.create.contraption": "Contraption"
            }),
            &[],
        );

        let reg = read_mod_registry(&json!({"game_dir": root.to_string_lossy(), "query": "alloy"})).unwrap();
        assert_eq!(reg["total"], json!(1));
        assert_eq!(reg["rows"][0]["id"], json!("create:andesite_alloy"));

        // Invalid mod item id rejected with suggestion
        let err = write_quests(&json!({
            "game_dir": root.to_string_lossy(),
            "chapter": "Getting Started",
            "quests": [{
                "id": "q1",
                "title": "Bad Item",
                "tasks": [{"kind": "collect", "item": "create:andesite_ingot"}]
            }]
        }))
        .unwrap_err();
        assert!(err.contains("andesite_alloy"));

        // Valid chapter writes Heracles JSON + groups.txt
        let res = write_quests(&json!({
            "game_dir": root.to_string_lossy(),
            "chapter": "Getting Started",
            "quests": [
                {
                    "id": "welcome",
                    "title": "Welcome",
                    "description": ["Start your journey."],
                    "tasks": [{"kind": "manual", "text": "Read the guide"}],
                    "rewards": [{"kind": "xp", "points": 25}]
                },
                {
                    "id": "alloy",
                    "title": "First Alloy",
                    "depends_on": ["welcome"],
                    "tasks": [{"kind": "collect", "item": "create:andesite_alloy", "amount": 4}],
                    "rewards": [{"kind": "item", "item": "create:mechanical_press", "count": 1}]
                }
            ]
        }))
        .unwrap();
        assert_eq!(res["success"], json!(true));
        assert_eq!(res["questsWritten"], json!(2));

        let qfile = root.join("config/heracles/quests/gettingstarted/mb_getting_started_alloy.json");
        assert!(qfile.is_file());
        let qjson: Value = serde_json::from_str(&std::fs::read_to_string(&qfile).unwrap()).unwrap();
        assert_eq!(qjson["tasks"]["task_1"]["type"], json!("heracles:item"));
        assert_eq!(qjson["tasks"]["task_1"]["item"], json!("create:andesite_alloy"));
        assert_eq!(qjson["dependencies"][0], json!("mb_getting_started_welcome"));

        let listed = list_quests(&json!({"game_dir": root.to_string_lossy()})).unwrap();
        assert_eq!(listed["totalQuests"], json!(2));
        assert_eq!(listed["chapters"][0]["modbot"], json!(true));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ai_reads_and_edits_a_chapter_that_came_with_the_pack() {
        let root = tmp_dir("edit");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        write_fake_jar(&root.join("mods/ftb-quests.jar"), "ftbquests", "ftbquests", json!({}), &[]);
        write_fake_jar(&root.join("mods/mymod.jar"), "mymod", "mymod", json!({"item.mymod.ruby": "Ruby"}), &[]);
        let ch_dir = root.join("config/ftbquests/quests/chapters");
        std::fs::create_dir_all(&ch_dir).unwrap();
        let chapter = "{\n\tid: \"1111111111111111\"\n\tgroup: \"\"\n\torder_index: 0\n\tfilename: \"start\"\n\ttitle: \"Start\"\n\tquests: [\n\t\t{\n\t\t\ttitle: \"Get Iron\"\n\t\t\tx: 0.0d\n\t\t\ty: 0.0d\n\t\t\tid: \"0AAAAAAAAAAAAAA1\"\n\t\t\ttasks: [{\n\t\t\t\tid: \"0BBBBBBBBBBBBBB1\"\n\t\t\t\ttype: \"item\"\n\t\t\t\titem: \"minecraft:iron_ingot\"\n\t\t\t\tcount: 4L\n\t\t\t}]\n\t\t}\n\t\t{\n\t\t\ttitle: \"Get Gem\"\n\t\t\tx: 2.0d\n\t\t\ty: 0.0d\n\t\t\tdependencies: [\"0AAAAAAAAAAAAAA1\"]\n\t\t\tid: \"0AAAAAAAAAAAAAA2\"\n\t\t\ttasks: [{\n\t\t\t\tid: \"0BBBBBBBBBBBBBB2\"\n\t\t\t\ttype: \"item\"\n\t\t\t\titem: \"minecraft:diamond\"\n\t\t\t}]\n\t\t}\n\t]\n}\n";
        std::fs::write(ch_dir.join("start.snbt"), chapter).unwrap();
        let gd = root.to_string_lossy().to_string();

        let book = read_quest_book(&json!({"game_dir": gd})).unwrap();
        assert_eq!(book["chapters"][0]["name"], json!("Start"));
        assert_eq!(book["chapters"][0]["questCount"], json!(2));
        let full = read_quest_book(&json!({"game_dir": gd, "chapter": "start"})).unwrap();
        assert_eq!(full["chapters"][0]["quests"][1]["title"], json!("Get Gem"));

        // A made-up item is refused with a hint; a real one is swapped in.
        assert!(edit_quest(&json!({"game_dir": gd, "chapter": "Start", "quest": "Get Iron", "replace_item": {"from": "minecraft:iron_ingot", "to": "mymod:saphire"}})).is_err());
        let r = edit_quest(&json!({"game_dir": gd, "chapter": "Start", "quest": "Get Iron", "replace_item": {"from": "minecraft:iron_ingot", "to": "mymod:ruby"}})).unwrap();
        assert_eq!(r["success"], json!(true));
        let text = std::fs::read_to_string(ch_dir.join("start.snbt")).unwrap();
        assert!(text.contains("\"mymod:ruby\"") && !text.contains("iron_ingot"));

        // Texts change, the rest stays.
        edit_quest(&json!({"game_dir": gd, "chapter": "Start", "quest_id": "0AAAAAAAAAAAAAA2", "title": "Shiny Gem", "description": ["Find one.", "Deep down."]})).unwrap();
        let text = std::fs::read_to_string(ch_dir.join("start.snbt")).unwrap();
        assert!(text.contains("title: \"Shiny Gem\"") && text.contains("\"Deep down.\"") && text.contains("minecraft:diamond"));

        // Removing a quest also removes the links to it.
        edit_quest(&json!({"game_dir": gd, "chapter": "Start", "quest_id": "0AAAAAAAAAAAAAA1", "remove": true})).unwrap();
        let text = std::fs::read_to_string(ch_dir.join("start.snbt")).unwrap();
        assert!(!text.contains("0AAAAAAAAAAAAAA1"), "{text}");
        let tree = load_quest_tree(&root);
        assert_eq!(tree.chapters[0].quests.len(), 1);

        edit_quest(&json!({"game_dir": gd, "chapter": "Start", "new_chapter_name": "Primeiros passos"})).unwrap();
        assert_eq!(load_quest_tree(&root).chapters[0].name, "Primeiros passos");
        assert!(root.join(".packpilot-backups/quests").read_dir().unwrap().count() >= 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A 1.21 pack keeps its texts in translation files: writing and editing quests must change only
    /// the entries they own (never drop the pack's own texts), in every language that has them.
    #[test]
    fn ftb_lang_files_are_kept_and_chapters_grow_with_append() {
        let root = tmp_dir("ftblang");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        write_fake_jar(&root.join("mods/ftb-quests.jar"), "ftbquests", "ftbquests", json!({}), &[]);
        let q = root.join("config/ftbquests/quests");
        std::fs::create_dir_all(q.join("chapters")).unwrap();
        std::fs::create_dir_all(q.join("lang")).unwrap();
        let chapter = "{\n\tid: \"1111111111111111\"\n\tgroup: \"\"\n\torder_index: 0\n\tfilename: \"start\"\n\tquests: [\n\t\t{\n\t\t\tx: 0.0d\n\t\t\ty: 0.0d\n\t\t\tid: \"0AAAAAAAAAAAAAA1\"\n\t\t\ttasks: [{\n\t\t\t\tid: \"0BBBBBBBBBBBBBB1\"\n\t\t\t\ttype: \"checkmark\"\n\t\t\t}]\n\t\t}\n\t\t{\n\t\t\tx: 2.0d\n\t\t\ty: 0.0d\n\t\t\tdependencies: [\"0AAAAAAAAAAAAAA1\"]\n\t\t\tid: \"0AAAAAAAAAAAAAA2\"\n\t\t\ttasks: [{\n\t\t\t\tid: \"0BBBBBBBBBBBBBB2\"\n\t\t\t\ttype: \"checkmark\"\n\t\t\t}]\n\t\t}\n\t]\n}\n";
        std::fs::write(q.join("chapters/start.snbt"), chapter).unwrap();
        let en = "{\n\tchapter.1111111111111111.title: \"Start\"\n\tfile.0000000000000001.title: \"Pack Quests\"\n\tquest.0AAAAAAAAAAAAAA1.quest_desc: [\"Mine some iron.\"]\n\tquest.0AAAAAAAAAAAAAA1.title: \"Get Iron\"\n\tquest.0AAAAAAAAAAAAAA2.title: \"Get Gem\"\n}\n";
        std::fs::write(q.join("lang/en_us.snbt"), en).unwrap();
        std::fs::write(q.join("lang/pt_br.snbt"), "{\n\tquest.0AAAAAAAAAAAAAA2.title: \"Pegue a gema\"\n}\n").unwrap();
        let gd = root.to_string_lossy().to_string();

        // A new chapter continues the pack's progression and leaves the pack's texts alone.
        let first = write_ftb_quests(&json!({
            "game_dir": gd, "mc_version": "1.21.1", "chapter": "Extras",
            "sections": [{"name": "Parte 1", "quests": [
                {"id": "a", "title": "Alpha", "depends_on": ["0aaaaaaaaaaaaaa2"], "tasks": [{"kind": "checkmark"}]},
                {"id": "b", "title": "Beta", "depends_on": ["a"], "tasks": [{"kind": "checkmark"}]}
            ]}]
        }))
        .unwrap();
        let en_after = std::fs::read_to_string(q.join("lang/en_us.snbt")).unwrap();
        assert!(en_after.contains("quest.0AAAAAAAAAAAAAA1.quest_desc: [\"Mine some iron.\"]"), "{en_after}");
        assert!(en_after.contains("file.0000000000000001.title: \"Pack Quests\""), "{en_after}");
        assert!(en_after.contains("Alpha") && en_after.contains("Extras"), "{en_after}");
        let extras = std::fs::read_to_string(q.join("chapters/mb_extras.snbt")).unwrap();
        assert!(extras.contains("\"0AAAAAAAAAAAAAA2\""), "{extras}");

        // append grows the chapter and keeps every quest id.
        let second = write_ftb_quests(&json!({
            "game_dir": gd, "mc_version": "1.21.1", "chapter": "Extras", "append": true,
            "sections": [{"name": "Parte 2", "quests": [{"id": "c", "title": "Gamma", "depends_on": ["b"], "tasks": [{"kind": "checkmark"}]}]}]
        }))
        .unwrap();
        assert_eq!(second["questsInChapter"], json!(3));
        assert_eq!(second["questIds"]["a"], first["questIds"]["a"]);
        assert_eq!(second["questIds"]["b"], first["questIds"]["b"]);
        let tree = load_quest_tree(&root);
        let ex = tree.chapters.iter().find(|c| c.name == "Extras").unwrap();
        assert_eq!(ex.quests.len(), 3);

        // Writing without append replaces the chapter, and its old texts go with it.
        write_ftb_quests(&json!({
            "game_dir": gd, "mc_version": "1.21.1", "chapter": "Extras",
            "start": {"id": "a", "title": "Alpha 2", "tasks": [{"kind": "checkmark"}]}
        }))
        .unwrap();
        let en_after = std::fs::read_to_string(q.join("lang/en_us.snbt")).unwrap();
        assert!(en_after.contains("Alpha 2") && !en_after.contains("Gamma") && !en_after.contains("\"Beta\""), "{en_after}");
        assert!(en_after.contains("Get Iron"));

        // A chapter that came with the pack can't be overwritten.
        assert!(write_ftb_quests(&json!({"game_dir": gd, "mc_version": "1.21.1", "chapter": "start", "start": {"id": "x", "title": "X", "tasks": [{"kind": "checkmark"}]}})).is_err());

        // Editing a text changes it in English and in Portuguese, where the game reads it.
        edit_quest(&json!({"game_dir": gd, "chapter": "Start", "quest_id": "0AAAAAAAAAAAAAA2", "title": "Gema brilhante"})).unwrap();
        edit_quest(&json!({"game_dir": gd, "chapter": "Start", "quest_id": "0AAAAAAAAAAAAAA1", "description": ["Novo texto", "Linha 2"]})).unwrap();
        let en_after = std::fs::read_to_string(q.join("lang/en_us.snbt")).unwrap();
        let pt_after = std::fs::read_to_string(q.join("lang/pt_br.snbt")).unwrap();
        assert!(en_after.contains("quest.0AAAAAAAAAAAAAA2.title: \"Gema brilhante\""), "{en_after}");
        assert!(pt_after.contains("quest.0AAAAAAAAAAAAAA2.title: \"Gema brilhante\""), "{pt_after}");
        assert!(en_after.contains("\"Linha 2\"") && !en_after.contains("Mine some iron"), "{en_after}");
        let tree = load_quest_tree(&root);
        let st = tree.chapters.iter().find(|c| c.name == "Start").unwrap();
        assert!(st.quests.iter().any(|q| q.title == "Gema brilhante"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lang_parser_reads_every_layout() {
        let lines: Vec<String> = "{\n\t\"quest.A.title\": \"Hi: there\"\n\tquest.A.quest_desc: [\n\t\t\"one\"\n\t\t\"two: x\"\n\t]\n\tquest.B.quest_desc: [\"a\", \"b \\\"q\\\"\"]\n}"
            .lines()
            .map(String::from)
            .collect();
        let e = parse_ftb_lang(&lines);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].key, "quest.A.title");
        assert!(matches!(&e[0].val, Snbt::Str(s) if s == "Hi: there"));
        assert!(matches!(&e[1].val, Snbt::List(v) if v.len() == 2));
        assert_eq!((e[1].start, e[1].end), (2, 5));
        assert!(matches!(&e[2].val, Snbt::List(v) if matches!(&v[1], Snbt::Str(s) if s == "b \"q\"")));
    }

    #[test]
    fn ftb_quests_writes_valid_v20_and_v21_snbt() {
        let root = tmp_dir("ftb");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        write_fake_jar(&root.join("mods/ftb-quests.jar"), "ftbquests", "ftbquests", json!({}), &[]);
        write_fake_jar(&root.join("mods/mymod.jar"), "mymod", "mymod", json!({"item.mymod.ruby": "Ruby"}), &[]);

        let res = write_ftb_quests(&json!({
            "game_dir": root.to_string_lossy(),
            "mc_version": "1.21.1",
            "chapter": "Mining",
            "group": "Main Questline",
            "archetype": "ladder",
            "start": {
                "id": "begin",
                "title": "Start Mining",
                "description": ["Find your first ruby."],
                "tasks": [{"kind": "checkmark"}]
            },
            "sections": [{
                "name": "Gems",
                "quests": [{
                    "id": "ruby",
                    "depends_on": ["begin"],
                    "tasks": [{"kind": "collect", "item": "mymod:ruby", "count": 2}],
                    "rewards": [{"kind": "choice", "options": [{"item": "minecraft:torch", "count": 16}, {"item": "minecraft:bread", "count": 8}]}]
                }]
            }]
        }))
        .unwrap();
        assert_eq!(res["success"], json!(true));
        assert_eq!(res["questsWritten"], json!(2));
        assert!(root.join("config/ftbquests/quests/data.snbt").is_file());
        assert!(root.join("config/ftbquests/quests/chapters/mb_mining.snbt").is_file());
        assert!(root.join("config/ftbquests/quests/lang/en_us.snbt").is_file());

        let listed = list_ftb_quests(&json!({"game_dir": root.to_string_lossy(), "mc_version": "1.21.1"})).unwrap();
        assert_eq!(listed["chapters"].as_array().unwrap().len(), 1);
        assert_eq!(listed["chapters"][0]["title"], json!("Mining"));
        assert_eq!(listed["chapters"][0]["questCount"], json!(2));

        let tree = load_quest_tree(&root);
        assert_eq!(tree.chapters.len(), 1);
        assert_eq!(tree.chapters[0].name, "Mining");
        assert_eq!(tree.chapters[0].quests.len(), 2);
        assert!(tree.chapters[0].quests.iter().any(|q| q.title == "Start Mining"));

        // Multiline tasks: [{ ... }] like Prominence II SNBT files
        std::fs::write(
            root.join("config/ftbquests/quests/chapters/ae2_multiline.snbt"),
            "{\n\tid: \"AABBCCDD11223344\"\n\torder_index: 1\n\ttitle: \"AE2\"\n\tquests: [\n\t\t{\n\t\t\tid: \"1122334455667788\"\n\t\t\tdependencies: [\"0000111122223333\"]\n\t\t\ttasks: [{\n\t\t\t\tid: \"9988776655443322\"\n\t\t\t\titem: {\n\t\t\t\t\tCount: 1\n\t\t\t\t\tid: \"ae2:certus_quartz_wrench\"\n\t\t\t\t}\n\t\t\t\ttype: \"item\"\n\t\t\t}]\n\t\t\ttitle: \"Wrench\"\n\t\t\tx: 1.0d\n\t\t\ty: 2.0d\n\t\t}\n\t]\n}\n",
        )
        .unwrap();
        let tree2 = load_quest_tree(&root);
        let ae2 = tree2.chapters.iter().find(|c| c.name == "AE2").unwrap();
        assert_eq!(ae2.quests[0].tasks[0], "item: Certus Quartz Wrench");

        let _ = std::fs::remove_dir_all(&root);
    }
}
