use super::*;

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

// Both SNBT floats and JSON numbers can overflow after scaling to canvas units.
fn coordinate(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

fn unquote_snbt(s: &str) -> String {
    let t = s.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        serde_json::from_str::<String>(t).unwrap_or_else(|_| t[1..t.len() - 1].to_string())
    } else {
        t.trim_matches('"').to_string()
    }
}

pub(super) fn strip_ftb_codes(s: &str) -> String {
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
                    x: coordinate(qx * 58.0),
                    y: coordinate(qy * 54.0),
                    size: if qsize.is_finite() && qsize > 0.0 { qsize } else { 1.0 },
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
                    x: coordinate(x),
                    y: coordinate(y),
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
pub(super) fn ftb_quest_range(lines: &[String], quest_id: &str) -> Option<(usize, usize)> {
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
