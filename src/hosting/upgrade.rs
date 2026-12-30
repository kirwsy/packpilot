use super::backups::{self, err, plain};
use super::*;
use std::fs;
use tempfile::{tempdir_in, TempDir};

const DIRS: [&str; 6] = [
    "mods",
    "config",
    "defaultconfigs",
    "kubejs",
    "scripts",
    "server-overrides",
];
pub struct Preview {
    stage: TempDir,
    original: Vec<u8>,
    before: BTreeMap<String, (String, String)>,
    names: Vec<String>,
    pub summary: String,
}
fn copy(src: &Path, to: &Path) -> Result<(), String> {
    if !plain(src)? {
        return Ok(());
    }
    if src.is_dir() {
        fs::create_dir_all(to).map_err(err)?;
        for e in fs::read_dir(src).map_err(err)? {
            let e = e.map_err(err)?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
    } else if src.is_file() {
        fs::copy(src, to).map_err(err)?;
    }
    Ok(())
}
fn jars(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mods = dir.join("mods");
    if !plain(&mods)? {
        return Ok(vec![]);
    }
    let mut paths = vec![];
    for e in fs::read_dir(mods).map_err(err)? {
        let p = e.map_err(err)?.path();
        if plain(&p)? && p.is_file() && p.extension().is_some_and(|s| s.eq_ignore_ascii_case("jar"))
        {
            paths.push(p);
        }
    }
    paths.sort();
    Ok(paths)
}
fn inventory(dir: &Path) -> Result<BTreeMap<String, (String, String)>, String> {
    let mut map = BTreeMap::new();
    for p in jars(dir)? {
        let n = p.file_name().unwrap().to_string_lossy().into_owned();
        let mut id = crate::health::read_jar_meta(&p)
            .and_then(|m| m.mod_ids.into_iter().next())
            .unwrap_or_else(|| n.clone());
        if map.contains_key(&id) {
            id = n.clone();
        }
        let hash = sha1_smol::Sha1::from(fs::read(&p).map_err(err)?)
            .digest()
            .to_string();
        map.insert(id, (n, hash));
    }
    Ok(map)
}
fn metadata(
    c: &ServerCfg,
    next: &ServerCfg,
    stage: &Path,
    original: &[u8],
    names: &mut Vec<String>,
) -> Result<(), String> {
    if (&c.loader, &c.mc_version, &c.loader_version)
        == (&next.loader, &next.mc_version, &next.loader_version)
    {
        return Ok(());
    }
    if [&next.loader, &next.mc_version, &next.loader_version]
        .iter()
        .any(|v| {
            !v.chars()
                .all(|x| x.is_ascii_alphanumeric() || ".-+_".contains(x))
        })
        || !matches!(next.loader.as_str(), "fabric" | "forge" | "neoforge")
    {
        return Err("Versão ou tipo de servidor incompatível.".into());
    }
    let mut cfg: Value = serde_json::from_slice(original).map_err(err)?;
    cfg["loader"] = json!(next.loader);
    cfg["loaderVersion"] = json!(next.loader_version);
    cfg["mcVersion"] = json!(next.mc_version);
    fs::write(
        stage.join(CFG_FILE),
        serde_json::to_vec_pretty(&cfg).map_err(err)?,
    )
    .map_err(err)?;
    names.push(CFG_FILE.into());
    if c.is_docker() {
        fs::write(stage.join("docker-compose.yml"), compose_yaml(next)).map_err(err)?;
        names.push("docker-compose.yml".into());
    } else {
        let (jar, _) = server::write_runtime(
            stage,
            "Minecraft",
            &next.mc_version,
            &next.loader,
            c.ram_gb,
            true,
            true,
            &|_| {},
        )?;
        let jar = jar.ok_or("Não consegui baixar o novo executável do servidor.")?;
        if !next.loader_version.is_empty() {
            let url = if next.loader == "fabric" {
                let iv = minecraft::latest_fabric_installer()?;
                format!(
                    "{}/versions/loader/{}/{}/{iv}/server/jar",
                    minecraft::FABRIC_META,
                    next.mc_version,
                    next.loader_version
                )
            } else {
                minecraft::loader_installer_url(
                    &next.loader,
                    &next.mc_version,
                    &next.loader_version,
                )?
            };
            http::download_to(&url, &stage.join(&jar))?;
        }
        for old in [find_server_jar(&c.dir), find_installer(&c.dir)]
            .into_iter()
            .flatten()
        {
            if old != jar {
                names.push(old)
            }
        }
        names.push(jar);
        names.extend(
            [
                "libraries",
                ".fabric",
                "iniciar-servidor.bat",
                "iniciar-servidor.sh",
            ]
            .map(String::from),
        );
    }
    Ok(())
}
pub fn preview_server_upgrade(
    c: &ServerCfg,
    env: &minecraft::Env,
    src: &Path,
) -> Result<Preview, String> {
    backups::offline(c)?;
    let original = fs::read(c.dir.join(CFG_FILE)).map_err(err)?;
    let stage = tempdir_in(&c.dir).map_err(err)?;
    let dest = stage.path();
    let mut next = c.clone();
    let mut skip = vec![];
    let incoming = tempdir_in(&c.dir).map_err(err)?;
    let base = if src.is_dir() {
        let source = crate::port::resolve_source_flex(env, &src.to_string_lossy(), true)
            .map_err(|_| "Selecione a pasta do modpack que contém mods/.")?;
        if c.dir
            .canonicalize()
            .map_err(err)?
            .starts_with(source.game_dir.canonicalize().map_err(err)?)
        {
            return Err("Escolha a pasta do cliente.".into());
        }
        next.mc_version = source.mc.unwrap_or_else(|| c.mc_version.clone());
        next.loader = source.loader.unwrap_or_else(|| c.loader.clone());
        if next.mc_version != c.mc_version || next.loader != c.loader {
            next.loader_version.clear();
        }
        source.game_dir
    } else {
        let (_, mc, loader, lv, _) = modrinth::mrpack_info(src)?;
        next.mc_version = mc;
        next.loader = loader;
        next.loader_version = lv;
        let index: Value = serde_json::from_str(&modrinth::read_index(src)?).map_err(err)?;
        for f in index["files"].as_array().into_iter().flatten() {
            if f["env"]["server"] == "unsupported" {
                if let Some(n) = f["path"].as_str() {
                    skip.push(n.to_string())
                }
            }
        }
        let report = modrinth::install_mrpack_server(src, incoming.path(), &|_| {})?;
        if report["failedFiles"]
            .as_array()
            .is_none_or(|v| !v.is_empty())
        {
            return Err("Faltaram arquivos do modpack. A atualização foi cancelada.".into());
        }
        incoming.path().into()
    };
    for n in DIRS {
        copy(&base.join(n), &dest.join(n))?;
    }
    for n in &DIRS[..5] {
        copy(&base.join("server-overrides").join(n), &dest.join(n))?;
    }
    let paths = jars(dest)?;
    for p in server::client_mods(
        &paths,
        cfg!(test),
        &mut Some(next.mc_version.clone()),
        &mut Some(next.loader.clone()),
    ) {
        skip.push(p.file_name().unwrap().to_string_lossy().into_owned());
        fs::remove_file(p).map_err(err)?;
    }
    let before = inventory(&c.dir)?;
    let after = inventory(dest)?;
    let mut add = vec![];
    let mut change = vec![];
    let mut remove = vec![];
    for (id, v) in &after {
        match before.get(id) {
            None => add.push(v.0.clone()),
            Some(old) if old != v => change.push(format!("{} → {}", old.0, v.0)),
            _ => {}
        }
    }
    for (id, v) in &before {
        if !after.contains_key(id) {
            remove.push(v.0.clone())
        }
    }
    let mut names = DIRS.map(String::from).to_vec();
    metadata(c, &next, dest, &original, &mut names)?;
    let preserved = backups::worlds(&c.dir)?.join(", ");
    let mut summary=format!("Minecraft {} · {} {}\nSubstituir pastas: {}\nPreservar: {preserved}, server.properties, eula.txt, whitelist.json, ops.json, banned-*.json e packpilot-server.json (só muda a versão e o tipo, se necessário).",next.mc_version,next.loader,next.loader_version,DIRS.join(", "));
    for (label, items) in [
        ("Adicionar", add),
        ("Atualizar", change),
        ("Remover", remove),
        ("Ignorar (só no cliente)", skip),
    ] {
        summary.push_str(&format!(
            "\n\n{label} ({})  {}",
            items.len(),
            items.join(", ")
        ));
    }
    Ok(Preview {
        stage,
        original,
        before,
        names,
        summary,
    })
}
pub fn apply_server_upgrade(c: &ServerCfg, p: Preview) -> Result<String, String> {
    let h = handle(&c.dir);
    let _lock = h.maintenance.lock().unwrap();
    backups::offline(c)?;
    if p.stage.path().parent() != Some(c.dir.as_path())
        || fs::read(c.dir.join(CFG_FILE)).map_err(err)? != p.original
        || inventory(&c.dir)? != p.before
    {
        return Err("O servidor mudou. Gere uma nova prévia.".into());
    }
    let worlds = backups::worlds(&c.dir)?;
    if p.names
        .iter()
        .any(|n| worlds.iter().any(|w| n.eq_ignore_ascii_case(w)))
    {
        return Err("Uma pasta do modpack coincide com o mundo.".into());
    }
    backups::snapshot(c, "antes-de-atualizar")?;
    backups::swap(&c.dir, p.stage.path(), &p.names)?;
    Ok("Modpack atualizado. O mundo foi preservado.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mrpack_overrides_do_not_replace_admin_files() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("server");
        let c = ServerCfg {
            dir: d.clone(),
            loader: "fabric".into(),
            mc_version: "1.21.1".into(),
            loader_version: "0.16.0".into(),
            ..Default::default()
        };
        c.save().unwrap();
        fs::write(d.join("server.properties"), "level-name=Ilha").unwrap();
        let pack = t.path().join("test.mrpack");
        let mut z = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
        let index = json!({"formatVersion":1,"game":"minecraft","versionId":"1","name":"Teste","dependencies":{"minecraft":"1.21.1","fabric-loader":"0.16.0"},"files":[]}).to_string();
        for (path, text) in [
            ("modrinth.index.json", index.as_str()),
            ("overrides/config/test.txt", "base"),
            ("server-overrides/config/test.txt", "server"),
            ("server-overrides/server.properties", "level-name=outro"),
        ] {
            z.start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        drop(z.finish().unwrap());
        let env = minecraft::Env::Official {
            mc_dir: t.path().join("mc"),
        };
        let plan = preview_server_upgrade(&c, &env, &pack).unwrap();
        apply_server_upgrade(&c, plan).unwrap();
        assert_eq!(
            fs::read_to_string(d.join("server.properties")).unwrap(),
            "level-name=Ilha"
        );
        assert_eq!(
            fs::read_to_string(d.join("config/test.txt")).unwrap(),
            "server"
        );
    }
    #[test]
    fn preserve_and_filter() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("server");
        let src = t.path().join("cliente");
        let c = ServerCfg {
            dir: d.clone(),
            loader: "fabric".into(),
            mc_version: "1.21".into(),
            ..Default::default()
        };
        c.save().unwrap();
        let cfg = fs::read(d.join(CFG_FILE)).unwrap();
        fs::create_dir_all(src.join("mods")).unwrap();
        fs::create_dir(d.join("world")).unwrap();
        for n in ["world/level.dat", "ops.json", "whitelist.json", "eula.txt"] {
            fs::write(d.join(n), "original").unwrap();
        }
        for n in ["sodium", "waystones"] {
            let mut z =
                zip::ZipWriter::new(fs::File::create(src.join(format!("mods/{n}.jar"))).unwrap());
            z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(json!({"id":n,"environment":"*"}).to_string().as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        let env = minecraft::Env::Official {
            mc_dir: t.path().join("mc"),
        };
        let p = preview_server_upgrade(&c, &env, &src).unwrap();
        assert!(p.summary.contains("sodium"));
        apply_server_upgrade(&c, p).unwrap();
        assert_eq!(fs::read(d.join(CFG_FILE)).unwrap(), cfg);
        for n in ["world/level.dat", "ops.json", "whitelist.json", "eula.txt"] {
            assert_eq!(fs::read_to_string(d.join(n)).unwrap(), "original");
        }
        assert!(d.join("mods/waystones.jar").exists());
        assert!(!d.join("mods/sodium.jar").exists());
        assert!(backups::list(&c).unwrap()[0].contains("antes-de-atualizar"));
    }
}
