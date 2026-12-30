use super::*;
use crate::packs;

fn events(notes: &packs::Notes, reversible: bool) -> Vec<Value> {
    notes.events.iter().enumerate().filter(|(_,c)|!reversible || (!c.snapshot.is_empty() && !c.new.is_empty() && !c.hash.is_empty()))
        .take(24).map(|(index,c)|json!({"event_index":index,"title":c.title,"at":c.at,"file":c.new,"reversible":!c.snapshot.is_empty() && !c.hash.is_empty()})).collect()
}

fn pins(args: &Value, key: &str) -> Result<Vec<String>, String> {
    let mut names = vec![];
    if let Some(value) = args.get(key) {
        for item in value.as_array().ok_or("Informe uma lista de mods.")? {
            let name = item
                .as_str()
                .filter(|s| {
                    minecraft::safe_basename(s)
                        && !s.contains(':')
                        && s.to_lowercase().ends_with(".jar")
                })
                .ok_or("Use apenas o nome do arquivo .jar.")?;
            names.push(name.into());
        }
    }
    Ok(names)
}

pub(super) fn call(name: &str, args: &Value, ctx: &ToolCtx) -> Result<Value, String> {
    use crate::{datapacks,storage::profile};
    match name {
        "read_player_memory"=>return profile::tool(None),
        "update_player_memory"=>return profile::tool(Some(args)),
        _=>{}
    }
    let dir = need_dir(args, "game_dir")?;
    let root = Path::new(&dir);
    if !minecraft::is_game_folder(&ctx.env(), root) {
        return Err("Escolha uma pasta de jogo válida.".into());
    }
    match name {
        "list_datapacks"=>Ok(json!({"success":true,"datapacks":datapacks::list(root)})),
        "install_datapack"=>datapacks::install(root,arg(args,"version_id"),arg(args,"world"),arg(args,"global")),
        "list_kubejs_scripts"=>match arg(args,"path"){
            ""=>Ok(json!({"success":true,"scripts":datapacks::scripts(root)})),
            path=>Ok(json!({"success":true,"content":datapacks::read(root,path)?})),
        },
        "write_kubejs_script"=>datapacks::write(root,arg(args,"path"),args["content"].as_str().ok_or("Falta o conteúdo do script.")?),
        "read_pack_memory" => {
            let n = packs::load(root)?;
            Ok(
                json!({"success":true,"goal":n.goal,"preferences":n.preferences,"fixes":n.fixes,"pins":n.pins,"last_working":n.good,"loader":n.loader,"events":events(&n,false)}),
            )
        }
        "update_pack_memory" => {
            let add = pins(args, "pin_mods")?;
            let remove = pins(args, "unpin_mods")?;
            packs::change(root, |n| {
                for (key, field) in [
                    ("goal", &mut n.goal),
                    ("preferences", &mut n.preferences),
                    ("fixes", &mut n.fixes),
                ] {
                    if let Some(v) = args[key].as_str() {
                        *field = v.into();
                    }
                }
                n.pins.extend(add);
                for file in remove {
                    n.pins.remove(&file);
                }
            })?;
            Ok(json!({"success":true}))
        }
        "run_pack_diagnosis" => {
            let log = match arg(args, "log_path") {
                "" => None,
                path => {
                    let file = root.join(path).canonicalize().map_err(|e| e.to_string())?;
                    let base = root.canonicalize().map_err(|e| e.to_string())?;
                    if !file.is_file()
                        || !(file.starts_with(base.join("logs"))
                            || file.starts_with(base.join("crash-reports")))
                        || !matches!(
                            file.extension().and_then(|v| v.to_str()),
                            Some("log" | "txt")
                        )
                    {
                        return Err("Escolha um log em logs ou crash-reports deste modpack.".into());
                    }
                    Some(file)
                }
            };
            let n = packs::load(root)?;
            let d = packs::diagnose(
                root,
                args["loader"].as_str().unwrap_or(&n.loader),
                log.as_deref(),
            )?;
            let hints = d
                .hints
                .iter()
                .take(5)
                .map(|h| json!({"cause":h.cause,"suggestion":h.suggestion}))
                .collect::<Vec<_>>();
            let short = |v: Vec<String>| {
                v.into_iter()
                    .take(8)
                    .map(|s| s.chars().take(180).collect::<String>())
                    .collect::<Vec<_>>()
            };
            Ok(
                json!({"success":true,"issues":short(d.health.issues),"warnings":short(d.health.warnings),"hints":hints,"changes":short(d.changes),"suspects":short(d.suspects),"errors":short(d.errors)}),
            )
        }
        "undo_pack_change" => {
            let n = packs::load(root)?;
            let title = arg(args, "title");
            if !changes_pack(name, args) {
                return Ok(json!({"success":true,"events":events(&n,true)}));
            }
            let change = if let Some(i) = args["event_index"].as_u64() {
                n.events
                    .get(i as usize)
                    .filter(|c| title.is_empty() || c.title == title)
            } else {
                let mut matches = n
                    .events
                    .iter()
                    .filter(|c| c.title == title && !c.snapshot.is_empty());
                let first = matches.next();
                if matches.next().is_some() {
                    return Err("Há várias alterações com esse título. Informe o índice.".into());
                }
                first
            }
            .ok_or("Alteração não encontrada. Consulte o histórico atualizado.")?;
            Ok(json!({"success":true,"message":packs::undo(root,change)?}))
        }
        "apply_graphics_preset" => {
            let preset = match arg(args, "preset") {
                "fps" => 0,
                "equilibrio" => 1,
                "qualidade" => 2,
                _ => return Err("Perfil gráfico inválido.".into()),
            };
            Ok(json!({"success":true,"message":packs::tune(root,preset)?}))
        }
        _ => unreachable!(),
    }
}

#[test]
fn pack_tools_round_trip() {
    let root = std::env::temp_dir().join(format!(
        "pp-ai-pack-{}-{}",
        std::process::id(),
        crate::storage::now_secs()
    ));
    std::fs::create_dir_all(root.join("mods")).unwrap();
    let options = root.join("options.txt");
    std::fs::write(&options, "renderDistance:16\n").unwrap();
    let run = |name: &str, mut args: Value| {
        args["game_dir"] = json!(root);
        super::call(name, &args, &ToolCtx::default(), &|_| {}).unwrap()
    };
    run(
        "update_pack_memory",
        json!({"goal":"leve","pin_mods":["a.jar"]}),
    );
    let n = run("read_pack_memory", json!({}));
    assert_eq!(n["goal"], "leve");
    assert_eq!(n["pins"][0], "a.jar");
    run("update_pack_memory", json!({"unpin_mods":["a.jar"]}));
    assert_eq!(run("read_pack_memory", json!({}))["pins"], json!([]));
    assert!(run("run_pack_diagnosis", json!({"loader":"fabric"}))["issues"].is_array());
    run("apply_graphics_preset", json!({"preset":"fps"}));
    assert_ne!(
        std::fs::read_to_string(&options).unwrap(),
        "renderDistance:16\n"
    );
    let list = run("undo_pack_change", json!({"list_only":true}));
    assert_eq!(list["events"][0]["event_index"], 0);
    run("undo_pack_change", json!({"event_index":0}));
    assert_eq!(
        std::fs::read_to_string(options).unwrap(),
        "renderDistance:16\n"
    );
    std::fs::remove_dir_all(root).unwrap();
}
