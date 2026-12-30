use super::*;

// ---------- FTB Quests (SNBT, MC 1.20.x & 1.21.x) ----------

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Snbt {
    Bool(bool),
    Byte(i8),
    Int(i32),
    Long(i64),
    Double(f64),
    Str(String),
    List(Vec<Snbt>),
    Obj(Vec<(String, Snbt)>),
}

pub(super) fn snbt_quote(s: &str) -> String {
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
pub(super) struct FtbChapterRec {
    file: String,
    pub(super) chapter_id: String,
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
pub(super) struct FtbManifest {
    version: u32,
    pub(super) chapters: BTreeMap<String, FtbChapterRec>,
    groups: BTreeMap<String, String>, // group_name -> hex_id
}

impl Default for FtbManifest {
    fn default() -> Self {
        FtbManifest { version: 1, chapters: BTreeMap::new(), groups: BTreeMap::new() }
    }
}

pub(super) fn load_ftb_manifest(root: &Path) -> FtbManifest {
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

pub(super) fn ftb_icon_val(v21: bool, id: &str) -> Snbt {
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
pub(super) fn snbt_strings(s: &str) -> Vec<String> {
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
pub(super) struct LangEntry {
    pub(super) key: String,
    pub(super) val: Snbt,
    pub(super) start: usize,
    pub(super) end: usize,
}

pub(super) fn parse_ftb_lang(lines: &[String]) -> Vec<LangEntry> {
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
pub(super) fn read_ftb_lang_file(path: &Path, map: &mut BTreeMap<String, Snbt>) {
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
pub(super) fn ftb_lang_files(root: &Path) -> Vec<PathBuf> {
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
pub(super) fn ftb_uses_lang(root: &Path) -> bool {
    root.join("lang").is_dir()
}

/// Where new texts for the chapter file `file_base` go: `lang/en_us.snbt`, or the chapter's own file
/// when the pack splits its translations per chapter (`lang/en_us/chapters/`).
pub(super) fn ftb_lang_target(root: &Path, file_base: &str) -> PathBuf {
    let single = root.join("lang").join("en_us.snbt");
    let split = root.join("lang").join("en_us");
    if split.is_dir() && !single.is_file() {
        split.join("chapters").join(format!("{file_base}.snbt"))
    } else {
        single
    }
}

pub(super) fn render_lang_entry(key: &str, val: &Snbt, level: usize) -> Vec<String> {
    let pad = "\t".repeat(level);
    format!("{pad}{}: {}", snbt_key(key), format_snbt(val, level)).lines().map(String::from).collect()
}

/// Set (`Some`) or remove (`None`) translation keys. A key is changed in every translation file
/// that has it (English, Portuguese, per-chapter files); a key that's nowhere yet goes to `target`.
pub(super) fn ftb_lang_apply(root: &Path, changes: &[(String, Option<Snbt>)], target: &Path) -> Result<(), String> {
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

#[test]
fn rc_stress_ftb_lang() {
    for s in crate::rc_stress::corpus() {
        let lines: Vec<_> = format!("{{\n\"quest.A.title\": {s}\nkey: [\n{s}").lines().map(str::to_owned).collect();
        for entry in parse_ftb_lang(&lines) {
            assert!(entry.start <= entry.end && entry.end < lines.len());
        }
    }
}
