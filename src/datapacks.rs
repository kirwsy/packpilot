use crate::{backup, minecraft, packs};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, String>;
const GLOBAL: [&str; 4] = [
    "datapacks",
    "openloader/data",
    "config/paxi/datapacks",
    "kubejs/data",
];
const JS: [&str; 3] = ["server_scripts", "client_scripts", "startup_scripts"];
fn component(s: &str) -> bool {
    minecraft::safe_basename(s)
        && !s.contains([':', '\\', '/'])
        && !s.ends_with([' ', '.'])
        && !s.is_empty()
}
fn checked(root: &Path, rel: &str) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in rel.split('/') {
        if !component(part) {
            return Err("Nome de arquivo inválido.".into());
        }
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                #[cfg(windows)]
                let linked = std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0;
                #[cfg(not(windows))]
                let linked = m.is_symlink();
                if linked {
                    return Err("O caminho contém um link.".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(path)
}
fn entries(root: &Path, dir: &str) -> Vec<String> {
    let mut paths = vec![];
    if let Ok(p) = checked(root, dir) {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            let Some(name) = e.file_name().to_str().map(String::from) else {
                continue;
            };
            let rel = format!("{dir}/{name}");
            if checked(root, &rel).is_ok() {
                paths.push(rel)
            }
        }
    }
    paths.sort();
    paths
}
fn zip(rel: &str) -> bool {
    let s = rel.to_lowercase();
    s.ends_with(".zip") || s.ends_with(".zip.disabled")
}
pub fn list(root: &Path) -> Vec<String> {
    let mut dirs = GLOBAL.map(String::from).to_vec();
    dirs.extend(
        entries(root, "saves")
            .into_iter()
            .filter(|s| root.join(s).is_dir())
            .map(|s| format!("{s}/datapacks")),
    );
    let mut out = vec![];
    for d in dirs {
        for s in entries(root, &d) {
            let p = root.join(&s);
            if (p.is_file() && zip(&s))
                || (p.is_dir() && (d == "kubejs/data" || p.join("pack.mcmeta").is_file()))
            {
                out.push(s)
            }
        }
    }
    out
}
pub fn toggle(root: &Path, rel: &str) -> Result<()> {
    let _guard = backup::lock_profile(root)?;
    let src = checked(root, rel)?;
    if !zip(rel) || !src.is_file() || !list(root).iter().any(|s| s == rel) {
        return Err("Datapack inválido.".into());
    }
    let new = if rel.to_lowercase().ends_with(".disabled") {
        rel[..rel.len() - 9].to_owned()
    } else {
        format!("{rel}.disabled")
    };
    let dst = checked(root, &new)?;
    if dst.exists() {
        return Err("Já existe um arquivo com esse nome.".into());
    }
    fs::rename(src, dst).map_err(|e| e.to_string())?;
    packs::note(root, format!("Datapack alterado para {new}"))
}
pub fn install(root: &Path, id: &str, world: &str, global: &str) -> Result<Value> {
    let dir = if !world.is_empty() {
        if !component(world) || !checked(root, &format!("saves/{world}"))?.is_dir() {
            return Err("Mundo inválido.".into());
        }
        format!("saves/{world}/datapacks")
    } else if global.is_empty() {
        "datapacks".into()
    } else if GLOBAL[..3].contains(&global) {
        global.into()
    } else {
        return Err("Destino global inválido.".into());
    };
    checked(root, &dir)?;
    let stage = backup::Stage::new(root)?;
    let name = crate::modrinth::stage_datapack(id, |name| {
        if !component(name) || !name.to_lowercase().ends_with(".zip") {
            return Err("Nome de datapack inválido.".into());
        }
        stage.prepare(&format!("{dir}/{name}"))
    })?;
    let rel = format!("{dir}/{name}");
    stage.commit(&[], std::slice::from_ref(&rel), false)?;
    packs::note(root, format!("Datapack instalado em {rel}"))?;
    Ok(json!({"success":true,"path":rel}))
}
pub fn scripts(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &str, out: &mut Vec<String>) {
        for s in entries(root, dir) {
            if root.join(&s).is_dir() {
                walk(root, &s, out)
            } else if s.ends_with(".js") {
                out.push(s)
            }
        }
    }
    let mut out = vec![];
    for dir in JS {
        walk(root, &format!("kubejs/{dir}"), &mut out)
    }
    out
}
fn script(root: &Path, rel: &str) -> Result<PathBuf> {
    if !rel.ends_with(".js") || !JS.iter().any(|d| rel.starts_with(&format!("kubejs/{d}/"))) {
        return Err("Escolha um script .js do KubeJS.".into());
    }
    checked(root, rel)
}
pub fn read(root: &Path, rel: &str) -> Result<String> {
    fs::read_to_string(script(root, rel)?).map_err(|e| e.to_string())
}
fn balanced(src: &str) -> bool {
    let mut chars = src.chars().peekable();
    let mut stack = vec![];
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' | '\x60' => loop {
                match chars.next() {
                    Some('\\') => {
                        chars.next();
                    }
                    Some(q) if q == c => break,
                    None => return false,
                    _ => {}
                }
            },
            '/' if chars.peek() == Some(&'/') => {
                chars.find(|&c| c == '\n');
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                loop {
                    match chars.next() {
                        Some('*') if chars.peek() == Some(&'/') => {
                            chars.next();
                            break;
                        }
                        None => return false,
                        _ => {}
                    }
                }
            }
            '(' => stack.push(')'),
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            ')' | '}' | ']' if stack.pop() != Some(c) => return false,
            _ => {}
        }
    }
    stack.is_empty()
}
pub fn write(root: &Path, rel: &str, src: &str) -> Result<Value> {
    if src.trim().is_empty() || !balanced(src) {
        return Err("Confira aspas, comentários, parênteses, chaves e colchetes do script.".into());
    }
    let stage = backup::Stage::new(root)?;
    let path = script(root, rel)?;
    let mut files = vec![];
    if path.exists() {
        let saved = format!("{rel}.modbot-backup");
        fs::copy(path, stage.prepare(&saved)?).map_err(|e| e.to_string())?;
        files.push(saved);
    }
    fs::write(stage.prepare(rel)?, src).map_err(|e| e.to_string())?;
    files.push(rel.into());
    stage.commit(&[], &files, true)?;
    packs::note(root, format!("Script do KubeJS salvo em {rel}"))?;
    Ok(json!({"success":true,"path":rel}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guards() {
        assert!(balanced("on(() => { /* ) */ log('[') }) // }"));
        for bad in ["([)]", "/*", "'abc", "{"] {
            assert!(!balanced(bad))
        }
        for bad in [
            "kubejs/server_scripts/../x.js",
            "kubejs/startup_scripts/a\\b.js",
            "kubejs/client_scripts/a.txt",
            "other/a.js",
        ] {
            assert!(script(Path::new("."), bad).is_err())
        }
    }
    #[test]
    fn files() {
        let r = &std::env::temp_dir().join(format!("pp-data-{}", std::process::id()));
        for dir in GLOBAL.into_iter().chain(["saves/base/datapacks"]) {
            fs::create_dir_all(r.join(dir)).unwrap();
            fs::write(r.join(dir).join("a.zip"), "a").unwrap();
        }
        assert_eq!(list(r).len(), 5);
        toggle(r, "saves/base/datapacks/a.zip").unwrap();
        assert!(r.join("saves/base/datapacks/a.zip.disabled").exists());
        toggle(r, "saves/base/datapacks/a.zip.disabled").unwrap();
        let js = "kubejs/server_scripts/sub/recipes.js";
        write(r, js, "a()").unwrap();
        write(r, js, "b()").unwrap();
        assert_eq!(scripts(r), [js]);
        assert_eq!(read(r, js).unwrap(), "b()");
        assert_eq!(
            fs::read_to_string(r.join(format!("{js}.modbot-backup"))).unwrap(),
            "a()"
        );
        fs::remove_dir_all(r).unwrap();
    }
}
