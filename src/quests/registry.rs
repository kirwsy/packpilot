use super::*;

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

pub(super) struct Registry {
    mods: Vec<ModSummary>,
    entries: Vec<RegEntry>,
    name_map: HashMap<String, String>,
    pub(super) mod_ids: HashSet<String>,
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

pub(super) fn scan_registry(game_dir: &Path, mc_version: Option<&str>) -> Registry {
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
    pub(super) fn name_of(&self, id: &str) -> String {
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
    pub(super) fn check_resource(&self, kind: &str, raw: &str, where_: &str, allow_tag: bool) -> Result<String, String> {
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
