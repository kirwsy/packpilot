use super::*;
use crate::{packs, storage};
use std::fs;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn files(root: &Path) -> Result<Vec<String>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
        if !dir.exists() {
            return Ok(());
        }
        packs::plain(dir)?;
        for child in fs::read_dir(dir).map_err(err)? {
            let path = child.map_err(err)?.path();
            let Ok(meta) = packs::plain(&path) else {
                continue;
            };
            let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if meta.is_dir() {
                walk(root, &path, out)?
            } else if has_ext(name, CONFIG_EXTS) {
                out.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                )
            }
        }
        Ok(())
    }
    let mut out = vec![];
    for dir in ["config", "defaultconfigs"] {
        walk(root, &root.join(dir), &mut out)?
    }
    out.sort();
    if root.join("options.txt").is_file() {
        out.insert(0, "options.txt".into())
    }
    Ok(out)
}
fn backup(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".modbot-backup");
    p.into()
}
pub fn has_backup(root: &Path, file: &str) -> bool {
    resolve_config_file(root, file)
        .is_ok_and(|p| packs::plain(&backup(&p)).is_ok_and(|m| m.is_file()))
}
pub fn read(root: &Path, file: &str) -> Result<String> {
    let p = resolve_config_file(root, file)?;
    if packs::plain(&p)?.len() > 4 * 1024 * 1024 {
        return Err("Arquivo maior que 4 MB.".into());
    }
    fs::read_to_string(p).map_err(err)
}
pub fn save(root: &Path, file: &str, old: &str, new: Option<&str>) -> Result<String> {
    let _lock = crate::backup::lock_profile(root)?;
    let p = resolve_config_file(root, file)?;
    let bak = backup(&p);
    if read(root, file)? != old {
        return Err("O arquivo mudou no disco. Abra-o novamente.".into());
    }
    if bak.symlink_metadata().is_ok() {
        packs::plain(&bak)?;
    }
    let (title, text) = if let Some(text) = new {
        if text.len() > 4 * 1024 * 1024 {
            return Err("Arquivo maior que 4 MB.".into());
        }
        if has_ext(file, &["json"]) {
            serde_json::from_str::<Value>(text).map_err(|e| format!("JSON inválido: {e}"))?;
        }
        if !bak.exists() {
            storage::atomic_write(&bak, old.as_bytes()).map_err(err)?;
        }
        ("Editou", text.to_owned())
    } else {
        ("Restaurou", fs::read_to_string(bak).map_err(err)?)
    };
    storage::atomic_write(&p, text.as_bytes()).map_err(err)?;
    packs::note(root, format!("{title} {file}"))?;
    Ok(text)
}

pub struct Field {
    pub key: String,
    pub value: String,
    pub toggle: bool,
    range: std::ops::Range<usize>,
    quoted: bool,
}
impl Field {
    pub fn apply(&self, text: &mut String) {
        let v = if self.quoted {
            json!(self.value).to_string()
        } else {
            self.value.clone()
        };
        text.replace_range(self.range.clone(), &v);
    }
}
pub fn fields(text: &str, json_file: bool) -> Vec<Field> {
    let mut out = vec![];
    if json_file {
        if !matches!(serde_json::from_str::<Value>(text), Ok(Value::Object(_))) {
            return out;
        }
        let mut rest = text.trim_start()[1..].trim_start();
        while !rest.starts_with('}') {
            let mut keys = serde_json::Deserializer::from_str(rest).into_iter::<String>();
            let Some(Ok(key)) = keys.next() else { break };
            rest = rest[keys.byte_offset()..].trim_start()[1..].trim_start();
            let start = text.len() - rest.len();
            let mut vals = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            let Some(Ok(v)) = vals.next() else { break };
            let len = vals.byte_offset();
            if !v.is_array() && !v.is_object() {
                out.push(Field {
                    key,
                    value: v
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| rest[..len].into()),
                    toggle: v.is_boolean(),
                    range: start..start + len,
                    quoted: v.is_string(),
                });
            }
            rest = rest[len..]
                .trim_start()
                .trim_start_matches(',')
                .trim_start();
        }
        return out;
    }
    let mut offset = 0;
    let mut section = "";
    for line in text.split_inclusive('\n') {
        offset += line.len();
        let l = line.trim();
        if l.starts_with('[') {
            section = l;
            continue;
        }
        if l.starts_with(['#', ';', '!']) || l.starts_with("//") {
            continue;
        }
        let Some((k, v)) = line.split_once([':', '=']) else {
            continue;
        };
        let v = v.trim_start();
        let start = offset - v.len();
        let mut quote = None;
        let mut escaped = false;
        let mut end = v.len();
        for (i, c) in v.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if c == '\\' {
                escaped = true;
                continue;
            }
            if quote == Some(c) {
                quote = None
            } else if quote.is_none() {
                if matches!(c, '\'' | '"') {
                    quote = Some(c)
                } else if matches!(c, '#' | ';') && v[..i].ends_with(char::is_whitespace) {
                    end = i;
                    break;
                }
            }
        }
        let val = v[..end].trim_end();
        if k.trim().is_empty() || val.is_empty() || val.starts_with(['[', '{']) {
            continue;
        }
        out.push(Field {
            key: format!("{section} {}", k.trim()).trim().into(),
            value: val.into(),
            toggle: matches!(val, "true" | "false"),
            range: start..start + val.len(),
            quoted: false,
        });
    }
    out
}
pub fn diff(a: &str, b: &str) -> Vec<String> {
    let mut out = vec![];
    let mut left = a.split_inclusive('\n').peekable();
    let mut right = b.split_inclusive('\n').peekable();
    while left.peek().is_some() || right.peek().is_some() {
        if left.peek() == right.peek() {
            left.next();
            right.next();
            continue;
        }
        let skip_left = left.clone().take(32).position(|s| Some(&s) == right.peek());
        let skip_right = right.clone().take(32).position(|s| Some(&s) == left.peek());
        let (del, add) = match (skip_left, skip_right) {
            (Some(x), y) if x <= y.unwrap_or(usize::MAX) => (x, 0),
            (_, Some(y)) => (0, y),
            _ => (1, 1),
        };
        for l in left.by_ref().take(del) {
            out.push(format!("- {}", l.trim_end_matches(['\r', '\n'])))
        }
        for l in right.by_ref().take(add) {
            out.push(format!("+ {}", l.trim_end_matches(['\r', '\n'])))
        }
    }
    out
}
pub fn preset(o: &Value, level: usize) -> Option<String> {
    let key = o["name"].as_str()?.replace('_', "").to_ascii_lowercase();
    if !matches!(
        key.as_str(),
        "shadow"
            | "shadows"
            | "shadowquality"
            | "shadowresolution"
            | "shadowmapresolution"
            | "shadowdistance"
            | "clouds"
            | "cloudquality"
            | "cloudsquality"
            | "volumetricclouds"
            | "waterreflection"
            | "waterreflections"
            | "reflections"
            | "bloom"
            | "ao"
            | "ssao"
            | "ambientocclusion"
            | "renderscale"
            | "renderquality"
            | "renderdistance"
    ) {
        return None;
    }
    if level == 1 {
        return Some(o["default"].as_str()?.into());
    }
    if o["kind"] == "toggle" {
        return Some((level == 2).to_string());
    }
    let mut vals = o["allowed"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let rank = |s: &str| {
        s.parse::<f64>().ok().or_else(|| {
            ["off", "low", "medium", "high", "ultra"]
                .iter()
                .position(|x| s.eq_ignore_ascii_case(x))
                .map(|i| i as f64)
        })
    };
    if !vals.iter().all(|v| rank(v).is_some()) {
        return None;
    }
    vals.sort_by(|a, b| {
        rank(a)
            .partial_cmp(&rank(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Some(
        if level == 0 {
            *vals.first()?
        } else {
            *vals.last()?
        }
        .into(),
    )
}
