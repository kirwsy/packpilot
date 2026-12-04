//! "Mandar mundo para amigos": pack a world into one .zip with a plain guide, so a friend
//! can host it, and make sure each player keeps their own character.
//!
//! Why characters get swapped: in a singleplayer world the owner's character (inventory,
//! position, XP...) is stored inside `level.dat` as `Data.Player`, not in
//! `playerdata/<uuid>.dat` like everyone else's. Minecraft gives that `Data.Player` to
//! whoever opens the world in singleplayer, so when a friend hosts it, the friend gets the
//! owner's character and the owner joins as a fresh player. The fix used here: in the copy
//! that goes into the .zip, `Data.Player` is moved to `playerdata/<owner uuid>.dat` and removed
//! from `level.dat`. Then every player, host or not, is loaded from their own file: the friend
//! hosting gets their own character (or a new one at spawn), and the owner gets theirs back
//! on joining. The original world on this computer isn't changed.

use crate::minecraft::{self, Env};
use crate::nbt::{self, Tag};
use crate::port;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Never put these in the .zip (Minecraft keeps session.lock locked; level.dat_old still holds
/// the owner's character in level.dat form, which would undo the fix if it were ever used).
const SKIP: [&str; 2] = ["session.lock", "level.dat_old"];

fn uuid_from_ints(v: &[i32]) -> Option<String> {
    if v.len() != 4 {
        return None;
    }
    let hex: String = v.iter().map(|x| format!("{:08x}", *x as u32)).collect();
    Some(dashed(&hex))
}

fn uuid_from_longs(most: i64, least: i64) -> String {
    dashed(&format!("{:016x}{:016x}", most as u64, least as u64))
}

fn dashed(hex32: &str) -> String {
    let h = hex32.to_lowercase();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn undashed(u: &str) -> String {
    u.replace('-', "").to_lowercase()
}

/// The character's own UUID, as Minecraft stores it on the entity.
pub fn player_uuid_of(player: &Tag) -> Option<String> {
    player_uuid(player)
}

/// First known Minecraft account UUID on this computer (dashed), for fallback when a world's
/// `Data.Player` doesn't embed its own UUID.
pub fn first_account_uuid(env: &Env, game_dir: &Path) -> Option<String> {
    let accounts = known_accounts(env, game_dir);
    accounts.iter().find(|a| a.2).or_else(|| accounts.first()).map(|a| dashed(&a.0))
}

fn player_uuid(player: &Tag) -> Option<String> {
    if let Some(Tag::IntArray(v)) = player.get("UUID") {
        return uuid_from_ints(v);
    }
    match (player.get("UUIDMost"), player.get("UUIDLeast")) {
        (Some(Tag::Long(m)), Some(Tag::Long(l))) => Some(uuid_from_longs(*m, *l)),
        _ => None,
    }
}

/// Accounts this computer knows (uuid without dashes → name), from the launchers' own files.
/// Only the profile id and name are read; tokens in those files are never touched.
fn known_accounts(env: &Env, game_dir: &Path) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = vec![];
    let mut push = |id: &str, name: &str, active: bool| {
        let id = undashed(id);
        if id.len() == 32 && !name.is_empty() && !out.iter().any(|(i, _, _)| *i == id) {
            out.push((id, name.to_string(), active));
        }
    };
    let read = |p: PathBuf| std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    match env {
        Env::Official { mc_dir } => {
            for f in ["launcher_accounts.json", "launcher_accounts_microsoft_store.json"] {
                if let Some(v) = read(mc_dir.join(f)) {
                    let active = v["activeAccountLocalId"].as_str().unwrap_or("").to_string();
                    for (k, a) in v["accounts"].as_object().cloned().unwrap_or_default() {
                        push(a["minecraftProfile"]["id"].as_str().unwrap_or(""), a["minecraftProfile"]["name"].as_str().unwrap_or(""), k == active);
                    }
                }
            }
        }
        Env::Prism { data_dir, .. } => {
            if let Some(v) = read(data_dir.join("accounts.json")) {
                for a in v["accounts"].as_array().cloned().unwrap_or_default() {
                    push(a["profile"]["id"].as_str().unwrap_or(""), a["profile"]["name"].as_str().unwrap_or(""), a["active"].as_bool() == Some(true));
                }
            }
        }
    }
    for dir in [game_dir.to_path_buf()] {
        if let Some(v) = read(dir.join("usercache.json")) {
            for e in v.as_array().cloned().unwrap_or_default() {
                push(e["uuid"].as_str().unwrap_or(""), e["name"].as_str().unwrap_or(""), false);
            }
        }
    }
    out
}

fn out_dir() -> PathBuf {
    dirs::download_dir().or_else(dirs::desktop_dir).or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir)
}

fn free_name(dir: &Path, base: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.zip"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({i}).zip"));
        i += 1;
    }
    p
}

fn add_tree(zw: &mut zip::ZipWriter<std::fs::File>, from: &Path, prefix: &str, skip_root: &[&str], count: &mut (u64, u64)) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(from).map_err(|e| format!("Could not read {}: {e}", from.display()))?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        let inner = format!("{prefix}/{name}");
        if ft.is_dir() {
            if skip_root.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            }
            zw.add_directory(format!("{inner}/"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
            add_tree(zw, &e.path(), &inner, &[], count)?;
        } else if ft.is_file() {
            if SKIP.contains(&name.as_str()) || skip_root.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(size >= 0xFFFF_0000);
            zw.start_file(inner, opts).map_err(|e| e.to_string())?;
            let mut f = std::fs::File::open(e.path()).map_err(|err| format!("Could not open {}: {err}", e.path().display()))?;
            std::io::copy(&mut f, zw).map_err(|e| e.to_string())?;
            count.0 += 1;
            count.1 += size;
        }
    }
    Ok(())
}

fn add_bytes(zw: &mut zip::ZipWriter<std::fs::File>, name: &str, bytes: &[u8]) -> Result<(), String> {
    zw.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).map_err(|e| e.to_string())?;
    zw.write_all(bytes).map_err(|e| e.to_string())
}

/// Make "<world> - para amigos.zip" in the Downloads folder (or `out_dir`).
pub fn share_world(env: &Env, args: &Value, progress: &dyn Fn(String)) -> Result<Value, String> {
    let source = port::resolve_source_flex(env, args["source_dir"].as_str().unwrap_or(""), false)?;
    let world = args["world"].as_str().unwrap_or("").trim().to_string();
    if world.is_empty() || !minecraft::safe_basename(&world) {
        return Err("world must be the world's folder name from the pack's saves (see check_modpack_port's worlds).".into());
    }
    let wdir = source.game_dir.join("saves").join(&world);
    let level_path = wdir.join("level.dat");
    if !level_path.is_file() {
        return Err(format!("There's no world named \"{world}\" in that pack's saves folder."));
    }
    let include_mods = args["include_mods"].as_bool().unwrap_or(false);
    progress(format!("Lendo o mundo \"{world}\"…"));
    let level_bytes = std::fs::read(&level_path).map_err(|e| format!("Could not read level.dat: {e}"))?;
    let (root_name, mut root) = nbt::read(&level_bytes).map_err(|e| format!("level.dat couldn't be read ({e}). Is the world damaged?"))?;
    let data = root.get_mut("Data").ok_or("level.dat has no Data section.")?;
    let level_name = data.get("LevelName").and_then(|t| t.as_str()).unwrap_or_else(|| world.clone());
    let mc_version = data.get("Version").and_then(|v| v.get("Name")).and_then(|t| t.as_str()).or(source.mc.clone()).unwrap_or_default();
    let player = data.take("Player");

    // Whose character is in level.dat?
    let accounts = known_accounts(env, &source.game_dir);
    let mut owner_uuid = player.as_ref().and_then(player_uuid);
    let mut uuid_from = "the character itself";
    if owner_uuid.is_none() && player.is_some() {
        if let Some(a) = accounts.iter().find(|a| a.2).or_else(|| accounts.first()) {
            owner_uuid = Some(dashed(&a.0));
            uuid_from = "the launcher's account";
        }
    }
    let owner_name = owner_uuid.as_ref().and_then(|u| accounts.iter().find(|a| a.0 == undashed(u)).map(|a| a.1.clone()));
    let separated = player.is_some() && owner_uuid.is_some();
    if player.is_some() && owner_uuid.is_none() {
        return Err("This world's owner character has no id and no Minecraft account was found on this computer, so it can't be kept apart safely. Open the launcher, log in once, and try again.".into());
    }

    let skip_owner_file = owner_uuid.as_ref().map(|u| format!("{u}.dat"));
    let other_players = count_other_players(&wdir.join("playerdata"), skip_owner_file.as_deref());
    let mod_names = list_mod_names(&source.game_dir);
    let loader = source.loader.clone().or_else(|| guess_loader(&mod_names));

    let dir = args["out_dir"].as_str().filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(out_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let zip_path = free_name(&dir, &format!("{} - para amigos", world));
    let part = zip_path.with_extension("zip.part");
    let file = std::fs::File::create(&part).map_err(|e| format!("Could not create the file: {e}"))?;
    let mut zw = zip::ZipWriter::new(file);
    let mut count = (0u64, 0u64);
    let result = (|| -> Result<(), String> {
        progress(format!("Copiando o mundo \"{world}\" para o arquivo…"));
        // Everything except level.dat (rewritten below) and the owner's stale playerdata file.
        let skip_root = ["level.dat"];
        zw.add_directory(format!("{world}/"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
        let mut had_playerdata_dir = false;
        let mut entries: Vec<_> = std::fs::read_dir(&wdir).map_err(|e| e.to_string())?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && name == "playerdata" && separated {
                had_playerdata_dir = true;
                zw.add_directory(format!("{world}/playerdata/"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
                let own = skip_owner_file.clone().unwrap_or_default();
                let own_old = own.replace(".dat", ".dat_old");
                add_tree(&mut zw, &e.path(), &format!("{world}/playerdata"), &[own.as_str(), own_old.as_str()], &mut count)?;
            } else if ft.is_dir() {
                if name == "playerdata" {
                    had_playerdata_dir = true;
                }
                zw.add_directory(format!("{world}/{name}/"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
                add_tree(&mut zw, &e.path(), &format!("{world}/{name}"), &[], &mut count)?;
            } else if ft.is_file() && !skip_root.contains(&name.as_str()) && !SKIP.contains(&name.as_str()) {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(size >= 0xFFFF_0000);
                zw.start_file(format!("{world}/{name}"), opts).map_err(|e| e.to_string())?;
                let mut f = std::fs::File::open(e.path()).map_err(|e| e.to_string())?;
                std::io::copy(&mut f, &mut zw).map_err(|e| e.to_string())?;
                count.0 += 1;
                count.1 += size;
            }
        }
        // level.dat without the owner's character, and the character in its own file.
        add_bytes(&mut zw, &format!("{world}/level.dat"), &nbt::write_gz(&root_name, &root))?;
        if let (Some(p), Some(u)) = (&player, &owner_uuid) {
            if !had_playerdata_dir {
                zw.add_directory(format!("{world}/playerdata/"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
            }
            add_bytes(&mut zw, &format!("{world}/playerdata/{u}.dat"), &nbt::write_gz(b"", p))?;
        }
        if include_mods {
            let mods = source.game_dir.join("mods");
            if mods.is_dir() && !mod_names.is_empty() {
                progress("Colocando os mods do pack no arquivo…".into());
                zw.add_directory("mods do pack/", zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
                add_tree(&mut zw, &mods, "mods do pack", &[], &mut count)?;
            }
        }
        let guide = guide_text(&world, &level_name, &mc_version, loader.as_deref(), &mod_names, include_mods && !mod_names.is_empty(), separated, owner_name.as_deref());
        // UTF-8 mark first, so every Notepad shows the accents right.
        add_bytes(&mut zw, "COMO USAR - LEIA PRIMEIRO.txt", format!("\u{feff}{}", guide.replace('\n', "\r\n")).as_bytes())?;
        zw.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Could not make the file: {e}"));
    }
    std::fs::rename(&part, &zip_path).map_err(|e| format!("Could not finish the file: {e}"))?;
    let zip_size = std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
    Ok(json!({
        "success": true,
        "file": zip_path.to_string_lossy(),
        "folder": dir.to_string_lossy(),
        "sizeMb": (zip_size as f64 / 1048576.0 * 10.0).round() / 10.0,
        "world": world,
        "minecraftVersion": mc_version,
        "loader": loader,
        "modsIncluded": include_mods && !mod_names.is_empty(),
        "charactersSeparated": separated,
        "otherPlayersPreserved": other_players,
        "ownerName": owner_name,
        "ownerIdFrom": if separated { uuid_from } else { "" },
        "guideFile": "COMO USAR - LEIA PRIMEIRO.txt (inside the .zip)",
        "notes": [
            "The original world on this computer was not changed.",
            "In the copy, the owner's character was moved out of level.dat into the owner's own player file, so whoever hosts keeps their own character and the owner gets theirs back when joining.",
            "The friend needs the same Minecraft version and the same mods to open it."
        ],
    }))
}

fn count_other_players(playerdata_dir: &Path, owner_file: Option<&str>) -> usize {
    std::fs::read_dir(playerdata_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            lower.ends_with(".dat") && !owner_file.map(|o| o.eq_ignore_ascii_case(&name)).unwrap_or(false)
        })
        .count()
}

fn list_mod_names(game_dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = minecraft::list_files(&game_dir.join("mods").to_string_lossy(), ".jar").1.into_iter().map(|f| f.name.replace("%2B", "+").replace("%20", " ")).collect();
    v.sort();
    v
}

/// When the launcher doesn't say, mod file names usually do ("sodium-fabric-…", "…-neoforge-…").
pub fn guess_loader(mods: &[String]) -> Option<String> {
    let count = |w: &str| mods.iter().filter(|m| m.to_lowercase().contains(w)).count();
    let (neo, fabric) = (count("neoforge"), count("fabric"));
    let forge = mods.iter().filter(|m| { let l = m.to_lowercase(); l.contains("forge") && !l.contains("neoforge") }).count();
    let best = neo.max(fabric).max(forge);
    if best == 0 {
        None
    } else if best == neo {
        Some("neoforge".into())
    } else if best == fabric {
        Some("fabric".into())
    } else {
        Some("forge".into())
    }
}

#[allow(clippy::too_many_arguments)]
fn guide_text(world: &str, level_name: &str, mc: &str, loader: Option<&str>, mods: &[String], mods_included: bool, separated: bool, owner: Option<&str>) -> String {
    let loader_name = match loader {
        Some("fabric") => "Fabric",
        Some("forge") => "Forge",
        Some("neoforge") => "NeoForge",
        Some("quilt") => "Quilt",
        _ => "",
    };
    let mc_text = if mc.is_empty() { "a mesma versão do Minecraft de quem mandou".to_string() } else { format!("Minecraft {mc}") };
    let owner_text = owner.map(|o| format!("de {o}")).unwrap_or_else(|| "do dono do mundo".to_string());
    let mut t = String::new();
    t.push_str(&format!("MUNDO \"{level_name}\" — COMO USAR\n=====================================\n\n"));
    t.push_str("1) EXTRAIA O ARQUIVO\n");
    t.push_str(&format!("   Clique com o botão direito no .zip > \"Extrair tudo\". Vai aparecer a pasta \"{world}\"\n   (é a pasta que tem o arquivo level.dat dentro).\n\n"));
    t.push_str("2) COLOQUE A PASTA DO MUNDO NA PASTA \"saves\"\n");
    t.push_str(&format!("   Copie a pasta \"{world}\" inteira para dentro da pasta \"saves\" do seu Minecraft:\n\n"));
    t.push_str("   • Launcher oficial (Windows): aperte Windows + R, digite  %appdata%\\.minecraft\\saves  e aperte Enter.\n");
    t.push_str("     Se você usa uma instalação com pasta própria (por exemplo um perfil de modpack), abra o launcher >\n");
    t.push_str("     Instalações > passe o mouse na instalação > \"…\" > Editar > \"Pasta do jogo\": a pasta \"saves\" fica lá dentro.\n");
    t.push_str("   • Prism Launcher: clique com o botão direito na instância > \"Pasta\" (Folder) > entre em .minecraft > saves.\n");
    t.push_str("   • CurseForge: na instância, clique nos três pontinhos > \"Abrir pasta\" > saves.\n");
    t.push_str("   • Mac: Finder > Ir > Ir para a pasta… > ~/Library/Application Support/minecraft/saves\n");
    t.push_str("   • Linux: ~/.minecraft/saves\n");
    t.push_str("   Se a pasta \"saves\" não existir, crie uma com esse nome. Se já existir um mundo com o mesmo nome, renomeie a pasta nova.\n\n");
    t.push_str("3) USE A MESMA VERSÃO E OS MESMOS MODS\n");
    if loader_name.is_empty() {
        t.push_str(&format!("   Abra com {mc_text}.\n"));
    } else {
        t.push_str(&format!("   Abra com {mc_text} e {loader_name}, com os mesmos mods de quem mandou.\n"));
    }
    if mods_included {
        t.push_str("   Os mods vieram junto, na pasta \"mods do pack\": copie os arquivos .jar de lá para a pasta \"mods\"\n   (fica ao lado da pasta \"saves\").\n");
    }
    if !mods.is_empty() {
        t.push_str(&format!("   Mods do pack ({}):\n", mods.len()));
        for m in mods {
            t.push_str(&format!("     - {m}\n"));
        }
    }
    t.push_str("   Nunca abra o mundo numa versão MAIS ANTIGA do Minecraft: ele pode estragar.\n\n");
    t.push_str("4) JOGAR JUNTOS (quem for hospedar)\n");
    t.push_str("   • Mesma casa / mesmo Wi-Fi: abra o mundo, aperte Esc > \"Abrir para LAN\" > \"Iniciar mundo LAN\".\n");
    t.push_str("     Os amigos entram em Multijogador: o mundo aparece sozinho na lista.\n");
    t.push_str("   • Pela internet: quem hospeda instala o mod \"e4mc\" (está no Modrinth, para Fabric, Forge e NeoForge;\n");
    t.push_str("     só quem hospeda precisa dele) e faz o \"Abrir para LAN\": aparece um endereço no chat. Mande esse\n");
    t.push_str("     endereço; o amigo usa em Multijogador > Conexão direta. (O mod \"Essential\" também funciona, se todos usarem.)\n\n");
    t.push_str("5) CADA UM COM O SEU PERSONAGEM\n");
    if separated {
        t.push_str(&format!(
            "   Neste arquivo, o personagem {owner_text} foi guardado no arquivo dele (pasta playerdata), separado do mundo.\n   Por isso quem hospedar fica com o PRÓPRIO personagem (ou começa um novo no ponto de nascimento, se nunca\n   jogou neste mundo), e quando {} entrar, recebe o personagem dele de volta, com inventário e tudo.\n   Cada pessoa é reconhecida pela sua conta do Minecraft, então entre sempre com a mesma conta.\n\n",
            owner.unwrap_or("o dono")
        ));
    } else {
        t.push_str("   Todos os personagens deste mundo já estão guardados separados, um por conta (pasta playerdata).\n   Quem hospedar fica com o próprio personagem; os outros recebem o deles ao entrar.\n   Entre sempre com a mesma conta do Minecraft.\n\n");
    }
    t.push_str("6) DICA\n   Guarde o .zip como cópia de segurança. Para devolver o mundo, quem hospedou pode mandar a pasta de volta do\n   mesmo jeito (o Packpilot faz isso pela aba Portar > Mandar mundo para amigos).\n\n");
    t.push_str("Feito com o Packpilot.\n");
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn make_level_dat(level_name: &str, mc_ver: &str, player: Option<Tag>) -> Vec<u8> {
        let mut data = vec![
            (b"LevelName".to_vec(), Tag::Str(level_name.as_bytes().to_vec())),
            (b"Version".to_vec(), Tag::Compound(vec![(b"Name".to_vec(), Tag::Str(mc_ver.as_bytes().to_vec()))])),
            (b"GameType".to_vec(), Tag::Int(0)),
        ];
        if let Some(p) = player {
            data.push((b"Player".to_vec(), p));
        }
        let root = Tag::Compound(vec![(b"Data".to_vec(), Tag::Compound(data))]);
        nbt::write_gz(b"", &root)
    }

    fn fresh_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mbl-share-unit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn separates_owner_preserves_friend_and_leaves_original_untouched() {
        let root = fresh_dir("sep");
        let mc_dir = root.join("mc");
        let pack = root.join("pack");
        let world = pack.join("saves").join("Sobrevivencia");
        std::fs::create_dir_all(world.join("playerdata")).unwrap();
        std::fs::create_dir_all(world.join("advancements")).unwrap();
        std::fs::create_dir_all(pack.join("mods")).unwrap();
        std::fs::create_dir_all(&mc_dir).unwrap();

        // Owner UUID: 01020304-0506-0708-090a-0b0c0d0e0f10
        let owner_ints = vec![0x01020304_i32, 0x05060708_i32, 0x090a0b0c_i32, 0x0d0e0f10_i32];
        let owner_uuid = "01020304-0506-0708-090a-0b0c0d0e0f10";
        let friend_uuid = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

        // Launcher account maps owner UUID -> "PlayerOne"
        std::fs::write(
            mc_dir.join("launcher_accounts.json"),
            json!({
                "activeAccountLocalId": "acc1",
                "accounts": {
                    "acc1": { "minecraftProfile": { "id": "0102030405060708090a0b0c0d0e0f10", "name": "PlayerOne" } }
                }
            })
            .to_string(),
        )
        .unwrap();

        let owner_player = Tag::Compound(vec![
            (b"UUID".to_vec(), Tag::IntArray(owner_ints)),
            (b"XpLevel".to_vec(), Tag::Int(37)),
            (b"Health".to_vec(), Tag::Float(20.0)),
            (b"Pos".to_vec(), Tag::List(6, vec![Tag::Double(100.0), Tag::Double(70.0), Tag::Double(-50.0)])),
        ]);
        let orig_level = make_level_dat("Nosso Mundo", "1.21.1", Some(owner_player.clone()));
        std::fs::write(world.join("level.dat"), &orig_level).unwrap();
        std::fs::write(world.join("level.dat_old"), b"old-level-with-owner").unwrap();
        std::fs::write(world.join("session.lock"), b"lock").unwrap();
        // Stale owner playerdata + friend's playerdata
        std::fs::write(world.join("playerdata").join(format!("{owner_uuid}.dat")), b"stale-owner").unwrap();
        std::fs::write(world.join("playerdata").join(format!("{owner_uuid}.dat_old")), b"stale-owner-old").unwrap();
        let friend_bytes = nbt::write_gz(
            b"",
            &Tag::Compound(vec![(b"XpLevel".to_vec(), Tag::Int(12))]),
        );
        std::fs::write(world.join("playerdata").join(format!("{friend_uuid}.dat")), &friend_bytes).unwrap();
        std::fs::write(world.join("advancements").join(format!("{friend_uuid}.json")), b"{}").unwrap();
        std::fs::write(pack.join("mods").join("sodium-fabric-0.6.0.jar"), b"fakejar").unwrap();

        let out = root.join("out");
        let env = Env::Official { mc_dir: mc_dir.clone() };
        let res = share_world(
            &env,
            &json!({
                "source_dir": pack.to_string_lossy(),
                "world": "Sobrevivencia",
                "include_mods": true,
                "out_dir": out.to_string_lossy()
            }),
            &|_| {},
        )
        .expect("share_world ok");

        assert_eq!(res["success"], json!(true));
        assert_eq!(res["charactersSeparated"], json!(true));
        assert_eq!(res["ownerName"], json!("PlayerOne"));
        assert_eq!(res["otherPlayersPreserved"], json!(1));
        assert_eq!(res["loader"], json!("fabric"));
        assert_eq!(res["modsIncluded"], json!(true));

        // Original world is byte-for-byte untouched
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), orig_level);
        assert!(world.join("session.lock").exists());
        assert!(world.join("level.dat_old").exists());
        assert_eq!(std::fs::read(world.join("playerdata").join(format!("{owner_uuid}.dat"))).unwrap(), b"stale-owner");

        // Inspect the generated .zip
        let zip_path = PathBuf::from(res["file"].as_str().unwrap());
        let mut za = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        let names: Vec<String> = (0..za.len()).map(|i| za.by_index(i).unwrap().name().to_string()).collect();
        assert!(!names.iter().any(|n| n.ends_with("session.lock")));
        assert!(!names.iter().any(|n| n.ends_with("level.dat_old")));
        assert!(!names.iter().any(|n| n.ends_with(&format!("{owner_uuid}.dat_old"))));
        assert!(names.contains(&"mods do pack/sodium-fabric-0.6.0.jar".to_string()));
        assert!(names.contains(&format!("Sobrevivencia/advancements/{friend_uuid}.json")));

        // level.dat inside zip must NOT have Data.Player, but keeps LevelName and Version
        let mut buf = vec![];
        za.by_name("Sobrevivencia/level.dat").unwrap().read_to_end(&mut buf).unwrap();
        let (_, z_root) = nbt::read(&buf).unwrap();
        let z_data = z_root.get("Data").unwrap();
        assert!(z_data.get("Player").is_none());
        assert_eq!(z_data.get("LevelName").and_then(|t| t.as_str()).as_deref(), Some("Nosso Mundo"));
        assert_eq!(z_data.get("Version").and_then(|v| v.get("Name")).and_then(|t| t.as_str()).as_deref(), Some("1.21.1"));

        // Owner's character is in playerdata/<owner_uuid>.dat with exact XP & Pos
        buf.clear();
        za.by_name(&format!("Sobrevivencia/playerdata/{owner_uuid}.dat")).unwrap().read_to_end(&mut buf).unwrap();
        let (p_name, p_root) = nbt::read(&buf).unwrap();
        assert!(p_name.is_empty());
        assert_eq!(p_root, owner_player);

        // Friend's character is preserved byte-for-byte
        buf.clear();
        za.by_name(&format!("Sobrevivencia/playerdata/{friend_uuid}.dat")).unwrap().read_to_end(&mut buf).unwrap();
        assert_eq!(buf, friend_bytes);

        // Guide exists, has UTF-8 BOM and all required sections
        buf.clear();
        za.by_name("COMO USAR - LEIA PRIMEIRO.txt").unwrap().read_to_end(&mut buf).unwrap();
        let guide = String::from_utf8(buf).unwrap();
        assert!(guide.starts_with('\u{feff}'));
        assert!(guide.contains("Nosso Mundo"));
        assert!(guide.contains("Minecraft 1.21.1"));
        assert!(guide.contains("Fabric"));
        assert!(guide.contains("sodium-fabric-0.6.0.jar"));
        assert!(guide.contains("saves"));
        assert!(guide.contains("PlayerOne"));
        assert!(guide.contains("e4mc"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn works_for_vanilla_world_without_mods_or_playerdata_and_legacy_uuid() {
        let root = fresh_dir("vanilla");
        let mc_dir = root.join("mc");
        let world = mc_dir.join("saves").join("VanillaMundo");
        std::fs::create_dir_all(&world).unwrap();

        // Legacy UUIDMost / UUIDLeast (MC <= 1.15.2)
        let player = Tag::Compound(vec![
            (b"UUIDMost".to_vec(), Tag::Long(0x1122334455667788)),
            (b"UUIDLeast".to_vec(), Tag::Long(0x090a0b0c0d0e0f10)),
            (b"XpLevel".to_vec(), Tag::Int(5)),
        ]);
        std::fs::write(world.join("level.dat"), make_level_dat("Vanilla", "1.12.2", Some(player.clone()))).unwrap();

        let out = root.join("out");
        let env = Env::Official { mc_dir: mc_dir.clone() };
        let res = share_world(
            &env,
            &json!({
                "source_dir": mc_dir.to_string_lossy(),
                "world": "VanillaMundo",
                "include_mods": true,
                "out_dir": out.to_string_lossy()
            }),
            &|_| {},
        )
        .expect("vanilla share_world ok");

        assert_eq!(res["charactersSeparated"], json!(true));
        assert_eq!(res["modsIncluded"], json!(false));

        let zip_path = PathBuf::from(res["file"].as_str().unwrap());
        let mut za = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        assert!(za.by_name("VanillaMundo/playerdata/").is_ok());
        let mut buf = vec![];
        za.by_name("VanillaMundo/playerdata/11223344-5566-7788-090a-0b0c0d0e0f10.dat").unwrap().read_to_end(&mut buf).unwrap();
        let (_, p_root) = nbt::read(&buf).unwrap();
        assert_eq!(p_root, player);

        let _ = std::fs::remove_dir_all(&root);
    }
}
