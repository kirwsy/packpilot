//! The user's Minecraft: where it lives, which loader profiles exist, Fabric
//! setup, the files in mods/shaderpacks/resourcepacks, crash reports, specs.

use crate::http;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod detect;
mod loaders;
mod ram;
mod launch;
mod delete;

pub use detect::*;
pub use loaders::*;
pub use ram::*;
pub use launch::*;
pub use delete::*;

pub const MANAGED_DIRNAME: &str = "modbot-profiles";
pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
}

pub fn list_files(dir: &str, ext: &str) -> (bool, Vec<FileEntry>) {
    let path = Path::new(dir);
    if !path.exists() {
        return (false, vec![]);
    }
    let mut files: Vec<FileEntry> = std::fs::read_dir(path)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let lower = name.to_lowercase();
                    let ok = lower.ends_with(ext) || (ext == ".jar" && lower.ends_with(".jar.disabled"));
                    ok.then(|| FileEntry { size: e.metadata().map(|m| m.len()).unwrap_or(0), name })
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (true, files)
}

pub fn list_json(dir: &str, ext: &str) -> Value {
    let (exists, files) = list_files(dir, ext);
    json!({
        "dir": dir,
        "exists": exists,
        "count": files.len(),
        "files": files.iter().map(|f| json!({"filename": f.name, "sizeKb": f.size / 1024})).collect::<Vec<_>>(),
    })
}

pub fn safe_basename(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.contains('\\') && name != "." && name != ".." && !name.contains("..")
}

/// Take files out of a game's `mods`, `shaderpacks` or `resourcepacks` folder. They are kept in the
/// profile's backups (`backup::set_aside`), so the removal can be undone.
pub fn remove_files(dir: &str, filenames: &[String]) -> Result<Value, String> {
    let dir = Path::new(dir);
    let folder = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let game_dir = dir.parent().ok_or("Pasta inválida.")?;
    let (found, not_found): (Vec<String>, Vec<String>) = filenames.iter().cloned().partition(|f| !safe_basename(f) || dir.join(f).exists());
    let out = if found.is_empty() { Default::default() } else { crate::backup::set_aside(game_dir, &folder, &found)? };
    let errors: Vec<Value> = out.errors.iter().map(|(f, e)| json!({"filename": f, "error": e})).collect();
    let mut v = json!({"success": errors.is_empty(), "removed": out.removed, "notFound": not_found, "errors": errors});
    if let Some(id) = out.id {
        v["removalId"] = json!(id);
        v["gameDir"] = json!(s(game_dir));
    }
    Ok(v)
}

/// Enable or disable a mod `.jar` safely without deleting it (`.jar` ↔ `.jar.disabled`).
pub fn toggle_mod_file(dir: &str, filename: &str) -> Result<String, String> {
    if !safe_basename(filename) {
        return Err("Nome de arquivo inválido.".into());
    }
    let lower = filename.to_lowercase();
    let new_name = if lower.ends_with(".jar.disabled") {
        filename[..filename.len() - ".disabled".len()].to_string()
    } else if lower.ends_with(".jar") {
        format!("{filename}.disabled")
    } else {
        return Err("Apenas mods (.jar) podem ser ligados ou desligados.".into());
    };
    let _lock = crate::backup::lock_profile(Path::new(dir).parent().ok_or("Pasta inválida.")?)?;
    let src = Path::new(dir).join(filename);
    let dst = Path::new(dir).join(&new_name);
    if !src.is_file() {
        return Err("Arquivo do mod não encontrado.".into());
    }
    if dst.exists() {
        return Err(format!("Já existe um arquivo chamado \"{new_name}\" nessa pasta."));
    }
    std::fs::rename(&src, &dst).map_err(|e| format!("Não consegui renomear o mod: {e}"))?;
    crate::packs::note(Path::new(dir).parent().unwrap(),format!("{} → {}",filename,new_name))?;
    Ok(new_name)
}

pub fn read_crash_report(game_dir: &str) -> Value {
    let gd = Path::new(game_dir);
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(gd.join("crash-reports")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("crash-") && name.ends_with(".txt") {
                if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    if newest.as_ref().map(|(t, _)| m > *t).unwrap_or(true) {
                        newest = Some((m, e.path()));
                    }
                }
            }
        }
    }
    let crash = newest.map(|(t, p)| {
        let age = std::time::SystemTime::now().duration_since(t).map(|d| d.as_secs() / 60).unwrap_or(0);
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        json!({"file": p.file_name().map(|f| f.to_string_lossy().to_string()), "ageMinutes": age, "content": head(&text, 9000)})
    });
    let (log, error_excerpt) = match std::fs::read_to_string(gd.join("logs").join("latest.log")) {
        Ok(t) => {
            let lines: Vec<&str> = t.lines().collect();
            let start = lines.len().saturating_sub(120);
            let tail = lines[start..].join("\n");
            // Also scan backwards for the last disconnect/exception/stack-trace block so closing
            // Minecraft afterwards (saving worlds / shutdown logs) never hides the real root cause.
            let err_idx = lines.iter().rposition(|l| {
                l.contains("Caused by:")
                    || l.contains("EncoderException")
                    || l.contains("DecoderException")
                    || l.contains("Failed encoding custom payload")
                    || l.contains("Failed to encode packet")
                    || l.contains("FATAL]")
            });
            let excerpt = err_idx.map(|idx| {
                let s = idx.saturating_sub(14);
                let e = (idx + 28).min(lines.len());
                lines[s..e].join("\n")
            });
            (Some(tail), excerpt)
        }
        Err(_) => (None, None),
    };
    json!({
        "gameDir": game_dir,
        "crashReport": crash,
        "latestLogTail": log,
        "lastErrorExcerpt": error_excerpt,
        "found": crash.is_some() || log.is_some(),
    })
}

fn head(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

pub fn system_specs() -> Value {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let script = "$c=Get-CimInstance Win32_Processor | Select-Object -First 1 Name,NumberOfCores; $m=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; $g=@(Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM); [pscustomobject]@{cpu=$c.Name;cores=$c.NumberOfCores;ram=$m;gpus=$g} | ConvertTo-Json -Depth 3 -Compress";
        if let Ok(out) = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(0x0800_0000)
            .output()
        {
            if let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) {
                let gpus: Vec<Value> = match &v["gpus"] {
                    Value::Array(a) => a.clone(),
                    Value::Object(_) => vec![v["gpus"].clone()],
                    _ => vec![],
                }
                .into_iter()
                .filter_map(|g| {
                    let name = g["Name"].as_str()?.to_string();
                    let ram = g["AdapterRAM"].as_f64().unwrap_or(0.0);
                    // Windows caps this reading just under 4 GB, so larger cards can't be told apart.
                    let vram = (ram > 0.0 && ram < 4.0 * 1024.0 * 1024.0 * 1024.0 - 1024.0 * 1024.0).then(|| (ram / 1048576.0).round() as u64);
                    Some(json!({"name": name, "vramMb": vram}))
                })
                .collect();
                return json!({
                    "os": "Windows",
                    "cpu": v["cpu"].as_str().unwrap_or("unknown").trim(),
                    "cores": v["cores"],
                    "threads": threads,
                    "ramMb": v["ram"].as_f64().map(|r| (r / 1048576.0).round() as u64),
                    "gpus": gpus,
                    "gpuDetectionFailed": gpus.is_empty(),
                });
            }
        }
    }
    json!({"os": std::env::consts::OS, "threads": threads, "gpus": [], "gpuDetectionFailed": true})
}

pub fn open_folder(path: &str) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_new_pack_and_provision_isolated_vanilla(){
        let root=std::env::temp_dir().join(format!("packpilot-vanilla-{}-{}",std::process::id(),crate::storage::now_secs()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("launcher_profiles.json"),r#"{"profiles":{}}"#).unwrap();
        let mut pack=NewPack{name:String::new(),mc:"1.21.1".into(),launcher:"official".into(),loader:"vanilla".into(),ram:None};
        for invalid in ["","   ","../teste","---","teste\\outra","nome\nchave"] {
            pack.name=invalid.into();
            assert!(pack.validate().is_err());
        }
        pack.name="Meu Mundo".into();
        assert_eq!(pack.validate().unwrap(),"meu-mundo");
        for env in [Env::Official{mc_dir:root.clone()},Env::Prism{instances_dir:root.join("instances"),data_dir:root.clone()}]{
            let v=pack.create(&env,&|_|{}).unwrap();
            let game=Path::new(v["gameDir"].as_str().unwrap());
            assert!(game.starts_with(&root) && game!=root);
            for folder in ["mods","resourcepacks","shaderpacks"] {assert!(game.join(folder).is_dir());}
            assert!(game.join("packpilot-pack.json").is_file());
            assert!(pack.create(&env,&|_|{}).is_err());
            let det=match &env {Env::Official{mc_dir}=>detect_official(mc_dir),Env::Prism{instances_dir,..}=>detect_prism(instances_dir)};
            assert!(det.profiles.iter().any(|p|p.loader=="vanilla" && p.display_name.as_deref()==Some("Meu Mundo")));
            pack.launcher="prism".into();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn toggle_mod_enables_and_disables_cleanly() {
        let tmp = std::env::temp_dir().join(format!("pp-toggle-test-{}", crate::storage::now_secs()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("sodium.jar"), b"fake").unwrap();
        let d = tmp.to_string_lossy().to_string();
        let off = toggle_mod_file(&d, "sodium.jar").unwrap();
        assert_eq!(off, "sodium.jar.disabled");
        assert!(tmp.join("sodium.jar.disabled").is_file());
        let on = toggle_mod_file(&d, &off).unwrap();
        assert_eq!(on, "sodium.jar");
        assert!(tmp.join("sodium.jar").is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_modrinth_and_curseforge_instances() {
        let tmp = std::env::temp_dir().join(format!("pp-launchers-test-{}", crate::storage::now_secs()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mr = tmp.join("mr").join("MeuPack");
        std::fs::create_dir_all(mr.join("mods")).unwrap();
        std::fs::write(mr.join("profile.json"), r#"{"name":"Meu Pack MR","game_version":"1.21.1","loader":"fabric","loader_version":"0.16.0"}"#).unwrap();
        let cf = tmp.join("cf").join("ATM");
        std::fs::create_dir_all(cf.join("mods")).unwrap();
        std::fs::write(cf.join("minecraftinstance.json"), r#"{"name":"All The Mods","gameVersion":"1.21.1","baseModLoader":{"name":"neoforge-21.1.72"}}"#).unwrap();

        let mlist = detect_modrinth_app(&tmp.join("mr"));
        assert_eq!(mlist.len(), 1);
        assert_eq!(mlist[0].loader, "fabric");
        assert_eq!(mlist[0].mc_version.as_deref(), Some("1.21.1"));
        assert!(mlist[0].display_name.as_deref().unwrap_or("").contains("Modrinth"));

        let clist = detect_curseforge(&tmp.join("cf"));
        assert_eq!(clist.len(), 1);
        assert_eq!(clist[0].loader, "neoforge");
        assert!(clist[0].display_name.as_deref().unwrap_or("").contains("CurseForge"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_ram_hints_and_updates_jvm_xmx() {
        assert_eq!(parse_xmx_mb("-Xmx6G -XX:+UseG1GC"), Some(6144));
        assert_eq!(parse_xmx_mb("-XX:+UseG1GC -Xmx12G"), Some(12288));
        assert_eq!(parse_xmx_mb("-Xmx4G -XX:+UseG1GC -Xmx10G"), Some(10240));
        assert_eq!(parse_xmx_mb("-Xmx8192M -Xms2G"), Some(8192));
        assert_eq!(
            update_jvm_xmx(Some("-Xmx6G -XX:+UseG1GC"), 10),
            "-Xmx10G -XX:+UseG1GC"
        );
        assert_eq!(
            update_jvm_xmx(Some("-Xmx12G -Xms10G -XX:+UseG1GC"), 6),
            "-Xmx6G -Xms3G -XX:+UseG1GC"
        );
        assert_eq!(parse_recommended_ram_hint("Recommended RAM: 6GB for smooth gameplay"), Some(6));
        assert_eq!(parse_recommended_ram_hint("Alocar pelo menos 8 GB de memória"), Some(8));
        assert_eq!(classify_shader_name("SEUS_PTGI_HRR_3.zip"), ShaderRamTier::Heavy);
        assert_eq!(classify_shader_name("ComplementaryUnbound_r5.zip"), ShaderRamTier::Standard);
    }

    #[test]
    fn persists_ram_across_official_prism_curseforge_and_modrinth() {
        let tmp = std::env::temp_dir().join(format!("pp-ram-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        // 1. Official launcher
        let mc_dir = tmp.join("official");
        let pack_dir = mc_dir.join("modbot-profiles").join("1.21.1-sky");
        std::fs::create_dir_all(pack_dir.join("mods")).unwrap();
        std::fs::create_dir_all(pack_dir.join("shaderpacks")).unwrap();
        std::fs::write(pack_dir.join("shaderpacks").join("SEUS_PTGI.zip"), b"s").unwrap();
        let lp = json!({
            "profiles": {
                "sky": {
                    "name": "Sky Pack",
                    "lastVersionId": "neoforge-21.1",
                    "gameDir": pack_dir.to_string_lossy(),
                    "javaArgs": "-Xmx6G -XX:+UseG1GC"
                }
            }
        });
        std::fs::write(mc_dir.join("launcher_profiles.json"), lp.to_string()).unwrap();
        let env = Env::Official { mc_dir: mc_dir.clone() };
        let plan = recommend_profile_ram(&env, &pack_dir, Some(6), ShaderRamTier::Auto, None);
        assert_eq!(plan.launcher, "official");
        assert_eq!(plan.current_ram_gb(), Some(6));
        assert_eq!(plan.base_modpack_gb, 6);
        assert_eq!(plan.shader_bonus_gb, 4);
        assert_eq!(plan.ideal_gb, 10);

        let res = set_profile_ram(&env, &pack_dir, 10).unwrap();
        assert_eq!(res["previousRamGb"].as_u64(), Some(6));
        assert_eq!(res["newRamGb"].as_u64(), Some(10));
        assert_eq!(read_profile_ram_mb(&env, &pack_dir), ("official".into(), Some(10240)));

        // 2. Prism Launcher (including [UI] section, missing keys in [General], stale keys in [UI], and JvmArgs -Xmx)
        let prism_root = tmp.join("prism_data");
        let prism_instances = prism_root.join("instances");
        std::fs::create_dir_all(&prism_instances).unwrap();
        std::fs::write(prism_root.join("prismlauncher.cfg"), "[General]\nMaxMemAlloc=4096\n").unwrap();
        let prism_inst = prism_instances.join("test-pack-1.20.1");
        let prism_gd = prism_inst.join(".minecraft");
        std::fs::create_dir_all(prism_gd.join("mods")).unwrap();
        // OverrideMemory=false must read global 4096 MB, not stray [UI] MaxMemAlloc=99999
        std::fs::write(
            prism_inst.join("instance.cfg"),
            "[General]\nname=Test Pack\nOverrideMemory=false\nOverrideJavaArgs=true\nJvmArgs=-XX:+UseG1GC -Xmx4G -Xms12G\n\n[UI]\nMaxMemAlloc=99999\nmods_Page=1\n",
        )
        .unwrap();
        assert_eq!(read_profile_ram_mb(&env, &prism_gd), ("prism".into(), Some(4096)));

        set_profile_ram(&env, &prism_gd, 10).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &prism_gd), ("prism".into(), Some(10240)));
        let prism_cfg_after = std::fs::read_to_string(prism_inst.join("instance.cfg")).unwrap();
        let ui_pos = prism_cfg_after.find("[UI]").expect("[UI] preserved");
        let max_pos = prism_cfg_after.find("MaxMemAlloc=10240").expect("MaxMemAlloc written");
        let ov_pos = prism_cfg_after.find("OverrideMemory=true").expect("OverrideMemory written");
        assert!(max_pos < ui_pos && ov_pos < ui_pos, "memory keys must live inside [General], before [UI]:\n{prism_cfg_after}");
        assert!(!prism_cfg_after[ui_pos..].contains("MaxMemAlloc="), "stray [UI] MaxMemAlloc must be removed");
        assert!(!prism_cfg_after.contains("-Xmx4G"), "conflicting JvmArgs -Xmx must be stripped:\n{prism_cfg_after}");

        // Lowering RAM (10 GB -> 6 GB) must stick and never bounce back up
        set_profile_ram(&env, &prism_gd, 6).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &prism_gd), ("prism".into(), Some(6144)));

        // Cross-launcher sync: Official <-> mirrored Prism instance
        let prism_sky = prism_instances.join("sky-pack-1.21.1");
        std::fs::create_dir_all(prism_sky.join(".minecraft").join("mods")).unwrap();
        std::fs::write(
            prism_sky.join("instance.cfg"),
            "[General]\nname=Sky Pack\nOverrideMemory=true\nMaxMemAlloc=14336\nMinMemAlloc=2048\n\n[UI]\nfoo=1\n",
        )
        .unwrap();
        std::fs::write(
            prism_sky.join("mmc-pack.json"),
            r#"{"formatVersion":1,"components":[{"uid":"net.minecraft","version":"1.21.1"}]}"#,
        )
        .unwrap();
        let prism_env = Env::Prism { data_dir: prism_root.clone(), instances_dir: prism_instances.clone() };
        assert_eq!(mirrored_ram_mismatch_gb(&prism_env, &pack_dir, 10), Some(("Prism Launcher", 14)));
        let sync_res = set_profile_ram(&prism_env, &pack_dir, 8).unwrap();
        assert_eq!(sync_res["newRamGb"].as_u64(), Some(8));
        assert_eq!(read_profile_ram_mb(&env, &pack_dir), ("official".into(), Some(8192)));
        assert_eq!(read_profile_ram_mb(&prism_env, &prism_sky.join(".minecraft")), ("prism".into(), Some(8192)));
        assert_eq!(mirrored_ram_mismatch_gb(&prism_env, &pack_dir, 8), None);
        // Reverse sync: Prism -> Official
        set_profile_ram(&env, &prism_sky.join(".minecraft"), 12).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &pack_dir), ("official".into(), Some(12288)));
        assert_eq!(read_profile_ram_mb(&prism_env, &prism_sky.join(".minecraft")), ("prism".into(), Some(12288)));

        // 3. CurseForge App
        let cf_gd = tmp.join("cf_inst");
        std::fs::create_dir_all(cf_gd.join("mods")).unwrap();
        std::fs::write(cf_gd.join("minecraftinstance.json"), r#"{"name":"CF","allocatedMemory":6144,"isMemoryOverride":false}"#).unwrap();
        set_profile_ram(&env, &cf_gd, 10).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &cf_gd), ("curseforge".into(), Some(10240)));

        // 4. Modrinth profile.json
        let mr_gd = tmp.join("mr_inst");
        std::fs::create_dir_all(mr_gd.join("mods")).unwrap();
        std::fs::write(mr_gd.join("profile.json"), r#"{"name":"MR","java":{"memory":{"maximum":6144}}}"#).unwrap();
        set_profile_ram(&env, &mr_gd, 10).unwrap();
        assert_eq!(read_profile_ram_mb(&env, &mr_gd), ("modrinth".into(), Some(10240)));

        // 5. Launch pre-selection bumps lastUsed in Official launcher_profiles.json
        let picked = select_official_profile_for_launch(&mc_dir, &pack_dir);
        assert_eq!(picked.as_deref(), Some("Sky Pack"));
        let lp_after: Value = serde_json::from_str(&std::fs::read_to_string(mc_dir.join("launcher_profiles.json")).unwrap()).unwrap();
        assert!(lp_after["profiles"]["sky"]["lastUsed"].as_str().unwrap_or("").starts_with("20"));
        assert_eq!(owner_launcher_of(&env, &prism_gd), "prism");
        assert_eq!(owner_launcher_of(&env, &cf_gd), "curseforge");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn provisions_prism_instance_with_mods_shaders_configs_ram_and_worlds() {
        let tmp = std::env::temp_dir().join(format!("pp-prism-prov-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        let src = tmp.join("source_pack");
        std::fs::create_dir_all(src.join("mods")).unwrap();
        std::fs::create_dir_all(src.join("shaderpacks")).unwrap();
        std::fs::create_dir_all(src.join("config")).unwrap();
        std::fs::create_dir_all(src.join("saves").join("MeuMundo")).unwrap();
        std::fs::write(src.join("mods").join("create.jar"), b"mod-a").unwrap();
        std::fs::write(src.join("mods").join("sodium.jar"), b"mod-b").unwrap();
        std::fs::write(src.join("shaderpacks").join("Complementary.zip"), b"sh").unwrap();
        std::fs::write(src.join("config").join("create.toml"), b"ok=true").unwrap();
        std::fs::write(src.join("saves").join("MeuMundo").join("level.dat"), b"world").unwrap();
        std::fs::write(src.join("saves").join("MeuMundo").join("session.lock"), b"lock").unwrap();

        let prism_insts = tmp.join("prism_instances");
        let (folder, copied, created) = provision_prism_instance(
            &prism_insts,
            &src,
            "Isabel's Aeroscapes",
            "1.21.1",
            "neoforge",
            Some("21.1.230"),
            10240,
            &|_| {},
        )
        .unwrap();
        assert!(created);
        assert!(copied >= 5);
        let inst = prism_insts.join(&folder);
        assert!(inst.join(".minecraft/mods/create.jar").is_file());
        assert!(inst.join(".minecraft/shaderpacks/Complementary.zip").is_file());
        assert!(inst.join(".minecraft/config/create.toml").is_file());
        assert!(inst.join(".minecraft/saves/MeuMundo/level.dat").is_file());
        assert!(!inst.join(".minecraft/saves/MeuMundo/session.lock").exists());

        let mmc: Value = serde_json::from_str(&std::fs::read_to_string(inst.join("mmc-pack.json")).unwrap()).unwrap();
        let comps = mmc["components"].as_array().unwrap();
        assert!(comps.iter().any(|c| c["uid"] == "net.minecraft" && c["version"] == "1.21.1"));
        assert!(comps.iter().any(|c| c["uid"] == "net.neoforged" && c["version"] == "21.1.230"));

        let cfg = std::fs::read_to_string(inst.join("instance.cfg")).unwrap();
        assert!(cfg.contains("OverrideMemory=true"));
        assert!(cfg.contains("MaxMemAlloc=10240"));
        assert!(cfg.contains("name=Isabel's Aeroscapes"));

        // Re-sync removes deleted mods from Prism while preserving Prism world progress
        std::fs::remove_file(src.join("mods").join("sodium.jar")).unwrap();
        std::fs::write(inst.join(".minecraft/saves/MeuMundo/prism_progress.dat"), b"keep").unwrap();
        let (_, _, created2) = provision_prism_instance(
            &prism_insts,
            &src,
            "Isabel's Aeroscapes",
            "1.21.1",
            "neoforge",
            Some("21.1.230"),
            10240,
            &|_| {},
        )
        .unwrap();
        assert!(!created2);
        assert!(!inst.join(".minecraft/mods/sodium.jar").exists());
        assert!(inst.join(".minecraft/saves/MeuMundo/prism_progress.dat").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_curseforge_from_overwolf_registry_json() {
        let tmp = std::env::temp_dir().join(format!("pp-cf-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let pack_a = tmp.join("custom_drive").join("Reclamation");
        let pack_b = tmp.join("custom_drive").join("NeoPack");
        std::fs::create_dir_all(pack_a.join("mods")).unwrap();
        std::fs::create_dir_all(pack_b.join("mods")).unwrap();
        let reg_path = tmp.join("MinecraftGameInstance.json");
        let reg = json!([
            {
                "name": "Reclamation",
                "installPath": format!("{}\\", pack_a.to_string_lossy()),
                "gameVersion": "1.20.1",
                "baseModLoader": {"name": "forge-47.4.0", "forgeVersion": "47.4.0"}
            },
            {
                "name": "NeoPack",
                "installPath": pack_b.to_string_lossy(),
                "gameVersion": "1.21.1",
                "baseModLoader": {"name": "neoforge-21.1.72", "forgeVersion": null}
            }
        ]);
        std::fs::write(&reg_path, serde_json::to_string_pretty(&reg).unwrap()).unwrap();

        let found = detect_curseforge_from_registry(&reg_path);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].loader, "forge");
        assert_eq!(found[0].loader_version.as_deref(), Some("47.4.0"));
        assert_eq!(found[1].loader, "neoforge");
        assert_eq!(found[1].loader_version.as_deref(), Some("21.1.72"));

        // Registry cleanup removes only the deleted pack
        assert!(remove_curseforge_registry_entry(&reg_path, &pack_a));
        let remaining = detect_curseforge_from_registry(&reg_path);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].loader, "neoforge");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn surveys_and_deletes_isolated_modpacks_safely() {
        let tmp = std::env::temp_dir().join(format!("pp-del-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        // Official isolated pack + shared .minecraft
        let mc_dir = tmp.join("official");
        let pack_dir = mc_dir.join("modbot-profiles").join("1.21.1-oldpack");
        std::fs::create_dir_all(pack_dir.join("mods")).unwrap();
        std::fs::create_dir_all(pack_dir.join("saves").join("Sobrevivencia")).unwrap();
        std::fs::write(pack_dir.join("mods").join("demo.jar"), vec![0u8; 4096]).unwrap();
        let lp = json!({
            "profiles": {
                "pack-1": {
                    "name": "Old Pack",
                    "lastVersionId": "fabric-loader-0.16.0-1.21.1",
                    "gameDir": pack_dir.to_string_lossy(),
                }
            }
        });
        std::fs::write(mc_dir.join("launcher_profiles.json"), serde_json::to_string_pretty(&lp).unwrap()).unwrap();
        let env = Env::Official { mc_dir: mc_dir.clone() };

        // Must refuse deleting root .minecraft
        let root_survey = survey_delete_modpack(&env, &mc_dir);
        assert!(!root_survey.can_delete);
        assert!(delete_modpack(&env, &mc_dir, true).is_err());

        // Survey isolated pack reports worlds + size and leaves files intact
        let s_res = delete_modpack(&env, &pack_dir, false).unwrap();
        assert_eq!(s_res["confirmed"], false);
        assert_eq!(s_res["worlds"], json!(["Sobrevivencia"]));
        assert!(pack_dir.is_dir());

        // Confirmed delete removes folder AND cleans launcher_profiles.json
        let d_res = delete_modpack(&env, &pack_dir, true).unwrap();
        assert_eq!(d_res["success"], true);
        assert!(!pack_dir.exists());
        let lp_after: Value = serde_json::from_str(&std::fs::read_to_string(mc_dir.join("launcher_profiles.json")).unwrap()).unwrap();
        assert!(lp_after["profiles"].as_object().unwrap().is_empty());

        // Prism instance deletes the whole instance folder (not just .minecraft)
        let prism_inst = tmp.join("prism").join("instances").join("my-prism-pack");
        let prism_gd = prism_inst.join(".minecraft");
        std::fs::create_dir_all(prism_gd.join("mods")).unwrap();
        std::fs::write(prism_inst.join("instance.cfg"), "[General]\nname=My Prism Pack\n").unwrap();
        let p_res = delete_modpack(&env, &prism_gd, true).unwrap();
        assert_eq!(p_res["success"], true);
        assert!(!prism_inst.exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn refuses_to_delete_folders_that_are_not_modpacks() {
        let tmp = std::env::temp_dir().join(format!("pp-del-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mc_dir = tmp.join("official");
        let profiles = mc_dir.join(MANAGED_DIRNAME);
        let pack = profiles.join("my-pack");
        std::fs::create_dir_all(pack.join("mods")).unwrap();
        std::fs::write(pack.join("mods").join("a.jar"), b"jar").unwrap();
        std::fs::write(mc_dir.join("launcher_profiles.json"), r#"{"profiles":{}}"#).unwrap();
        let env = Env::Official { mc_dir: mc_dir.clone() };

        // A personal folder outside every launcher, with no Minecraft files in it.
        let docs = tmp.join("Documentos");
        std::fs::create_dir_all(docs.join("Trabalho")).unwrap();
        std::fs::write(docs.join("Trabalho").join("tese.docx"), b"importante").unwrap();
        assert!(!survey_delete_modpack(&env, &docs).can_delete);
        assert!(delete_modpack(&env, &docs, true).is_err());
        assert!(docs.join("Trabalho").join("tese.docx").is_file());

        // `..` can't climb out of a modpack, and a folder holding the launcher's folders is refused.
        assert!(delete_modpack(&env, &pack.join("..").join("..").join(".."), true).is_err());
        assert!(delete_modpack(&env, &tmp, true).is_err());
        // The launcher's modpack folder itself, and a folder inside a modpack, aren't modpacks.
        assert!(delete_modpack(&env, &profiles, true).is_err());
        assert!(delete_modpack(&env, &pack.join("mods"), true).is_err());
        assert!(pack.join("mods").join("a.jar").is_file());
        assert!(docs.is_dir());

        // The person's real folders are refused (survey only: nothing outside the temp folder is deleted).
        let real = [dirs::home_dir(), dirs::document_dir(), dirs::download_dir(), dirs::desktop_dir(), dirs::data_dir()];
        for d in real.into_iter().flatten().filter(|d| d.is_dir()) {
            let s = survey_delete_modpack(&env, &d);
            assert!(!s.can_delete, "{d:?} must never be deletable");
        }

        // A game folder picked by hand outside the launchers (mods + options.txt) still works.
        let manual = tmp.join("Jogos").join("PackManual");
        std::fs::create_dir_all(manual.join("mods")).unwrap();
        std::fs::write(manual.join("options.txt"), "fov:0.5\n").unwrap();
        assert_eq!(delete_modpack(&env, &manual, true).unwrap()["success"], true);
        assert!(!manual.exists());
        // So does the real modpack inside the launcher's folder.
        assert_eq!(delete_modpack(&env, &pack, true).unwrap()["success"], true);
        assert!(!pack.exists());
        assert!(docs.join("Trabalho").join("tese.docx").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn preserves_exact_neoforge_version_and_repairs_ffapi_custom_payload_crash() {
        assert!(is_neoforge_ffapi_broken("21.1.268"));
        assert!(is_neoforge_ffapi_broken("21.1.262"));
        assert!(!is_neoforge_ffapi_broken("21.1.261"));
        assert!(!is_neoforge_ffapi_broken("21.1.234"));
        assert!(!is_neoforge_ffapi_broken("21.1.230"));

        let tmp = std::env::temp_dir().join(format!("pp-nf-ffapi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let instances = tmp.join("instances");
        std::fs::create_dir_all(&instances).unwrap();

        // Pre-existing broken Prism instance at NeoForge 21.1.268 with FFAPI custom_payload crash in latest.log
        let broken_inst = instances.join("broken-pack-1.21.1");
        let broken_gd = broken_inst.join(".minecraft");
        std::fs::create_dir_all(broken_gd.join("mods")).unwrap();
        std::fs::create_dir_all(broken_gd.join("logs")).unwrap();
        std::fs::write(broken_inst.join("instance.cfg"), "[General]\nname=Broken Pack\n").unwrap();
        std::fs::write(
            broken_inst.join("mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"1.21.1","important":true},{"uid":"net.neoforged","version":"21.1.268","cachedVersion":"21.1.268"}],"formatVersion":1}"#,
        )
        .unwrap();
        // Simulate latest.log with the real crash followed by 130 lines of shutdown logs
        let mut log = String::from("Booting\nCaused by: java.lang.RuntimeException: Failed encoding custom payload fabric:accepted_attachments_v1: java.lang.UnsupportedOperationException\n\tat org.sinytra.fabric.networking_api.NeoNetworkRegistrar.lambda$static$0(NeoNetworkRegistrar.java:27)\n");
        for i in 0..130 {
            log.push_str(&format!("[Server thread/INFO]: Saving chunk {i}\n"));
        }
        std::fs::write(broken_gd.join("logs").join("latest.log"), &log).unwrap();

        // 1. read_crash_report must still extract lastErrorExcerpt even after 130 shutdown lines!
        let report = read_crash_report(&broken_gd.to_string_lossy());
        assert!(
            report["lastErrorExcerpt"]
                .as_str()
                .unwrap_or("")
                .contains("fabric:accepted_attachments_v1"),
            "lastErrorExcerpt must surface the root exception even after shutdown logs"
        );

        // 2. prism_loader_instance with pinned loader_version MUST use 21.1.234 (never steal 21.1.268!)
        let created = prism_loader_instance(&instances, "1.21.1", "neoforge", "Pinned Pack", Some("21.1.234"));
        assert_eq!(created["success"], true);
        assert_eq!(created["loaderVersion"], "21.1.234");

        // 3. repair_neoforge_ffapi_compat automatically downgrades broken-pack from 21.1.268 -> 21.1.234
        let env = Env::Prism { data_dir: tmp.clone(), instances_dir: instances.clone() };
        let fixed = repair_neoforge_ffapi_compat(&env, &broken_gd, Some("neoforge"), Some("21.1.268"), &|_| {}).unwrap();
        assert_eq!(fixed, Some(("21.1.268".into(), "21.1.234".into())));
        let mmc_after: Value = serde_json::from_str(&std::fs::read_to_string(broken_inst.join("mmc-pack.json")).unwrap()).unwrap();
        let nf = mmc_after["components"].as_array().unwrap().iter().find(|c| c["uid"] == "net.neoforged").unwrap();
        assert_eq!(nf["version"], "21.1.234");
        assert!(nf.get("cachedVersion").is_none());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
