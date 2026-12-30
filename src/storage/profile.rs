use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, path::Path};

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Player {
    pub preferred_loader: String,
    pub preferred_mc_version: String,
    pub favorite_mods: Vec<String>,
    pub playstyle_and_rules: String,
    pub hardware_notes: String,
}
type Result<T> = std::result::Result<T, String>;
fn read(dir: &Path) -> Result<Player> {
    match fs::read(dir.join("player_memory.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Player::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn update(dir: &Path, args: Option<&Value>) -> Result<Value> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().map_err(|e| e.to_string())?;
    let mut data = json!(read(dir)?);
    if let Some(patch) = args {
        for (k, v) in data.as_object_mut().unwrap() {
            if let Some(new) = patch.get(k) {
                *v = new.clone();
            }
        }
        let player: Player = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        super::atomic_write(
            &dir.join("player_memory.json"),
            &serde_json::to_vec_pretty(&player).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(json!({"success":true,"player_memory":data}))
}
pub fn tool(args: Option<&Value>) -> Result<Value> {
    update(&super::data_dir(), args)
}
pub fn load() -> Result<Player> {
    read(&super::data_dir())
}
impl Player {
    pub fn context(&self) -> String {
        if *self == Self::default() {
            return String::new();
        }
        format!("\n<player_memory>Preferências globais. Em caso de conflito, prevalece a memória do modpack (pack_memory).\n{}</player_memory>",json!(self).to_string().replace('<',"\\u003c"))
    }
}
#[test]
fn player_roundtrip() {
    let dir = std::env::temp_dir().join(format!("pp-profile-{}", std::process::id()));
    assert!(Player::default().context().is_empty());
    update(
        &dir,
        Some(&json!({"preferred_loader":"Fabric","favorite_mods":["Sodium"]})),
    )
    .unwrap();
    update(&dir, Some(&json!({"preferred_mc_version":"1.21"}))).unwrap();
    let result = update(&dir, None).unwrap();
    assert_eq!(result["player_memory"]["favorite_mods"][0], "Sodium");
    let ctx = read(&dir).unwrap().context();
    assert!(
        ctx.contains("<player_memory>") && ctx.contains("Fabric") && ctx.contains("pack_memory")
    );
    update(&dir, Some(&json!(Player::default()))).unwrap();
    assert!(read(&dir).unwrap().context().is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rc_migration_player() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("player_memory.json");
    fs::write(&path, r#"{"preferred_loader":"forge"}"#).unwrap();
    update(dir.path(), Some(&json!({"favorite_mods":["test"]}))).unwrap();
    let p = read(dir.path()).unwrap();
    assert_eq!(p.preferred_loader, "forge");
    assert_eq!(p.favorite_mods, ["test"]);
    assert!(p.hardware_notes.is_empty());
}
