use super::*;
use serde_json::json;
use std::fs;

#[test]
fn rc_migration_settings() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("settings.json");
    let (fresh, migrate) = read_settings_in(temp.path()).unwrap();
    assert!(!migrate && !fresh.onboarding_done && !file.exists());
    assert_eq!(fresh, Settings::default());
    assert_eq!((fresh.ui_scale_pct, fresh.cache_limit_mb), (100, 256));

    // Sparse fixtures based on b52cde0, d102822, e4f8609 and f7a1d56.
    let mut legacy = json!({
        "provider":"openai","providers":{"openai":{"model":"old","base_url":"","api_key":""}},
        "max_tokens":2048,"launcher":"prism","minecraft_dir":"game","prism_dir":"profiles",
        "dark":false,"mc_version":"1.20.1","loader":"fabric"
    });
    for (version, extra) in [
        ("0.1", json!({})),
        (
            "0.3",
            json!({"last_pack":"demo","dismissed_release":"v0.2.0"}),
        ),
        (
            "0.6",
            json!({"play_launcher":"official","pinned_chats":["one"],
            "favorites":[{"name":"AI","provider":"openai","model":"old"}]}),
        ),
        ("0.8", json!({"language":"en"})),
        ("0.9.5", json!({"language":"pt-BR","cache_limit_mb":512,"ui_scale_pct":125,"onboarding_done":true})),
    ] {
        legacy
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let bytes = serde_json::to_vec(&legacy).unwrap();
        fs::write(&file, &bytes).unwrap();
        let (s, migrate) = read_settings_in(temp.path()).unwrap();
        assert!(!migrate && s.onboarding_done && !s.high_contrast);
        let expected = if version == "0.9.5" { (125, 512) } else { (100, 256) };
        assert_eq!((s.ui_scale_pct, s.cache_limit_mb), expected);
        assert_eq!(s.current().model, "old");
        let actual = serde_json::to_value(&s).unwrap();
        for (key, value) in legacy.as_object().unwrap() {
            if key != "providers" {
                assert_eq!(&actual[key], value, "{version} {key}");
            }
        }
        if version == "0.1" {
            assert!(s.pinned_chats.is_empty() && s.favorites.is_empty() && s.language.is_empty());
            assert!(s.play_launcher.is_empty() || s.play_launcher == "auto");
        }
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
}

#[test]
fn rc_migration_unavailable_vault() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    settings.current_mut().api_key = "synthetic-legacy".into();
    let bytes = serde_json::to_vec(&settings).unwrap();
    fs::write(&path, &bytes).unwrap();
    let (plain, migrate) = read_settings_in(dir.path()).unwrap();
    assert!(migrate);
    let result = encode_settings_with(&plain, None, |_, key, unchanged| {
        assert!(!unchanged);
        assert_eq!(key, "synthetic-legacy");
        Err("unavailable".into())
    });
    assert_eq!(result.unwrap_err(), "unavailable");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(settings, plain);
}

#[test]
fn rc_migration_chats_and_pack_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let chat = root.join("chat.json");
    let text = r#"{"id":"one","title":"old","created":1,"items":[{"User":"hello"}],"history":[]}"#;
    fs::write(&chat, text).unwrap();
    let broken = root.join("broken.json");
    fs::write(&broken, "{").unwrap();
    let chats = load_chats_in(root);
    assert_eq!(chats.len(), 1);
    assert!(chats[0].pack_dir.is_none());
    assert!(matches!(&chats[0].items[0],Item::User(s) if s=="hello"));
    assert_eq!(fs::read_to_string(chat).unwrap(), text);
    assert_eq!(fs::read_to_string(broken).unwrap(), "{");

    fs::create_dir(root.join(".packpilot-backups")).unwrap();
    let path = root.join(".packpilot-backups/memory.json");
    fs::write(&path, r#"{"goal":"legacy","pins":["mod"]}"#).unwrap();
    crate::packs::note(root, "new".into()).unwrap();
    let notes = crate::packs::load(root).unwrap();
    assert_eq!(notes.goal, "legacy");
    assert!(notes.pins.contains("mod"));
    assert_eq!(notes.events.len(), 1);
}

#[test]
fn rc_migration_snapshot_v01() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for dir in ["mods", "config", "saves/world", ".packpilot-backups"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let backup = root.join(".packpilot-backups");
    let zip = crate::rc_stress::archive(&[
        ("mods/old.jar", b"jar"),
        ("config/old.toml", b"x=1"),
        ("options.txt", b"fov:1"),
    ]);
    fs::write(backup.join("old.zip"), &zip).unwrap();
    fs::write(
        backup.join("old.json"),
        json!({"id":"old","label":"legacy","created_unix":1,
        "mod_count":1,"size_bytes":zip.len()})
        .to_string(),
    )
    .unwrap();
    fs::write(root.join("config/old.toml"), "x=2").unwrap();
    fs::write(root.join("config/other.toml"), "keep").unwrap();
    fs::write(root.join("saves/world/level.dat"), "progress").unwrap();
    crate::backup::restore_snapshot(root, "old").unwrap();
    for (path, expected) in [
        ("mods/old.jar", "jar"),
        ("config/old.toml", "x=1"),
        ("options.txt", "fov:1"),
        ("config/other.toml", "keep"),
        ("saves/world/level.dat", "progress"),
    ] {
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), expected);
    }
}
