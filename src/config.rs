//! Read and edit Minecraft / mod config files (`options.txt`, `config/**`, `shaderpacks/*.txt`),
//! plus read and set shader pack options directly from a shader pack's `.zip`.

pub mod visual;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_READ_BYTES: usize = 131_072;
const MAX_EDITS: usize = 10;
const MAX_LIST_FILES: usize = 400;
const CONFIG_EXTS: &[&str] = &[
    "toml", "json", "json5", "properties", "cfg", "ini", "txt", "yml", "yaml", "snbt",
];
const SHADER_SRC_EXTS: &[&str] = &[
    "glsl", "vsh", "fsh", "gsh", "csh", "vert", "frag", "geom", "comp",
];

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

fn has_ext(name: &str, exts: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

/// Resolve a relative config path safely inside `game_dir`:
/// allows `<root>.txt`, `config/...` with allowed text extensions, or `shaderpacks/<name>.txt`.
fn resolve_config_file(game_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean = rel.trim().replace('\\', "/");
    if clean.is_empty() || clean.starts_with('/') || clean.contains(':') {
        return Err("file must be a relative path inside the game folder, e.g. 'options.txt' or 'config/sodium-options.json'.".into());
    }
    let rel_path = Path::new(&clean);
    let mut parts: Vec<String> = vec![];
    for c in rel_path.components() {
        match c {
            Component::Normal(s) => {
                let s = s.to_string_lossy().to_string();
                if s.ends_with(".modbot-backup") || s.ends_with(".modbot-tmp") {
                    return Err("Modbot backup/temp files can't be edited directly.".into());
                }
                parts.push(s);
            }
            _ => return Err("file path cannot escape the game folder.".into()),
        }
    }
    if parts.is_empty() {
        return Err("file path is empty.".into());
    }
    let allowed = if parts.len() == 1 {
        has_ext(&parts[0], &["txt"])
    } else if parts[0].eq_ignore_ascii_case("config") || parts[0].eq_ignore_ascii_case("defaultconfigs") {
        let last = parts.last().unwrap();
        !last.starts_with('.') && has_ext(last, CONFIG_EXTS)
    } else if parts.len() == 2 && parts[0].eq_ignore_ascii_case("shaderpacks") {
        has_ext(&parts[1], &["txt"])
    } else {
        false
    };
    if !allowed {
        return Err(format!(
            "\"{rel}\" isn't a supported text config path (allowed: options.txt, config/*.toml|json|properties|cfg|txt|..., or shaderpacks/*.txt)."
        ));
    }
    let mut path=game_dir.to_path_buf();
    for part in parts {
        path.push(part);
        if path.symlink_metadata().is_ok() { crate::packs::plain(&path)?; }
    }
    Ok(path)
}

fn walk_config_dir(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<Value>, truncated: &mut bool) {
    if depth > 4 || *truncated {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= MAX_LIST_FILES {
            *truncated = true;
            return;
        }
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".modbot-backup") || name.ends_with(".modbot-tmp") {
            continue;
        }
        let rel = format!("{prefix}/{name}");
        if ft.is_dir() {
            walk_config_dir(&e.path(), &rel, depth + 1, out, truncated);
        } else if ft.is_file() && has_ext(&name, CONFIG_EXTS) {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(json!({"path": rel, "size": size}));
        }
    }
}

/// List or read text config files in a profile's game folder.
pub fn read_game_config(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let file = args["file"].as_str().unwrap_or("").trim();
    if !file.is_empty() {
        let resolved = resolve_config_file(&game_dir, file)?;
        let bytes = std::fs::read(&resolved).map_err(|_| {
            format!(
                "\"{file}\" doesn't exist in this game folder. List the configs first (call without file) — mod config files only appear after Minecraft has launched once with the mod installed."
            )
        })?;
        let truncated = bytes.len() > MAX_READ_BYTES;
        let slice = &bytes[..bytes.len().min(MAX_READ_BYTES)];
        let content = String::from_utf8_lossy(slice).to_string();
        return Ok(json!({
            "mode": "read",
            "gameDir": game_dir.to_string_lossy(),
            "file": file,
            "content": content,
            "truncated": truncated,
            "size": bytes.len(),
        }));
    }
    let mut files: Vec<Value> = vec![];
    let mut truncated = false;
    if let Ok(rd) = std::fs::read_dir(&game_dir) {
        let mut root: Vec<_> = rd.flatten().collect();
        root.sort_by_key(|e| e.file_name());
        for e in root {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_file() && has_ext(&name, &["txt"]) && !name.ends_with(".modbot-backup") {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                files.push(json!({"path": name, "size": size}));
            }
        }
    }
    walk_config_dir(&game_dir.join("config"), "config", 1, &mut files, &mut truncated);
    if let Ok(rd) = std::fs::read_dir(game_dir.join("shaderpacks")) {
        let mut sh: Vec<_> = rd.flatten().collect();
        sh.sort_by_key(|e| e.file_name());
        for e in sh {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_file() && has_ext(&name, &["txt"]) && !name.ends_with(".modbot-backup") {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                files.push(json!({"path": format!("shaderpacks/{name}"), "size": size}));
            }
        }
    }
    Ok(json!({
        "mode": "list",
        "gameDir": game_dir.to_string_lossy(),
        "files": files,
        "truncated": truncated,
    }))
}

/// Apply 1–10 verbatim find→replace edits atomically to a text config file, creating
/// `<file>.modbot-backup` before the very first edit.
pub fn edit_game_config(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let file = args["file"].as_str().unwrap_or("").trim();
    let resolved = resolve_config_file(&game_dir, file)?;
    let edits = args["edits"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("Pass at least one { find, replace } edit.")?;
    if edits.len() > MAX_EDITS {
        return Err(format!("Too many edits in one call (max {MAX_EDITS}) — split them up."));
    }
    let meta = std::fs::metadata(&resolved).map_err(|_| {
        format!("\"{file}\" doesn't exist in this game folder — call read_game_config first.")
    })?;
    if meta.len() as usize > MAX_READ_BYTES {
        return Err(format!("\"{file}\" is too large to edit safely ({} KB).", meta.len() / 1024));
    }
    let raw = std::fs::read(&resolved).map_err(|e| format!("Could not read \"{file}\": {e}"))?;
    let mut content = String::from_utf8(raw).map_err(|_| {
        format!("\"{file}\" isn't UTF-8 text, so editing it here could corrupt it.")
    })?;

    for (i, edit) in edits.iter().enumerate() {
        let find = edit["find"].as_str().unwrap_or("");
        let replace = edit["replace"].as_str().ok_or_else(|| format!("Edit {} is missing replace.", i + 1))?;
        if find.is_empty() {
            return Err(format!("Edit {} has an empty find — copy the exact text from the file.", i + 1));
        }
        let count = content.matches(find).count();
        if count == 0 {
            return Err(format!(
                "Edit {}: the find text was not found in \"{file}\" (nothing was changed). Re-read the file and copy verbatim.",
                i + 1
            ));
        }
        if count > 1 {
            return Err(format!(
                "Edit {}: the find text occurs {count} times in \"{file}\" (nothing was changed). Include more surrounding text so it matches once.",
                i + 1
            ));
        }
        content = content.replacen(find, replace, 1);
    }

    let backup_path = PathBuf::from(format!("{}.modbot-backup", resolved.to_string_lossy()));
    let mut backup_created = false;
    if !backup_path.exists() {
        std::fs::copy(&resolved, &backup_path)
            .map_err(|e| format!("Could not save backup before editing: {e}"))?;
        backup_created = true;
    }
    let tmp = PathBuf::from(format!("{}.modbot-tmp", resolved.to_string_lossy()));
    std::fs::write(&tmp, content.as_bytes()).map_err(|e| format!("Could not write temp file: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, &resolved) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Could not save \"{file}\": {e}"));
    }
    Ok(json!({
        "success": true,
        "file": file,
        "editsApplied": edits.len(),
        "backupPath": backup_path.to_string_lossy(),
        "backupCreated": backup_created,
    }))
}

// ---------- shader pack options (zip scan + <pack>.txt) ----------

#[derive(Clone, Debug)]
struct ShaderOpt {
    name: String,
    is_toggle: bool,
    default: String,
    allowed: Vec<String>,
    label: String,
    desc: String,
}

fn parse_shader_pack(zip_path: &Path) -> Result<BTreeMap<String, ShaderOpt>, String> {
    let f = std::fs::File::open(zip_path)
        .map_err(|_| format!("Shader pack \"{}\" not found in shaderpacks/.", zip_path.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()))?;
    let mut za = zip::ZipArchive::new(f).map_err(|e| format!("Could not open shader zip: {e}"))?;
    let mut opts: BTreeMap<String, ShaderOpt> = BTreeMap::new();
    let mut labels: BTreeMap<String, String> = BTreeMap::new();
    let mut descs: BTreeMap<String, String> = BTreeMap::new();

    for i in 0..za.len() {
        let Ok(entry) = za.by_index(i) else { continue };
        if !entry.is_file() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let lower = name.to_lowercase();
        let is_src = has_ext(&lower, SHADER_SRC_EXTS);
        let is_lang = lower.ends_with("shaders/lang/en_us.lang") || lower == "shaders/lang/en_us.lang";
        if !is_src && !is_lang {
            continue;
        }
        let mut text = String::new();
        if entry.take(2 * 1024 * 1024).read_to_string(&mut text).is_err() {
            continue;
        }
        if is_lang {
            for line in text.lines() {
                let l = line.trim();
                if let Some((k, v)) = l.split_once('=') {
                    let k = k.trim();
                    let v = strip_mc_codes(v.trim());
                    if let Some(opt) = k.strip_prefix("option.") {
                        if let Some(opt_name) = opt.strip_suffix(".comment") {
                            descs.insert(opt_name.to_string(), v);
                        } else if !opt.contains('.') {
                            labels.insert(opt.to_string(), v);
                        }
                    }
                }
            }
            continue;
        }
        for line in text.lines() {
            parse_shader_define_line(line, &mut opts);
        }
    }
    for (name, opt) in opts.iter_mut() {
        if let Some(l) = labels.get(name) {
            opt.label = l.clone();
        }
        if let Some(d) = descs.get(name) {
            opt.desc = d.clone();
        }
    }
    Ok(opts)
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

fn is_ident(s: &str) -> bool {
    let mut ch = s.chars();
    match ch.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => ch.all(|x| x.is_ascii_alphanumeric() || x == '_'),
        _ => false,
    }
}

fn parse_shader_define_line(line: &str, opts: &mut BTreeMap<String, ShaderOpt>) {
    let trimmed = line.trim();
    let (commented, rest) = if let Some(r) = trimmed.strip_prefix("//") {
        (true, r.trim_start())
    } else {
        (false, trimmed)
    };
    let Some(after) = rest.strip_prefix("#define") else { return };
    if !after.starts_with(char::is_whitespace) {
        return;
    }
    let body = after.trim_start();
    // Choice: `#define NAME VALUE // [v1 v2 v3]` (only uncommented)
    if !commented {
        if let Some((before_c, after_c)) = body.split_once("//") {
            let after_c = after_c.trim_start();
            if let Some(inner) = after_c.strip_prefix('[').and_then(|s| s.split(']').next()) {
                let mut parts = before_c.split_whitespace();
                if let (Some(name), Some(val), None) = (parts.next(), parts.next(), parts.next()) {
                    if is_ident(name) && !opts.contains_key(name) {
                        let mut allowed: Vec<String> = inner.split_whitespace().map(|s| s.to_string()).collect();
                        if !allowed.is_empty() {
                            if !allowed.iter().any(|a| a == val) {
                                allowed.insert(0, val.to_string());
                            }
                            opts.insert(
                                name.to_string(),
                                ShaderOpt {
                                    name: name.to_string(),
                                    is_toggle: false,
                                    default: val.to_string(),
                                    allowed,
                                    label: String::new(),
                                    desc: String::new(),
                                },
                            );
                            return;
                        }
                    }
                }
            }
        }
    }
    // Toggle: `//#define NAME` or `#define NAME` (no value before optional `//`)
    let code = body.split("//").next().unwrap_or("").trim();
    if is_ident(code) && !opts.contains_key(code) {
        opts.insert(
            code.to_string(),
            ShaderOpt {
                name: code.to_string(),
                is_toggle: true,
                default: if commented { "false".into() } else { "true".into() },
                allowed: vec!["true".into(), "false".into()],
                label: String::new(),
                desc: String::new(),
            },
        );
    }
}

fn read_shader_overrides(txt_path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(txt_path) else { return map };
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn same_opt_val(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => (x - y).abs() < 1e-9,
        _ => false,
    }
}

pub fn read_shader_options(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let pack = args["pack"].as_str().unwrap_or("").trim();
    if pack.is_empty() || !crate::minecraft::safe_basename(pack) {
        return Err("pack must be the shader pack's .zip filename from list_shaderpacks.".into());
    }
    let zip_path = game_dir.join("shaderpacks").join(pack);
    let txt_path = resolve_config_file(&game_dir, &format!("shaderpacks/{pack}.txt"))?;
    let all = parse_shader_pack(&zip_path)?;
    let overrides = read_shader_overrides(&txt_path);
    let query = args["query"].as_str().unwrap_or("").trim().to_lowercase();

    if query.is_empty() && args["editor"] != true {
        return Ok(json!({
            "pack": pack,
            "totalOptions": all.len(),
            "overrides": overrides,
            "note": format!("This pack defines {} options. Pass a query (e.g. 'fog', 'night', 'shadow', 'water', 'cloud', 'bright') to inspect matching options.", all.len()),
        }));
    }

    let matched: Vec<&ShaderOpt> = all
        .values()
        .filter(|o| {
            o.name.to_lowercase().contains(&query)
                || o.label.to_lowercase().contains(&query)
                || o.desc.to_lowercase().contains(&query)
        })
        .collect();

    if matched.len() > 60 && args["editor"] != true {
        let names: Vec<&str> = matched.iter().map(|o| o.name.as_str()).collect();
        return Ok(json!({
            "pack": pack,
            "query": query,
            "matchCount": matched.len(),
            "namesOnly": names,
            "note": "More than 60 options matched — narrow the query to see full allowed values and descriptions.",
        }));
    }

    let rows: Vec<Value> = matched
        .into_iter()
        .map(|o| {
            json!({
                "name": o.name,
                "kind": if o.is_toggle { "toggle" } else { "choice" },
                "default": o.default,
                "current": overrides.get(&o.name),
                "allowed": o.allowed,
                "label": o.label,
                "description": o.desc,
            })
        })
        .collect();

    Ok(json!({
        "pack": pack,
        "query": query,
        "matchCount": rows.len(),
        "options": rows,
    }))
}

pub fn set_shader_options(args: &Value) -> Result<Value, String> {
    let game_dir = assert_game_dir(args["game_dir"].as_str().unwrap_or(""))?;
    let pack = args["pack"].as_str().unwrap_or("").trim();
    if pack.is_empty() || !crate::minecraft::safe_basename(pack) {
        return Err("pack must be the shader pack's .zip filename from list_shaderpacks.".into());
    }
    let zip_path = game_dir.join("shaderpacks").join(pack);
    let txt_path = resolve_config_file(&game_dir, &format!("shaderpacks/{pack}.txt"))?;
    let all = parse_shader_pack(&zip_path)?;
    if txt_path.exists() { std::fs::read_to_string(&txt_path).map_err(|e|e.to_string())?; }
    let mut current = read_shader_overrides(&txt_path);

    let to_set = args["options"].as_object();
    let to_reset = args["reset"].as_array();
    if to_set.map(|m| m.is_empty()).unwrap_or(true) && to_reset.map(|a| a.is_empty()).unwrap_or(true) {
        return Err("Pass options to set and/or reset option names.".into());
    }

    let mut applied = vec![];
    if let Some(map) = to_set {
        for (k, v) in map {
            let Some(def) = all.get(k) else {
                return Err(format!("Unknown shader option \"{k}\" in \"{pack}\". Call read_shader_options first — nothing was written."));
            };
            let val_str = match v {
                Value::Bool(b) => if *b { "true".to_string() } else { "false".to_string() },
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.trim().to_string(),
                _ => return Err(format!("Option \"{k}\" has an invalid value type.")),
            };
            if def.is_toggle {
                if val_str != "true" && val_str != "false" {
                    return Err(format!("Toggle \"{k}\" must be true or false (got \"{val_str}\"). Nothing was written."));
                }
            } else if !def.allowed.iter().any(|a| same_opt_val(a, &val_str)) {
                return Err(format!(
                    "Option \"{k}\" doesn't allow \"{val_str}\". Allowed values: {}. Nothing was written.",
                    def.allowed.join(", ")
                ));
            }
            current.insert(k.clone(), val_str.clone());
            applied.push(format!("{k}={val_str}"));
        }
    }
    let mut reset_done = vec![];
    if let Some(arr) = to_reset {
        for v in arr {
            if let Some(k) = v.as_str() {
                if current.remove(k).is_some() {
                    reset_done.push(k.to_string());
                }
            }
        }
    }

    let mut backup_created = false;
    if txt_path.exists() || args["editor"] == true {
        let bak = PathBuf::from(format!("{}.modbot-backup", txt_path.to_string_lossy()));
        if bak.symlink_metadata().is_ok() { crate::packs::plain(&bak)?; }
        if !bak.exists() {
            let original=if txt_path.exists(){std::fs::read(&txt_path).map_err(|e|e.to_string())?}else{vec![]};
            crate::storage::atomic_write(&bak,&original).map_err(|e|e.to_string())?;
            backup_created = true;
        }
    }
    let mut out = String::new();
    for (k, v) in &current {
        out.push_str(&format!("{k}={v}\n"));
    }
    crate::storage::atomic_write(&txt_path,out.as_bytes()).map_err(|e|e.to_string())?;
    Ok(json!({
        "success": true,
        "pack": pack,
        "file": format!("shaderpacks/{pack}.txt"),
        "applied": applied,
        "reset": reset_done,
        "backupCreated": backup_created,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mbl-cfg-unit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn read_and_edit_config_creates_backup_and_rolls_back_on_mismatch() {
        let root = tmp_dir("edit");
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::write(root.join("options.txt"), "renderDistance:8\nfullscreen:false\n").unwrap();
        std::fs::write(root.join("config/my_mod.toml"), "enabled = true\n").unwrap();

        let list = read_game_config(&json!({"game_dir": root.to_string_lossy()})).unwrap();
        assert_eq!(list["mode"], "list");
        let files = list["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);

        // Atomic failure: second edit missing -> nothing written, no backup
        let err = edit_game_config(&json!({
            "game_dir": root.to_string_lossy(),
            "file": "options.txt",
            "edits": [
                {"find": "renderDistance:8", "replace": "renderDistance:16"},
                {"find": "not_here", "replace": "x"}
            ]
        }))
        .unwrap_err();
        assert!(err.contains("not found"));
        assert_eq!(std::fs::read_to_string(root.join("options.txt")).unwrap(), "renderDistance:8\nfullscreen:false\n");
        assert!(!root.join("options.txt.modbot-backup").exists());

        // Valid edit -> applied + backup saved
        let ok = edit_game_config(&json!({
            "game_dir": root.to_string_lossy(),
            "file": "options.txt",
            "edits": [{"find": "renderDistance:8", "replace": "renderDistance:16"}]
        }))
        .unwrap();
        assert_eq!(ok["backupCreated"], json!(true));
        assert_eq!(std::fs::read_to_string(root.join("options.txt")).unwrap(), "renderDistance:16\nfullscreen:false\n");
        assert_eq!(std::fs::read_to_string(root.join("options.txt.modbot-backup")).unwrap(), "renderDistance:8\nfullscreen:false\n");

        // Path traversal rejected
        assert!(read_game_config(&json!({"game_dir": root.to_string_lossy(), "file": "../secret.txt"})).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn visual_fields_preserve_comments_quotes_and_line_endings() {
        let mut text = "# início\r\n[a]\r\nok = true # opção\r\nx:12\r\nurl = \"a # b\"\r\n".to_owned();
        let mut fields = visual::fields(&text, false);
        assert_eq!(fields.len(), 3);
        assert!(fields[0].toggle);
        assert_eq!(fields[2].value, "\"a # b\"");
        fields[1].value = "125".into();
        fields[1].apply(&mut text);
        assert!(text.contains("true # opção\r\nx:125\r\n"));
        let mut json = r#"{"a":true, "b":"oi", "c":[1,2],"n":1}"#.to_owned();
        let mut fields = visual::fields(&json, true);
        assert_eq!(fields.len(), 3);
        fields[1].value = "a\"b".into();
        fields[1].apply(&mut json);
        assert_eq!(json, r#"{"a":true, "b":"a\"b", "c":[1,2],"n":1}"#);
    }

    #[test]
    fn visual_diff_aligns_insertions() {
        assert_eq!(visual::diff("a\nb\nc\n","x\na\nb\nd\n"),["+ x","- c","+ d"]);
        assert!(visual::diff("a","a").is_empty());
    }

    #[test]
    fn visual_save_preserves_first_backup_and_rejects_stale_edits() {
        let root = tmp_dir("visual");
        let file = "defaultconfigs/sub/a.toml";
        std::fs::create_dir_all(root.join("defaultconfigs/sub")).unwrap();
        std::fs::write(root.join(file),"x=1").unwrap();
        assert_eq!(visual::files(&root).unwrap(),[file]);
        visual::save(&root,file,"x=1",Some("x=2")).unwrap();
        assert!(visual::save(&root,file,"x=1",Some("x=3")).is_err());
        visual::save(&root,file,"x=2",Some("x=3")).unwrap();
        assert_eq!(visual::save(&root,file,"x=3",None).unwrap(),"x=1");
        assert_eq!(crate::packs::load(&root).unwrap().events.len(),3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shader_presets_only_choose_declared_values() {
        let o=json!({"name":"SHADOW_MAP_RESOLUTION","default":"1024","allowed":["2048","512","1024"]});
        assert_eq!(visual::preset(&o,0).unwrap(),"512");
        assert_eq!(visual::preset(&o,1).unwrap(),"1024");
        assert_eq!(visual::preset(&o,2).unwrap(),"2048");
        assert!(visual::preset(&json!({"name":"SHADOW_BIAS"}),0).is_none());
        assert_eq!(visual::preset(&json!({"name":"BLOOM","kind":"toggle"}),0).unwrap(),"false");
    }

    #[test]
    fn shader_options_read_and_write() {
        let root = tmp_dir("shader");
        std::fs::create_dir_all(root.join("shaderpacks")).unwrap();
        let zp = root.join("shaderpacks/TestShader.zip");
        let f = std::fs::File::create(&zp).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("shaders/lib/settings.glsl", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(b"//#define VIGNETTE\n#define FOG_DENSITY 1.0 // [0.5 1.0 1.5 2.0]\n").unwrap();
        zw.start_file("shaders/lang/en_us.lang", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(b"option.FOG_DENSITY=Fog Density\noption.FOG_DENSITY.comment=Controls atmospheric fog.\n").unwrap();
        zw.finish().unwrap();

        let r = read_shader_options(&json!({"game_dir": root.to_string_lossy(), "pack": "TestShader.zip", "query": "fog"})).unwrap();
        assert_eq!(r["matchCount"], json!(1));
        assert_eq!(r["options"][0]["name"], json!("FOG_DENSITY"));
        assert_eq!(r["options"][0]["label"], json!("Fog Density"));

        // Invalid value refused
        assert!(set_shader_options(&json!({
            "game_dir": root.to_string_lossy(),
            "pack": "TestShader.zip",
            "options": {"FOG_DENSITY": "9.9"}
        }))
        .is_err());

        // Valid write
        let w = set_shader_options(&json!({
            "game_dir": root.to_string_lossy(),
            "pack": "TestShader.zip",
            "options": {"FOG_DENSITY": "1.5", "VIGNETTE": true}
        }))
        .unwrap();
        assert_eq!(w["success"], json!(true));
        let txt = std::fs::read_to_string(root.join("shaderpacks/TestShader.zip.txt")).unwrap();
        assert!(txt.contains("FOG_DENSITY=1.5"));
        assert!(txt.contains("VIGNETTE=true"));
        let file="shaderpacks/TestShader.zip.txt";
        let mut request=json!({"game_dir":root,"pack":"TestShader.zip","editor":true,
            "options":{"FOG_DENSITY":"2.0","UNKNOWN":true}});
        assert_eq!(read_shader_options(&request).unwrap()["matchCount"],2);
        assert!(set_shader_options(&request).is_err());
        assert_eq!(visual::read(&root,file).unwrap(),txt);
        request["options"]=json!({"VIGNETTE":false});
        set_shader_options(&request).unwrap();
        let changed=visual::read(&root,file).unwrap();
        assert_eq!(visual::save(&root,file,&changed,None).unwrap(),txt);

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn rc_stress_shaders() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shader.properties");
    let mut options = BTreeMap::new();
    let mut text = String::new();
    for s in crate::rc_stress::corpus() {
        parse_shader_define_line(&format!("#define FX 1 // [{s}"), &mut options);
        parse_shader_define_line(&format!("//#define {s}"), &mut options);
        text.push_str(&format!("FX={s}\r\n"));
        options.clear();
    }
    std::fs::write(&file, text).unwrap();
    assert!(read_shader_overrides(&file).contains_key("FX"));
}
