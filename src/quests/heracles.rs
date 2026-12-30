use super::*;

// ---------- Odyssey Quests / Heracles ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct HeraclesChapterRec {
    folder: String,
    slug: String,
    order: usize,
    quest_ids: Vec<String>,
    depends_on: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct HeraclesManifest {
    pub(super) version: u32,
    pub(super) chapters: BTreeMap<String, HeraclesChapterRec>,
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

pub(super) fn read_heracles_groups(heracles_dir: &Path) -> Vec<String> {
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

pub(super) fn scan_heracles_disk(quests_dir: &Path) -> BTreeMap<String, PathBuf> {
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

pub(super) fn scan_log_errors(game_dir: &Path, needle: &str) -> Vec<String> {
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
