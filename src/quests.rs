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

mod registry;
mod heracles;
mod ftb;
mod viewer;

pub use registry::*;
pub use heracles::*;
pub use ftb::*;
pub use viewer::*;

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
