//! Export a full modpack (mods, shaders, resource packs, configs and quests) as a standard
//! Modrinth `.mrpack` file (formatVersion 1) that friends can import in Packpilot,
//! Prism Launcher, or the Modrinth App.

use crate::http;
use crate::minecraft::{self, Env};
use crate::modrinth::{API, PACK_HOSTS};
use crate::port;
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

fn sha1_and_sha512(path: &Path) -> Result<(String, String, u64), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let mut s1 = sha1_smol::Sha1::new();
    s1.update(&bytes);
    let mut s512 = Sha512::new();
    s512.update(&bytes);
    let h512 = s512.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok((s1.digest().to_string(), h512, bytes.len() as u64))
}

fn downloads_dir() -> PathBuf {
    dirs::download_dir().or_else(dirs::desktop_dir).or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir)
}

fn free_mrpack_path(dir: &Path, base: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.mrpack"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({i}).mrpack"));
        i += 1;
    }
    p
}

fn is_private_config(rel: &str) -> bool {
    let low = rel.to_lowercase();
    if low.starts_with("config/ftbquests/") || low.starts_with("config/heracles/") {
        return false;
    }
    low.ends_with(".modbot-backup")
        || low.ends_with(".modbot-tmp")
        || low.contains("token")
        || low.contains("secret")
        || low.contains("password")
        || low.contains("credentials")
        || low.contains("account")
}

fn add_overrides_tree(zw: &mut zip::ZipWriter<std::fs::File>, from: &Path, rel_prefix: &str, count: &mut usize, server: bool) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(from) else { return Ok(()) };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_prefix}/{name}");
        if is_private_config(&rel) || (server && (crate::hosting::sync::private(&name) || crate::packs::plain(&e.path()).is_err())) {
            continue;
        }
        if ft.is_dir() {
            add_overrides_tree(zw, &e.path(), &rel, count, server)?;
        } else if ft.is_file() {
            if server {
                let Some(data) = crate::hosting::sync::public_data(&e.path())? else { continue };
                zw.start_file(format!("overrides/{rel}"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
                zw.write_all(&data).map_err(|e| e.to_string())?;
                *count += 1;
                continue;
            }
            let zip_path = format!("overrides/{rel}");
            zw.start_file(zip_path, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated))
                .map_err(|err| err.to_string())?;
            let mut f = std::fs::File::open(e.path()).map_err(|err| format!("Could not open {}: {err}", e.path().display()))?;
            std::io::copy(&mut f, zw).map_err(|err| err.to_string())?;
            *count += 1;
        }
    }
    Ok(())
}

/// Export a modpack folder to `<pack_name>.mrpack` in Downloads (or `out_dir`).
pub fn export_mrpack(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    let source = port::resolve_source_flex(env, args["source_dir"].as_str().unwrap_or(""), true)?;
    export_source(source, args, progress, None)
}

pub(crate) fn export_source(source:port::Source, args:&Value, progress:&dyn Fn(String), server_loader:Option<&str>) -> Result<Value,String> {
    let server = server_loader.is_some();
    let include_unmatched = args["include_unmatched"].as_bool().unwrap_or(true);
    let include_options = !server && args["include_options"].as_bool().unwrap_or(false);
    let lookup_modrinth = args["offline_test"].as_bool() != Some(true);
    let pack_name = args["pack_name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| source.name.clone());

    progress(format!("Lendo arquivos do modpack \"{pack_name}\"…"));
    struct TrackedFile {
        rel_path: String,
        disk_path: PathBuf,
        sha1: String,
        sha512: String,
        size: u64,
    }
    let mut tracked: Vec<TrackedFile> = vec![];
    for (folder, ext) in [("mods", ".jar"), ("shaderpacks", ".zip"), ("resourcepacks", ".zip")] {
        if server && folder != "mods" { continue; }
        let dir = source.game_dir.join(folder);
        if server && dir.exists() { crate::packs::plain(&dir)?; }
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                if !e.path().is_file() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                if server && (crate::packs::plain(&e.path()).is_err() || crate::hosting::sync::private(&name)) { continue; }
                if !name.to_lowercase().ends_with(ext) {
                    continue;
                }
                let (sha1, sha512, size) = sha1_and_sha512(&e.path())?;
                tracked.push(TrackedFile {
                    rel_path: format!("{folder}/{name}"),
                    disk_path: e.path(),
                    sha1,
                    sha512,
                    size,
                });
            }
        }
    }

    // Resolve download URLs from Modrinth by SHA-1
    let mut modrinth_map: HashMap<String, Value> = HashMap::new();
    if lookup_modrinth && !tracked.is_empty() {
        progress("Reconhecendo os mods no Modrinth…".into());
        let hashes: Vec<String> = tracked.iter().map(|f| f.sha1.clone()).collect();
        for chunk in hashes.chunks(200) {
            if let Ok(resp) = http::agent(90)
                .post(&format!("{API}/version_files"))
                .set("Content-Type", "application/json")
                .send_json(json!({"hashes": chunk, "algorithm": "sha1"}))
            {
                if let Ok(Value::Object(map)) = resp.into_json::<Value>() {
                    for (k, v) in map {
                        modrinth_map.insert(k.to_lowercase(), v);
                    }
                }
            }
        }
    }

    // Determine Minecraft version & loader
    let mut mc_ver = args["mc_version"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or(source.mc.clone());
    let mut loader = args["loader"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .or(source.loader.clone());
    if mc_ver.is_none() || loader.is_none() {
        for v in modrinth_map.values() {
            if mc_ver.is_none() {
                mc_ver = v["game_versions"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string());
            }
            if loader.is_none() {
                loader = v["loaders"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string());
            }
        }
    }
    let mc_ver = mc_ver.unwrap_or_else(|| "1.21.1".into());
    let loader = loader.unwrap_or_else(|| "fabric".into());

    // Build Modrinth dependencies object
    let mut deps = serde_json::Map::new();
    deps.insert("minecraft".into(), json!(mc_ver));
    let loader_key = match loader.as_str() {
        "forge" => "forge",
        "neoforge" => "neoforge",
        "quilt" => "quilt-loader",
        _ => "fabric-loader",
    };
    let loader_ver = if let Some(v) = server_loader.filter(|s| !s.is_empty()) { v.into() } else { match loader.as_str() {
        "fabric" => if lookup_modrinth { minecraft::latest_stable_fabric(&mc_ver).unwrap_or_else(|_| "0.16.10".into()) } else { "0.16.10".into() },
        "forge" | "neoforge" => if lookup_modrinth { minecraft::loader_release(&loader, &mc_ver).unwrap_or_else(|_| "latest".into()) } else { "latest".into() },
        _ => "0.16.10".into(),
    }};
    deps.insert(loader_key.into(), json!(loader_ver));

    let mut index_files: Vec<Value> = vec![];
    let mut unmatched: Vec<TrackedFile> = vec![];
    for tf in tracked {
        let matched_url = modrinth_map.get(&tf.sha1).and_then(|ver| {
            ver["files"].as_array()?.iter().find_map(|f| {
                let h = f["hashes"]["sha1"].as_str().unwrap_or("").to_lowercase();
                let u = f["url"].as_str()?;
                let host = http::host_of(u).unwrap_or_default();
                if (h == tf.sha1 || f["primary"].as_bool() == Some(true)) && PACK_HOSTS.contains(&host.as_str()) {
                    Some(u.to_string())
                } else {
                    None
                }
            })
        });
        if let Some(url) = matched_url {
            index_files.push(json!({
                "path": tf.rel_path,
                "hashes": {"sha1": tf.sha1, "sha512": tf.sha512},
                "env": {"client": "required", "server": if tf.rel_path.starts_with("mods/") { "required" } else { "unsupported" }},
                "downloads": [url],
                "fileSize": tf.size,
            }));
        } else {
            unmatched.push(tf);
        }
    }

    let out_dir = args["out_dir"].as_str().filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(downloads_dir);
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("Could not create {}: {e}", out_dir.display()))?;
    let safe_name = pack_name.chars().map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect::<String>();
    let out_path = free_mrpack_path(&out_dir, &safe_name);
    let part = out_path.with_extension("mrpack.part");

    progress("Empacotando o arquivo .mrpack…".into());
    let file = std::fs::File::create(&part).map_err(|e| format!("Could not create output file: {e}"))?;
    let mut zw = zip::ZipWriter::new(file);
    let mut overrides_count = 0usize;
    let mut bundled_unmatched: Vec<String> = vec![];
    let mut skipped_unmatched: Vec<String> = vec![];

    let res = (|| -> Result<(), String> {
        let index = json!({
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": "1.0.0",
            "name": pack_name,
            "summary": format!("Exportado com Packpilot ({loader} {mc_ver})"),
            "files": index_files,
            "dependencies": deps,
        });
        zw.start_file("modrinth.index.json", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated))
            .map_err(|e| e.to_string())?;
        zw.write_all(serde_json::to_string_pretty(&index).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?;

        // Bundle unmatched jars/packs directly into overrides/ if requested
        for u in unmatched {
            if include_unmatched {
                zw.start_file(format!("overrides/{}", u.rel_path), zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated))
                    .map_err(|e| e.to_string())?;
                let mut f = std::fs::File::open(&u.disk_path).map_err(|e| e.to_string())?;
                std::io::copy(&mut f, &mut zw).map_err(|e| e.to_string())?;
                overrides_count += 1;
                bundled_unmatched.push(u.rel_path);
            } else {
                skipped_unmatched.push(u.rel_path);
            }
        }
        // Include config/ (includes quests!) and defaultconfigs/
        for dir_name in ["config", "defaultconfigs", "kubejs"] {
            if !server && dir_name == "kubejs" { continue; }
            let d = source.game_dir.join(dir_name);
            if d.is_dir() {
                if server { crate::packs::plain(&d)?; }
                add_overrides_tree(&mut zw, &d, dir_name, &mut overrides_count, server)?;
            }
        }
        if include_options && source.game_dir.join("options.txt").is_file() {
            zw.start_file("overrides/options.txt", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated))
                .map_err(|e| e.to_string())?;
            let mut f = std::fs::File::open(source.game_dir.join("options.txt")).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut zw).map_err(|e| e.to_string())?;
            overrides_count += 1;
        }
        zw.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(e) = res {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Could not export .mrpack: {e}"));
    }
    std::fs::rename(&part, &out_path).map_err(|e| format!("Could not finish .mrpack: {e}"))?;
    let size_mb = (std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0 * 10.0).round() / 10.0;

    Ok(json!({
        "success": true,
        "file": out_path.to_string_lossy(),
        "folder": out_dir.to_string_lossy(),
        "sizeMb": size_mb,
        "packName": pack_name,
        "minecraftVersion": mc_ver,
        "loader": loader,
        "modrinthFiles": index_files.len(),
        "bundledOverrides": bundled_unmatched,
        "skipped": skipped_unmatched,
        "overridesCount": overrides_count,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_mrpack_with_manifest_configs_quests_and_overrides() {
        let root = std::env::temp_dir().join(format!("mbl-export-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pack = root.join("pack");
        let out = root.join("out");
        std::fs::create_dir_all(pack.join("mods")).unwrap();
        std::fs::create_dir_all(pack.join("config/heracles/quests")).unwrap();
        std::fs::write(pack.join("mods/custom-mod.jar"), b"fakejarbytes").unwrap();
        std::fs::write(pack.join("config/my-mod.toml"), b"ok = true\n").unwrap();
        std::fs::write(pack.join("config/heracles/groups.txt"), b"Inicio\n").unwrap();
        std::fs::write(pack.join("config/my-secret-token.json"), b"secret").unwrap();

        let env = Env::Official { mc_dir: root.join("mc") };
        let res = export_mrpack(
            &env,
            &json!({
                "source_dir": pack.to_string_lossy(),
                "pack_name": "Meu Pack Legal",
                "mc_version": "1.21.1",
                "loader": "fabric",
                "out_dir": out.to_string_lossy(),
                "offline_test": true
            }),
            &|_| {},
        )
        .expect("export ok");

        assert_eq!(res["success"], json!(true));
        let p = PathBuf::from(res["file"].as_str().unwrap());
        assert!(p.is_file());
        let mut za = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        let names: Vec<String> = (0..za.len()).map(|i| za.by_index(i).unwrap().name().to_string()).collect();
        assert!(names.contains(&"modrinth.index.json".to_string()));
        assert!(names.contains(&"overrides/mods/custom-mod.jar".to_string()));
        assert!(names.contains(&"overrides/config/my-mod.toml".to_string()));
        assert!(names.contains(&"overrides/config/heracles/groups.txt".to_string()));
        assert!(!names.iter().any(|n| n.contains("secret-token")));

        let _ = std::fs::remove_dir_all(&root);
    }
}
