//! Completes a mods folder by itself, with no keys: every required library that is missing is
//! fetched from FTB's public file server (FTB mods aren't on Modrinth and need no key
//! there) or from Modrinth. Used right after a modpack is installed and by the AI when a pack
//! crashes with a missing library, so a ready-made pack is completed instead of cut down.

use crate::health;
use crate::http;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

const FTB_MAVEN: &str = "https://maven.ftb.dev/releases/dev/ftb/mods";

/// FTB numbers its builds after the Minecraft version: 1.20.1 → 2001.x, 1.21.1 → 2101.x, 1.19.2 → 1902.x.
pub fn ftb_prefix(mc: &str) -> Option<String> {
    let mut it = mc.trim().split('.');
    if it.next()? != "1" {
        return None;
    }
    let minor: u32 = it.next()?.parse().ok()?;
    let patch: u32 = it.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some(format!("{minor}{patch:02}"))
}

/// Mod id → the name FTB publishes it under.
fn ftb_artifact(id: &str) -> Option<&'static str> {
    Some(match id {
        "ftblibrary" => "ftb-library",
        "ftbquests" => "ftb-quests",
        "ftbteams" => "ftb-teams",
        "ftbchunks" => "ftb-chunks",
        "ftbessentials" => "ftb-essentials",
        "ftbranks" => "ftb-ranks",
        "ftbultimine" => "ftb-ultimine",
        "ftbxmodcompat" => "ftb-xmod-compat",
        "ftbfiltersystem" => "ftb-filter-system",
        "ftbteambases" => "ftb-team-bases",
        _ => return None,
    })
}

fn ver_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect()
}

/// The newest FTB build of `artifact` for this loader and Minecraft version: (version, jar url).
fn ftb_latest(artifact: &str, loader: &str, mc: &str) -> Option<(String, String)> {
    let prefix = ftb_prefix(mc)?;
    let name = format!("{artifact}-{loader}");
    let xml = http::get_text(&format!("{FTB_MAVEN}/{name}/maven-metadata.xml")).ok()?;
    let best = xml
        .split("<version>")
        .skip(1)
        .filter_map(|s| s.split("</version>").next())
        .map(str::trim)
        .filter(|v| v.starts_with(&format!("{prefix}.")) && !v.contains("SNAPSHOT"))
        .max_by_key(|v| ver_key(v))?
        .to_string();
    let url = format!("{FTB_MAVEN}/{name}/{best}/{name}-{best}.jar");
    Some((best, url))
}

fn install_ftb(id: &str, mods_dir: &Path, mc: &str, loader: &str) -> Result<String, String> {
    let artifact = ftb_artifact(id).ok_or("não é um mod da FTB")?;
    let (ver, url) = ftb_latest(artifact, loader, mc).ok_or_else(|| format!("a FTB não tem {artifact} para {loader} {mc}"))?;
    let file = format!("{artifact}-{loader}-{ver}.jar");
    if mods_dir.join(&file).exists() {
        return Err(format!("o arquivo {file} já está na pasta"));
    }
    http::download_to(&url, &mods_dir.join(&file))?;
    Ok(file)
}

/// Modrinth slugs worth trying for a mod id (most ids are their slug; a few well-known ones aren't).
fn modrinth_candidates(id: &str) -> Vec<String> {
    let alias: &[&str] = match id {
        "architectury" => &["architectury-api"],
        "fabric" | "fabric-api" => &["fabric-api"],
        "fabric_language_kotlin" | "fabric-language-kotlin" => &["fabric-language-kotlin"],
        "cloth_config" | "cloth-config" | "cloth-config2" => &["cloth-config"],
        "itemfilters" => &["item-filters"],
        "forgeconfigapiport" => &["forge-config-api-port"],
        "kotlinforforge" => &["kotlin-for-forge"],
        "puzzleslib" => &["puzzles-lib"],
        "yet_another_config_lib_v3" | "yet-another-config-lib" => &["yacl"],
        "owo" => &["owo-lib"],
        "resourcefullib" => &["resourceful-lib"],
        "trinkets" => &["trinkets"],
        "curios" => &["curios"],
        "playeranimator" => &["playeranimator"],
        "geckolib" => &["geckolib"],
        "balm" | "balm-fabric" | "balm-forge" | "balm-neoforge" => &["balm"],
        "lithostitched" => &["lithostitched"],
        "moonlight" => &["moonlight"],
        "bookshelf" => &["bookshelf-lib"],
        "rhino" => &["rhino"],
        "kubejs" => &["kubejs"],
        "patchouli" => &["patchouli"],
        _ => &[],
    };
    let mut out: Vec<String> = alias.iter().map(|s| s.to_string()).collect();
    for s in [id.to_string(), id.replace('_', "-")] {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// The mod ids of every jar in `mods_dir` except `skip`, with the file that holds each.
fn ids_in_folder(mods_dir: &Path, skip: Option<&str>) -> Vec<(String, String)> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(mods_dir) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".jar") || Some(name.as_str()) == skip {
            continue;
        }
        if let Some(m) = health::read_jar_meta(&e.path()) {
            for id in m.mod_ids.iter().chain(m.provides.iter()) {
                out.push((id.clone(), name.clone()));
            }
        }
    }
    out
}

fn install_from_modrinth(id: &str, mods_dir: &Path, mc: &str, loader: &str) -> Result<String, String> {
    let dir = mods_dir.to_string_lossy().to_string();
    for slug in modrinth_candidates(id) {
        let Ok(v) = crate::modrinth::versions(&json!({"slug": slug, "loader": loader, "mcVersion": mc, "projectType": "mod"})) else { continue };
        let Some(vid) = v["versions"].get(0).and_then(|x| x["id"].as_str()).map(String::from) else { continue };
        // Never touch a file the pack already has.
        if let Some(fname) = v["versions"][0]["filename"].as_str() {
            if mods_dir.join(fname).exists() {
                return Err(format!("o arquivo {fname} já está na pasta"));
            }
        }
        let Ok(res) = crate::modrinth::download(&vid, &dir, ".jar") else { continue };
        let Some(file) = res["filename"].as_str().map(String::from) else { continue };
        // A project with that slug may be another mod: keep it only when it really is `id`.
        let path = mods_dir.join(&file);
        let meta = health::read_jar_meta(&path);
        let real = meta
            .as_ref()
            .map(|m| m.mod_ids.iter().chain(m.provides.iter()).chain(m.nested_ids.iter()).any(|x| x == id))
            .unwrap_or(false);
        if real {
            // Don't add a second copy of a mod the pack already has under another file name.
            let new_ids: Vec<String> = meta.map(|m| m.mod_ids).unwrap_or_default();
            if let Some((dup, other)) = ids_in_folder(mods_dir, Some(&file)).into_iter().find(|(i, _)| new_ids.contains(i)) {
                let _ = std::fs::remove_file(&path);
                return Err(format!("\"{dup}\" já está instalado em {other}"));
            }
            return Ok(file);
        }
        let _ = std::fs::remove_file(&path);
    }
    Err("não está no Modrinth para essa versão".into())
}

/// The pack's Minecraft version and loader, from what the app or Prism wrote next to it.
pub fn pack_versions(game_dir: &Path) -> (Option<String>, Option<String>) {
    let read = |p: &Path| std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if let Some(v) = read(&game_dir.join(".packpilot-pack.json")) {
        let mc = v["mcVersion"].as_str().filter(|s| !s.is_empty()).map(String::from);
        let ld = v["loader"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase());
        if mc.is_some() && ld.is_some() {
            return (mc, ld);
        }
    }
    if let Some(v) = game_dir.parent().and_then(|p| read(&p.join("mmc-pack.json"))) {
        let comps = v["components"].as_array().cloned().unwrap_or_default();
        let ver = |uid: &str| comps.iter().find(|c| c["uid"].as_str() == Some(uid)).and_then(|c| c["version"].as_str()).map(String::from);
        let ld = if ver("net.fabricmc.fabric-loader").is_some() {
            Some("fabric".to_string())
        } else if ver("net.neoforged").is_some() {
            Some("neoforge".to_string())
        } else if ver("net.minecraftforge").is_some() {
            Some("forge".to_string())
        } else if ver("org.quiltmc.quilt-loader").is_some() {
            Some("quilt".to_string())
        } else {
            None
        };
        return (ver("net.minecraft"), ld);
    }
    // A CurseForge app instance keeps its versions in minecraftinstance.json.
    if let Some(v) = read(&game_dir.join("minecraftinstance.json")) {
        let mc = v["gameVersion"].as_str().filter(|s| !s.is_empty()).map(String::from);
        let name = v["baseModLoader"]["name"].as_str().unwrap_or("").to_ascii_lowercase();
        let ld = ["neoforge", "forge", "fabric", "quilt"].iter().find(|l| name.starts_with(*l)).map(|l| l.to_string());
        if mc.is_some() {
            return (mc, ld);
        }
    }
    (None, None)
}

/// Install every missing required library of the pack at `game_dir` (several rounds, since a
/// library can need another one). Nothing is removed and no key is needed.
pub fn complete_pack(game_dir: &Path, mc: Option<&str>, loader: Option<&str>, progress: &dyn Fn(String)) -> Result<Value, String> {
    let _lock = crate::backup::lock_profile(game_dir)?;
    let (found_mc, found_ld) = pack_versions(game_dir);
    let mc = mc.map(str::trim).filter(|s| !s.is_empty()).map(String::from).or(found_mc).ok_or(
        "Não descobri a versão do Minecraft deste modpack. Passe mcVersion (por exemplo 1.20.1).",
    )?;
    let loader = loader.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).or(found_ld).ok_or(
        "Não descobri o loader deste modpack. Passe loader (fabric, forge ou neoforge).",
    )?;
    let ftb_loader = if loader == "quilt" { "fabric".to_string() } else { loader.clone() };
    let mods_dir = game_dir.join("mods");
    if !mods_dir.is_dir() {
        return Err("Esse modpack não tem pasta de mods.".into());
    }
    let mut installed: Vec<Value> = vec![];
    let mut tried: BTreeSet<String> = BTreeSet::new();
    let mut still: Vec<Value> = vec![];
    for _round in 0..4 {
        let rep = health::check_modpack_health(game_dir, Some(&loader));
        let todo: Vec<(String, String)> = rep.missing.into_iter().filter(|(_, d)| !tried.contains(d)).collect();
        if todo.is_empty() {
            break;
        }
        for (owner, dep) in todo {
            if !tried.insert(dep.clone()) {
                continue;
            }
            progress(format!("Instalando a biblioteca que faltava: {dep}…"));
            let res = if ftb_artifact(&dep).is_some() {
                install_ftb(&dep, &mods_dir, &mc, &ftb_loader).map(|f| (f, "FTB"))
            } else {
                install_from_modrinth(&dep, &mods_dir, &mc, &loader).map(|f| (f, "Modrinth"))
            };
            match res {
                Ok((file, from)) => installed.push(json!({"modId": dep, "neededBy": owner, "file": file, "from": from})),
                Err(why) => still.push(json!({"modId": dep, "neededBy": owner, "why": why})),
            }
        }
    }
    let after = health::check_modpack_health(game_dir, Some(&loader));
    let left: Vec<Value> = after.missing.iter().map(|(o, d)| json!({"modId": d, "neededBy": o})).collect();
    Ok(json!({
        "success": left.is_empty(),
        "mcVersion": mc,
        "loader": loader,
        "installed": installed,
        "notFound": still,
        "stillMissing": left,
        "note": if left.is_empty() {
            "Every required library is installed now; nothing was removed."
        } else {
            "Some libraries aren't on FTB's server or Modrinth. Tell the user which ones in plain words and offer the closest Modrinth alternative — never remove the mods that need them from a ready-made pack."
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ftb_numbers_follow_minecraft() {
        assert_eq!(ftb_prefix("1.20.1").as_deref(), Some("2001"));
        assert_eq!(ftb_prefix("1.21.1").as_deref(), Some("2101"));
        assert_eq!(ftb_prefix("1.19.2").as_deref(), Some("1902"));
        assert_eq!(ftb_prefix("1.21").as_deref(), Some("2100"));
        assert_eq!(ftb_artifact("ftbquests"), Some("ftb-quests"));
        assert!(modrinth_candidates("architectury").contains(&"architectury-api".to_string()));
    }

    /// Network test on a real pack folder: LIBFIX_DIR=<gameDir> cargo test completes_real_pack -- --ignored
    #[test]
    #[ignore]
    fn completes_real_pack() {
        let dir = std::env::var("LIBFIX_DIR").expect("LIBFIX_DIR");
        let res = complete_pack(Path::new(&dir), None, None, &|m| println!("{m}")).unwrap();
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        assert_eq!(res["success"], json!(true));
    }
}
