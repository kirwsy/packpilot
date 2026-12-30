//! Build a ready-to-run Minecraft dedicated server folder from an existing modpack:
//! - Automatically filters out client-only mods (from jar metadata, Modrinth server_side, and
//!   known client-only visual/HUD mods).
//! - Copies `config/` (including quests) and `defaultconfigs/`.
//! - Optionally copies a world into `world/` while separating the owner's singleplayer character
//!   (`level.dat` `Data.Player` -> `playerdata/<owner_uuid>.dat`) so every player keeps their own
//!   character on the server.
//! - Downloads the Fabric server launcher jar (or Forge/NeoForge installer jar) and writes
//!   ready-to-click `iniciar-servidor.bat`, `iniciar-servidor.sh`, `server.properties`, `eula.txt`,
//!   and `COMO LIGAR O SERVIDOR - LEIA PRIMEIRO.txt`.

use crate::health;
use crate::http;
use crate::minecraft::{self, Env};
use crate::modrinth::API;
use crate::nbt;
use crate::port;
use crate::share;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Well-known client-only mods (shaders, HUDs, minimaps, rendering tweaks) that crash or do
/// nothing on a dedicated server even if their metadata doesn't mark them client-only.
const KNOWN_CLIENT_ONLY: &[&str] = &[
    "iris", "oculus", "sodium", "sodium-extra", "reeses-sodium-options", "reeses_sodium_options",
    "embeddium", "rubidium", "indium", "entityculling", "modmenu", "immediatelyfast",
    "xaerominimap", "xaeroworldmap", "journeymap", "lambdynamiclights", "sound_physics_remastered",
    "presencefootsteps", "blur", "zoomify", "continuity", "cullleaves", "betterf3",
    "shulkerboxtooltip", "controlling", "searchables", "skinlayers3d", "eatinganimationid",
    "notenoughanimations", "firstperson", "waveycapes", "visuality", "falling_leaves",
    "fallingleaves", "ambientenvironment", "entity_model_features", "entity_texture_features",
    "citresewn", "animatica", "capes", "drippyloadingscreen", "fancymenu",
];

pub(crate) fn client_mods(jar_paths: &[PathBuf], offline: bool, detected_mc: &mut Option<String>, detected_loader: &mut Option<String>) -> HashSet<PathBuf> {
    // Check Modrinth server_side for recognised mods
    let mut hash_to_project: HashMap<String, String> = HashMap::new();
    let mut unsupported_projects: HashSet<String> = HashSet::new();

    let jar_hashes: Vec<(PathBuf, String)> = jar_paths.iter().map(|p| (p.clone(), sha1_file(p).unwrap_or_default())).collect();
    if !offline && !jar_hashes.is_empty() {
        let hashes: Vec<String> = jar_hashes.iter().map(|(_, h)| h.clone()).filter(|h| !h.is_empty()).collect();
        for chunk in hashes.chunks(200) {
            if let Ok(resp) = http::agent(60)
                .post(&format!("{API}/version_files"))
                .set("Content-Type", "application/json")
                .send_json(json!({"hashes": chunk, "algorithm": "sha1"}))
            {
                if let Ok(Value::Object(map)) = resp.into_json::<Value>() {
                    for (h, v) in map {
                        if let Some(pid) = v["project_id"].as_str() {
                            hash_to_project.insert(h.to_lowercase(), pid.to_string());
                        }
                        if detected_mc.is_none() {
                            *detected_mc = v["game_versions"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string());
                        }
                        if detected_loader.is_none() {
                            *detected_loader = v["loaders"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string());
                        }
                    }
                }
            }
        }
        let pids: Vec<String> = hash_to_project.values().cloned().collect::<HashSet<_>>().into_iter().collect();
        for chunk in pids.chunks(100) {
            let list = serde_json::to_string(chunk).unwrap_or_default();
            if let Ok(Value::Array(projs)) = http::get_json(&format!("{API}/projects?ids={}", http::url_encode(&list))) {
                for p in projs {
                    if p["server_side"].as_str() == Some("unsupported") {
                        if let Some(id) = p["id"].as_str() {
                            unsupported_projects.insert(id.to_string());
                        }
                    }
                }
            }
        }
    }

    let mut skipped = HashSet::new();
    for (p, h) in &jar_hashes {
        let meta = health::read_jar_meta(p);
        let is_meta_client = meta.as_ref().map(|m| m.client_only).unwrap_or(false);
        let is_known_client = meta
            .as_ref()
            .map(|m| m.mod_ids.iter().any(|id| KNOWN_CLIENT_ONLY.contains(&id.as_str())))
            .unwrap_or(false);
        let is_modrinth_client = hash_to_project.get(h).map(|pid| unsupported_projects.contains(pid)).unwrap_or(false);

        if is_meta_client || is_known_client || is_modrinth_client {
            skipped.insert(p.clone());
        }
    }
    skipped
}

fn downloads_dir() -> PathBuf {
    dirs::download_dir().or_else(dirs::desktop_dir).or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir)
}

fn free_folder(dir: &Path, base: &str) -> PathBuf {
    let mut p = dir.join(base);
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({i})"));
        i += 1;
    }
    p
}

fn sha1_file(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut h = sha1_smol::Sha1::new();
    h.update(&bytes);
    Some(h.digest().to_string())
}

fn copy_tree_skip(from: &Path, to: &Path, skip: &[&str]) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("Could not create {}: {e}", to.display()))?;
    for e in std::fs::read_dir(from).map_err(|e| format!("Could not read {}: {e}", from.display()))?.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if skip.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let dest = to.join(&name);
        if ft.is_dir() {
            copy_tree_skip(&e.path(), &dest, skip)?;
        } else if ft.is_file() {
            std::fs::copy(e.path(), &dest).map_err(|err| format!("Could not copy {}: {err}", e.path().display()))?;
        }
    }
    Ok(())
}

/// Copy a world into `<server_dir>/world` and move `Data.Player` out of `level.dat` into
/// `playerdata/<owner_uuid>.dat` so the owner keeps their character on the dedicated server.
fn copy_world_for_server(env: &Env, game_dir: &Path, world_name: &str, dest_world: &Path) -> Result<bool, String> {
    let src_world = game_dir.join("saves").join(world_name);
    if !src_world.join("level.dat").is_file() {
        return Err(format!("World \"{world_name}\" not found in saves/."));
    }
    let level_bytes = std::fs::read(src_world.join("level.dat")).map_err(|e| format!("Could not read level.dat: {e}"))?;
    let (root_name, mut root) = nbt::read(&level_bytes).map_err(|e| format!("Could not read level.dat ({e})."))?;
    let data = root.get_mut("Data").ok_or("level.dat has no Data section.")?;
    let player = data.take("Player");
    let owner_uuid = player.as_ref().and_then(share::player_uuid_of).or_else(|| {
        if player.is_some() {
            share::first_account_uuid(env, game_dir)
        } else {
            None
        }
    });
    if player.is_some() && owner_uuid.is_none() {
        return Err("Não consegui identificar o dono do mundo para preservar o inventário. Entre na conta do Minecraft e tente novamente.".into());
    }
    let separated = player.is_some() && owner_uuid.is_some();

    copy_tree_skip(&src_world, dest_world, &["session.lock", "level.dat_old"])?;
    std::fs::write(dest_world.join("level.dat"), nbt::write_gz(&root_name, &root))
        .map_err(|e| format!("Could not write server level.dat: {e}"))?;
    if let (Some(p), Some(u)) = (player, owner_uuid) {
        let pd = dest_world.join("playerdata");
        std::fs::create_dir_all(&pd).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(pd.join(format!("{u}.dat_old")));
        std::fs::write(pd.join(format!("{u}.dat")), nbt::write_gz(b"", &p))
            .map_err(|e| format!("Could not write owner playerdata: {e}"))?;
    }
    Ok(separated)
}

/// Mojang's list of every Minecraft version (each points at a file with the server download).
pub const MOJANG_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// URL of the official vanilla `server.jar` for a Minecraft version.
pub fn vanilla_server_url(mc_ver: &str) -> Result<String, String> {
    let manifest = http::get_json(MOJANG_MANIFEST).map_err(|e| format!("Mojang's version list didn't answer: {e}"))?;
    let url = manifest["versions"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["id"].as_str() == Some(mc_ver)))
        .and_then(|v| v["url"].as_str())
        .ok_or_else(|| format!("Minecraft {mc_ver} isn't in Mojang's version list."))?
        .to_string();
    let detail = http::get_json(&url).map_err(|e| format!("Mojang didn't answer: {e}"))?;
    detail["downloads"]["server"]["url"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| format!("Minecraft {mc_ver} has no official server download."))
}

/// Put the server program in `server_dir` (Fabric launcher jar, vanilla server.jar, or the
/// Forge/NeoForge installer that sets the server up on first start) and write the start
/// scripts, `eula.txt` and `server.properties` (kept when one already exists).
/// Returns the server jar/installer name and a plain note for the guide.
#[allow(clippy::too_many_arguments)]
pub fn write_runtime(
    server_dir: &Path,
    pack_name: &str,
    mc_ver: &str,
    loader: &str,
    ram_gb: u64,
    accept_eula: bool,
    download: bool,
    progress: &dyn Fn(String),
) -> Result<(Option<String>, String), String> {
    let (server_jar_name, start_bat, start_sh, server_note): (Option<String>, String, String, String) = if matches!(loader, "fabric" | "vanilla" | "paper" | "purpur") {
        let mut jar_dl: Option<String> = None;
        if crate::hosting::plugins::supported(loader) {
            std::fs::create_dir_all(server_dir.join("plugins")).map_err(|e| e.to_string())?;
            if download {
                progress(format!("Baixando o servidor {loader} {mc_ver}…"));
                crate::hosting::plugins::runtime(server_dir, loader, mc_ver)?;
                jar_dl = Some("server.jar".into());
            }
        } else if download && loader == "fabric" {
            if let (Ok(lv), Ok(iv)) = (minecraft::latest_stable_fabric(mc_ver), minecraft::latest_fabric_installer()) {
                let jar_name = format!("fabric-server-mc.{mc_ver}-loader.{lv}-launcher.{iv}.jar");
                let url = format!(
                    "{}/versions/loader/{}/{}/{}/server/jar",
                    minecraft::FABRIC_META,
                    http::url_encode(mc_ver),
                    http::url_encode(&lv),
                    http::url_encode(&iv)
                );
                progress(format!("Baixando o executável do servidor Fabric {mc_ver}…"));
                if http::download_to(&url, &server_dir.join(&jar_name)).is_ok() {
                    jar_dl = Some(jar_name);
                }
            }
        } else if download {
            progress(format!("Baixando o servidor oficial do Minecraft {mc_ver}…"));
            let url = vanilla_server_url(mc_ver)?;
            http::download_to(&url, &server_dir.join("server.jar"))?;
            jar_dl = Some("server.jar".into());
        }
        let fallback = if loader == "fabric" { "fabric-server-launch.jar" } else { "server.jar" };
        let jar = jar_dl.clone().unwrap_or_else(|| fallback.into());
        let bat = format!("@echo off\r\ntitle Servidor {pack_name}\r\njava -Xms2G -Xmx{ram_gb}G -jar \"{jar}\" nogui\r\npause\r\n");
        let sh = format!("#!/usr/bin/env bash\ncd \"$(dirname \"$0\")\"\njava -Xms2G -Xmx{ram_gb}G -jar \"{jar}\" nogui\n");
        let note = match (jar_dl.is_some(), loader) {
            (_, "paper" | "purpur") => format!("Servidor {loader}. Coloque os plugins na pasta plugins/."),
            (true, "fabric") => "O servidor Fabric já foi baixado pronto dentro da pasta.".to_string(),
            (true, _) => "O servidor oficial do Minecraft já foi baixado pronto dentro da pasta.".to_string(),
            (false, "fabric") => "Baixe o jar do servidor Fabric em fabricmc.net/use/server/ e coloque nesta pasta.".to_string(),
            (false, _) => "Baixe o server.jar oficial em minecraft.net/download/server e coloque nesta pasta.".to_string(),
        };
        (jar_dl, bat, sh, note)
    } else {
        let mut installer_jar: Option<String> = None;
        if download {
            if let Ok(lv) = minecraft::loader_release(loader, mc_ver) {
                if let Ok(url) = minecraft::loader_installer_url(loader, mc_ver, &lv) {
                    let jn = format!("{loader}-{mc_ver}-{lv}-installer.jar");
                    progress(format!("Baixando instalador de servidor {loader} {lv}…"));
                    if http::download_to(&url, &server_dir.join(&jn)).is_ok() {
                        installer_jar = Some(jn);
                    }
                }
            }
        }
        let inst = installer_jar.clone().unwrap_or_else(|| format!("{loader}-installer.jar"));
        let bat = format!(
            "@echo off\r\ntitle Servidor {pack_name}\r\nif not exist run.bat (\r\n  echo Instalando arquivos do servidor pela primeira vez...\r\n  java -jar \"{inst}\" --installServer\r\n)\r\ncall run.bat\r\npause\r\n"
        );
        let sh = format!("#!/usr/bin/env bash\ncd \"$(dirname \"$0\")\"\nif [ ! -f run.sh ]; then\n  java -jar \"{inst}\" --installServer\nfi\nbash run.sh\n");
        let _ = std::fs::write(server_dir.join("user_jvm_args.txt"), format!("-Xms2G\n-Xmx{ram_gb}G\n"));
        let note = format!("Na primeira vez que o servidor ligar, o instalador do {loader} monta o servidor sozinho.");
        (installer_jar, bat, sh, note)
    };

    std::fs::write(server_dir.join("iniciar-servidor.bat"), &start_bat).map_err(|e| e.to_string())?;
    std::fs::write(server_dir.join("iniciar-servidor.sh"), &start_sh).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(server_dir.join("iniciar-servidor.sh"), std::fs::Permissions::from_mode(0o755));
    }
    std::fs::write(
        server_dir.join("eula.txt"),
        format!(
            "# Ao mudar eula=true voce concorda com o EULA do Minecraft (https://aka.ms/MinecraftEULA)\neula={}\n",
            if accept_eula { "true" } else { "false" }
        ),
    )
    .map_err(|e| e.to_string())?;
    if !server_dir.join("server.properties").exists() {
        std::fs::write(
            server_dir.join("server.properties"),
            format!(
                "motd=Servidor {pack_name} (Packpilot)\nlevel-name=world\ndifficulty=normal\nmax-players=10\nonline-mode=true\nview-distance=10\nsimulation-distance=8\nallow-flight=true\nserver-port=25565\n"
            ),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok((server_jar_name, server_note))
}

/// Build a ready-to-run server folder in Downloads (or `out_dir`).
pub fn create_server_pack(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    let has_world = args["world"].as_str().is_some_and(|s| !s.trim().is_empty());
    let source = port::resolve_source_flex(env, args["source_dir"].as_str().unwrap_or(""), !has_world)?;
    let pack_name = args["pack_name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| source.name.clone());
    let ram_gb = args["ram_gb"].as_u64().unwrap_or(4).clamp(2, 32);
    let accept_eula = args["accept_eula"].as_bool().unwrap_or(false);
    let world_opt = args["world"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string());
    let offline = args["offline_test"].as_bool() == Some(true);

    progress("Analisando quais mods funcionam no servidor…".into());
    let mut jar_paths: Vec<PathBuf> = std::fs::read_dir(source.game_dir.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("jar")).unwrap_or(false))
        .collect();
    jar_paths.sort();

    let mut detected_mc = args["mc_version"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string()).or(source.mc.clone());
    let mut detected_loader = args["loader"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase()).or(source.loader.clone());
    let clients = client_mods(&jar_paths, offline, &mut detected_mc, &mut detected_loader);
    let mc_ver = detected_mc.unwrap_or_else(|| "1.21.1".into());
    let loader = detected_loader.unwrap_or_else(|| {
        if has_world && jar_paths.is_empty() { "vanilla".into() } else { "fabric".into() }
    });

    let out_base = args["out_dir"].as_str().filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(downloads_dir);
    std::fs::create_dir_all(&out_base).map_err(|e| format!("Could not create {}: {e}", out_base.display()))?;
    let safe_pack = pack_name.chars().map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect::<String>();
    let server_dir = free_folder(&out_base, &format!("{safe_pack} - servidor"));
    std::fs::create_dir_all(server_dir.join("mods")).map_err(|e| format!("Could not create server mods folder: {e}"))?;

    let mut included_mods: Vec<String> = vec![];
    let mut skipped_client_mods: Vec<String> = vec![];

    for p in &jar_paths {
        let fname = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if clients.contains(p) {
            skipped_client_mods.push(fname);
        } else {
            std::fs::copy(p, server_dir.join("mods").join(&fname)).map_err(|e| format!("Could not copy mod {fname}: {e}"))?;
            included_mods.push(fname);
        }
    }

    // Copy configs & quests
    for d in ["config", "defaultconfigs"] {
        if source.game_dir.join(d).is_dir() {
            progress(format!("Copiando {d}/ para o servidor…"));
            copy_tree_skip(&source.game_dir.join(d), &server_dir.join(d), &[".modbot-backup", ".modbot-tmp"])?;
        }
    }

    // Optional world copy with character separation
    let mut world_separated = false;
    if let Some(ref w) = world_opt {
        if !minecraft::safe_basename(w) {
            return Err("Invalid world folder name.".into());
        }
        progress(format!("Copiando o mundo \"{w}\" para o servidor…"));
        world_separated = copy_world_for_server(env, &source.game_dir, w, &server_dir.join("world"))?;
    }

    let (server_jar_name, server_note) = write_runtime(&server_dir, &pack_name, &mc_ver, &loader, ram_gb, accept_eula, !offline, progress)?;

    // Plain Portuguese guide inside the server folder
    let mut guide = String::new();
    guide.push_str(&format!("SERVIDOR \"{pack_name}\" ({loader} {mc_ver}) — COMO LIGAR\n======================================================\n\n"));
    guide.push_str("1) ACEITE O EULA DO MINECRAFT\n");
    if accept_eula {
        guide.push_str("   Você já marcou que concorda com o EULA (eula=true já está salvo).\n\n");
    } else {
        guide.push_str("   Abra o arquivo \"eula.txt\" e troque  eula=false  por  eula=true  e salve.\n\n");
    }
    guide.push_str("2) LIGUE O SERVIDOR\n");
    guide.push_str(&format!("   • Windows: dê dois cliques em \"iniciar-servidor.bat\" (usa até {ram_gb} GB de RAM).\n"));
    guide.push_str("   • Mac / Linux: rode  bash iniciar-servidor.sh  no terminal.\n");
    guide.push_str(&format!("   {server_note}\n\n"));
    guide.push_str("3) COMO OS AMIGOS ENTRAM\n");
    guide.push_str("   • Os amigos precisam da mesma versão do Minecraft, do mesmo loader e dos mods do pack.\n");
    guide.push_str("   • Na mesma rede Wi-Fi: eles usam o IP local do seu PC (porta 25565).\n");
    guide.push_str("   • Pela internet (sem mexer no roteador): use o programa gratuito Playit.gg (túnel Minecraft Java)\n");
    guide.push_str("     ou envie esta pasta pronta para uma hospedagem de Minecraft.\n\n");
    if let Some(ref w) = world_opt {
        guide.push_str(&format!("4) MUNDO INCLUÍDO: \"{w}\"\n"));
        if world_separated {
            guide.push_str("   Seu personagem foi separado para a sua conta em playerdata: você e seus amigos entram cada um com o próprio personagem.\n\n");
        } else {
            guide.push_str("   Todos os jogadores entram com os próprios personagens pela conta do Minecraft.\n\n");
        }
    }
    guide.push_str(&format!("MODS NO SERVIDOR ({}):\n", included_mods.len()));
    for m in &included_mods {
        guide.push_str(&format!("  - {m}\n"));
    }
    if !skipped_client_mods.is_empty() {
        guide.push_str(&format!("\nMODS SÓ VISUAIS / DO CLIENTE REMOVIDOS DO SERVIDOR ({}):\n", skipped_client_mods.len()));
        guide.push_str("(Seus amigos continuam usando esses mods no jogo deles normalmente.)\n");
        for m in &skipped_client_mods {
            guide.push_str(&format!("  - {m}\n"));
        }
    }
    guide.push_str("\nFeito com o Packpilot.\n");
    std::fs::write(
        server_dir.join("COMO LIGAR O SERVIDOR - LEIA PRIMEIRO.txt"),
        format!("\u{feff}{}", guide.replace('\n', "\r\n")).as_bytes(),
    )
    .map_err(|e| e.to_string())?;

    Ok(json!({
        "success": true,
        "folder": server_dir.to_string_lossy(),
        "packName": pack_name,
        "minecraftVersion": mc_ver,
        "loader": loader,
        "ramGb": ram_gb,
        "serverJar": server_jar_name,
        "includedModsCount": included_mods.len(),
        "skippedClientMods": skipped_client_mods,
        "worldIncluded": world_opt,
        "worldCharactersSeparated": world_separated,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::Tag;
    use std::io::Write;

    fn make_jar(path: &Path, fabric_json: Value) {
        let f = std::fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(fabric_json.to_string().as_bytes()).unwrap();
        zw.finish().unwrap();
    }

    #[test]
    fn hosts_vanilla_save_without_mods_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let save = root.join("saves/Casa");
        std::fs::create_dir_all(&save).unwrap();
        let level = Tag::Compound(vec![(b"Data".to_vec(), Tag::Compound(vec![]))]);
        std::fs::write(save.join("level.dat"), nbt::write_gz(b"", &level)).unwrap();
        let env = Env::Official { mc_dir: root.join("mc") };
        let result = create_server_pack(&env, &json!({
            "source_dir": root, "world": "Casa", "mc_version": "1.21.1",
            "out_dir": root.join("out"), "offline_test": true
        }), &|_| {}).unwrap();
        assert_eq!(result["loader"], "vanilla");
        assert!(Path::new(result["folder"].as_str().unwrap()).join("world/level.dat").is_file());
    }

    #[test]
    fn builds_server_filtering_client_mods_and_separating_world() {
        let root = std::env::temp_dir().join(format!("mbl-srv-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pack = root.join("pack");
        let out = root.join("out");
        let world = pack.join("saves/Aventura");
        std::fs::create_dir_all(pack.join("mods")).unwrap();
        std::fs::create_dir_all(pack.join("config")).unwrap();
        std::fs::create_dir_all(&world).unwrap();

        make_jar(&pack.join("mods/sodium.jar"), json!({"id": "sodium", "environment": "client"}));
        make_jar(&pack.join("mods/waystones.jar"), json!({"id": "waystones", "environment": "*"}));
        std::fs::write(pack.join("config/waystones.json"), b"{}").unwrap();

        let owner_player = Tag::Compound(vec![
            (b"UUID".to_vec(), Tag::IntArray(vec![1, 2, 3, 4])),
            (b"XpLevel".to_vec(), Tag::Int(20)),
        ]);
        let lvl = Tag::Compound(vec![(
            b"Data".to_vec(),
            Tag::Compound(vec![
                (b"LevelName".to_vec(), Tag::Str(b"Aventura".to_vec())),
                (b"Player".to_vec(), owner_player),
            ]),
        )]);
        std::fs::write(world.join("level.dat"), nbt::write_gz(b"", &lvl)).unwrap();

        let env = Env::Official { mc_dir: root.join("mc") };
        let res = create_server_pack(
            &env,
            &json!({
                "source_dir": pack.to_string_lossy(),
                "pack_name": "AventuraPack",
                "mc_version": "1.21.1",
                "loader": "fabric",
                "world": "Aventura",
                "ram_gb": 6,
                "accept_eula": true,
                "out_dir": out.to_string_lossy(),
                "offline_test": true
            }),
            &|_| {},
        )
        .expect("server pack ok");

        assert_eq!(res["success"], json!(true));
        assert_eq!(res["includedModsCount"], json!(1));
        assert_eq!(res["skippedClientMods"], json!(["sodium.jar"]));
        assert_eq!(res["worldCharactersSeparated"], json!(true));

        let sdir = PathBuf::from(res["folder"].as_str().unwrap());
        assert!(sdir.join("mods/waystones.jar").is_file());
        assert!(!sdir.join("mods/sodium.jar").exists());
        assert!(sdir.join("iniciar-servidor.bat").is_file());
        assert!(sdir.join("COMO LIGAR O SERVIDOR - LEIA PRIMEIRO.txt").is_file());
        assert!(sdir.join("world/playerdata/00000001-0000-0002-0000-000300000004.dat").is_file());
        let (_, zlvl) = nbt::read(&std::fs::read(sdir.join("world/level.dat")).unwrap()).unwrap();
        assert!(zlvl.get("Data").unwrap().get("Player").is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
