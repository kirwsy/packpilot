use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
#[derive(Clone, Serialize, Deserialize)]
pub struct CollectionMod {
    pub title: String,
    pub source: String,
    pub project: String,
    pub note: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct ModCollection {
    pub id: String,
    pub name: String,
    pub description: String,
    pub items: Vec<CollectionMod>,
}
impl ModCollection {
    pub fn add(&mut self, item: CollectionMod) {
        if !self
            .items
            .iter()
            .any(|m| m.source == item.source && m.project == item.project)
        {
            self.items.push(item)
        }
    }
}
fn starter() -> Vec<ModCollection> {
    [
        (
            "fabric",
            "Kit FPS (Fabric)",
            vec!["sodium", "lithium", "ferrite-core"],
        ),
        (
            "forge",
            "Kit FPS (Forge/NeoForge)",
            vec!["embeddium", "ferrite-core", "modernfix"],
        ),
        (
            "qol",
            "Qualidade de Vida",
            vec!["jade", "appleskin", "mouse-tweaks"],
        ),
    ]
    .into_iter()
    .map(|(id, name, items)| ModCollection {
        id: id.into(),
        name: name.into(),
        description: String::new(),
        items: items
            .into_iter()
            .map(|project| CollectionMod {
                project: project.into(),
                title: project.into(),
                source: "modrinth".into(),
                note: None,
            })
            .collect(),
    })
    .collect()
}
fn load(path: &Path) -> Result<Vec<ModCollection>, String> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data).map_err(|e| format!("Coleções inválidas: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let kits = starter();
            save(path, &kits)?;
            Ok(kits)
        }
        Err(e) => Err(e.to_string()),
    }
}
fn save(path: &Path, kits: &[ModCollection]) -> Result<(), String> {
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    super::atomic_write(
        path,
        &serde_json::to_vec_pretty(kits).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
pub fn collections() -> Result<Vec<ModCollection>, String> {
    load(&super::data_dir().join("collections.json"))
}
pub fn save_collections(kits: &[ModCollection]) -> Result<(), String> {
    save(&super::data_dir().join("collections.json"), kits)
}
#[test]
fn collections_crud() {
    let root = std::env::temp_dir().join(format!(
        "pp-kits-{}-{}",
        std::process::id(),
        super::now_secs()
    ));
    let p = root.join("collections.json");
    let mut kits = load(&p).unwrap();
    assert_eq!(kits.len(), 3);
    kits.remove(0);
    kits[0].name = "Teste".into();
    kits[0].items.clear();
    save(&p, &kits).unwrap();
    let saved = load(&p).unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].name, "Teste");
    assert!(saved[0].items.is_empty());
    save(&p, &[]).unwrap();
    assert!(load(&p).unwrap().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rc_migration_collections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collections.json");
    let text = r#"[{"id":"one","name":"legacy","description":"","items":[{"title":"A","project":"a","source":"modrinth"}]}]"#;
    fs::write(&path, text).unwrap();
    let kits = load(&path).unwrap();
    assert_eq!(kits[0].items[0].project, "a");
    assert!(kits[0].items[0].note.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    fs::write(&path, "[").unwrap();
    assert!(load(&path).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "[");
}
