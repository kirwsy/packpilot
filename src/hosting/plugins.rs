use super::backups::{basename, err, plain};
use super::*;
use crate::security;
use sha2::{Digest, Sha256, Sha512};
use std::fs;

const HANGAR: &str = "https://hangar.papermc.io/api/v1/projects";
pub fn supported(loader: &str) -> bool {
    matches!(loader, "paper" | "purpur")
}
fn get(url: &str) -> Result<Value, String> {
    http::agent(25)
        .get(url)
        .set(
            "User-Agent",
            concat!(
                "Packpilot/",
                env!("CARGO_PKG_VERSION"),
                " (https://github.com/kirwsy/packpilot)"
            ),
        )
        .call()
        .map_err(|e| format!("Não consegui consultar o catálogo: {e}"))?
        .into_json()
        .map_err(err)
}
fn paper(data: &Value, mc: &str) -> Option<(String, String)> {
    if let Some(rows) = data.as_array() {
        let build = rows
            .iter()
            .max_by_key(|v| (v["channel"] == "STABLE", v["id"].as_u64()))?;
        let file = &build["downloads"]["server:default"];
        return Some((
            file["url"].as_str()?.into(),
            file["checksums"]["sha256"].as_str()?.into(),
        ));
    }
    let b = data["builds"]
        .as_array()?
        .iter()
        .max_by_key(|v| v["build"].as_u64())?;
    let file = &b["downloads"]["application"];
    Some((
        format!(
            "https://api.papermc.io/v2/projects/paper/versions/{mc}/builds/{}/downloads/{}",
            b["build"].as_u64()?,
            file["name"].as_str()?
        ),
        file["sha256"].as_str()?.into(),
    ))
}
fn purpur(mc: &str) -> String {
    format!("https://api.purpurmc.org/v2/purpur/{mc}/latest/download")
}
fn verified(url: &str, path: &Path, hash: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Endereço de download inválido.".into());
    }
    http::download_to(url, path)?;
    let data = fs::read(path).map_err(err)?;
    let actual = match hash.len() {
        128 => format!("{:x}", Sha512::digest(&data)),
        64 => format!("{:x}", Sha256::digest(&data)),
        _ => return Err("O catálogo não informou um hash válido.".into()),
    };
    if !actual.eq_ignore_ascii_case(hash) {
        return Err("O arquivo baixado não corresponde ao hash publicado.".into());
    }
    Ok(())
}
pub fn runtime(dir: &Path, loader: &str, mc: &str) -> Result<(), String> {
    let mc = http::url_encode(mc);
    let tmp = tempfile::tempdir_in(dir).map_err(err)?;
    let dst = tmp.path().join("server.jar");
    if loader == "paper" {
        let data = get(&format!(
            "https://fill.papermc.io/v3/projects/paper/versions/{mc}/builds"
        ))
        .or_else(|_| {
            get(&format!(
                "https://api.papermc.io/v2/projects/paper/versions/{mc}/builds"
            ))
        })?;
        let (url, hash) =
            paper(&data, &mc).ok_or("Não encontrei uma versão do Paper para esse Minecraft.")?;
        verified(&url, &dst, &hash)?;
    } else {
        http::download_to(&purpur(&mc), &dst)?;
    }
    zip::ZipArchive::new(fs::File::open(&dst).map_err(err)?)
        .map_err(|_| "O download não é um JAR válido.")?;
    fs::rename(dst, dir.join("server.jar")).map_err(err)
}
fn root(c: &ServerCfg) -> Result<PathBuf, String> {
    if !supported(&c.loader) {
        return Err("Escolha um servidor Paper ou Purpur.".into());
    }
    let path = c.dir.join("plugins");
    if !plain(&path)? {
        fs::create_dir(&path).map_err(err)?;
    }
    Ok(path)
}
fn valid(n: &str) -> bool {
    basename(n) && (n.ends_with(".jar") || n.ends_with(".jar.disabled"))
}
pub fn list(c: &ServerCfg) -> Result<Vec<String>, String> {
    let mut files = vec![];
    for e in fs::read_dir(root(c)?).map_err(err)? {
        let e = e.map_err(err)?;
        let n = e.file_name().to_string_lossy().into_owned();
        if valid(&n) && plain(&e.path())? && e.path().is_file() {
            files.push(n)
        }
    }
    files.sort();
    Ok(files)
}
pub fn change(c: &ServerCfg, n: &str, remove: bool) -> Result<String, String> {
    let h = handle(&c.dir);
    let _lock = h.maintenance.lock().unwrap();
    let dir = root(c)?;
    let from = dir.join(n);
    if !valid(n) || !plain(&from)? || !from.is_file() {
        return Err("Plugin inválido.".into());
    }
    if remove {
        fs::remove_file(from).map_err(err)?;
    } else {
        let dest = dir.join(
            n.strip_suffix(".disabled")
                .map(String::from)
                .unwrap_or_else(|| format!("{n}.disabled")),
        );
        if plain(&dest)? {
            return Err("Já existe um plugin com esse nome.".into());
        }
        fs::rename(from, dest).map_err(err)?;
    }
    Ok("Alteração salva. Reinicie o servidor para aplicar.".into())
}
#[derive(Clone, Serialize)]
pub struct Choice {
    pub source: String,
    pub project: String,
    pub title: String,
    pub version: String,
    pub label: String,
    #[serde(skip)]
    url: String,
    #[serde(skip)]
    hash: String,
    pub file: String,
}
pub(super) fn versions(c: &ServerCfg, source: &str, id: &str, title: &str) -> Result<Vec<Choice>, String> {
    if !basename(id) {
        return Err("Identificador de plugin inválido.".into());
    }
    let slug = http::url_encode(id);
    let mut out = vec![];
    let hangar = source == "Hangar";
    let rows = if hangar {
        get(&format!("{HANGAR}/{slug}/versions?limit=25"))?["result"].take()
    } else {
        let games = http::url_encode(&json!([c.mc_version]).to_string());
        let loaders = http::url_encode(if c.loader == "purpur" {
            r#"["paper","purpur"]"#
        } else {
            r#"["paper"]"#
        });
        get(&format!(
            "{}/project/{slug}/version?game_versions={games}&loaders={loaders}",
            modrinth::API
        ))?
    };
    for v in rows
        .as_array()
        .ok_or("O catálogo devolveu um formato inesperado.")?
    {
        let (version, label, file, url, hash) = if hangar {
            if !v["platformDependencies"]["PAPER"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == &c.mc_version))
            {
                continue;
            }
            let d = &v["downloads"]["PAPER"];
            (
                &v["name"],
                &v["name"],
                &d["fileInfo"]["name"],
                &d["downloadUrl"],
                &d["fileInfo"]["sha256Hash"],
            )
        } else {
            let Some(f) = v["files"]
                .as_array()
                .and_then(|fs| fs.iter().max_by_key(|f| f["primary"] == true))
            else {
                continue;
            };
            (
                &v["id"],
                &v["version_number"],
                &f["filename"],
                &f["url"],
                &f["hashes"]["sha512"],
            )
        };
        let (Some(version), Some(label), Some(file), Some(url), Some(hash)) = (
            version.as_str(),
            label.as_str(),
            file.as_str(),
            url.as_str(),
            hash.as_str(),
        ) else {
            continue;
        };
        if basename(file)
            && file.ends_with(".jar")
            && (url.starts_with("https://cdn.modrinth.com/")
                || url.starts_with("https://hangarcdn.papermc.io/"))
        {
            out.push(Choice {
                source: source.into(),
                project: id.into(),
                title: title.into(),
                version: version.into(),
                label: label.into(),
                file: file.into(),
                url: url.into(),
                hash: hash.into(),
            });
        }
    }
    Ok(out)
}
pub fn search(c: &ServerCfg, q: &str, source: &str) -> Result<Vec<Choice>, String> {
    root(c)?;
    let query = http::url_encode(q.trim());
    let hangar = source == "Hangar";
    let hits = if hangar {
        get(&format!("{HANGAR}?query={query}&limit=6&platform=PAPER"))?["result"].take()
    } else {
        let mut facets = json!([
            ["project_type:plugin"],
            ["categories:paper"],
            [format!("versions:{}", c.mc_version)]
        ]);
        if c.loader == "purpur" {
            facets[1][1] = json!("categories:purpur");
        }
        get(&format!(
            "{}/search?query={query}&limit=6&facets={}",
            modrinth::API,
            http::url_encode(&facets.to_string())
        ))?["hits"]
            .take()
    };
    let mut out = vec![];
    let mut error = None;
    for v in hits.as_array().ok_or("Não consegui ler os resultados.")? {
        let (id, title) = if hangar {
            (&v["namespace"]["slug"], &v["name"])
        } else {
            (&v["project_id"], &v["title"])
        };
        if let (Some(id), Some(title)) = (id.as_str(), title.as_str()) {
            match versions(c, source, id, title) {
                Ok(rows) => out.extend(rows.into_iter().take(3)),
                Err(e) => error = Some(e),
            }
        }
    }
    if out.is_empty() {
        return Err(error.unwrap_or_else(|| "Nenhuma versão compatível encontrada.".into()));
    }
    Ok(out)
}
pub fn install(c: &ServerCfg, v: &Choice) -> Result<String, String> {
    let dir = root(c)?;
    let tmp = tempfile::tempdir_in(&dir).map_err(err)?;
    let jar = tmp.path().join("plugin.jar");
    verified(&v.url, &jar, &v.hash)?;
    let mut z = zip::ZipArchive::new(fs::File::open(&jar).map_err(err)?)
        .map_err(|_| "O arquivo não é um plugin válido.")?;
    if z.by_name("plugin.yml").is_err() && z.by_name("paper-plugin.yml").is_err() {
        return Err("O JAR não tem descrição de plugin.".into());
    }
    drop(z);
    if security::scan_jar(&jar).level == security::RiskLevel::Critical {
        return Err("O scanner detectou risco crítico e bloqueou o plugin.".into());
    }
    let h = handle(&c.dir);
    let _lock = h.maintenance.lock().unwrap();
    let dst = dir.join(&v.file);
    if plain(&dst)? || plain(&dir.join(format!("{}.disabled", v.file)))? {
        return Err("Esse plugin já está na pasta.".into());
    }
    fs::rename(jar, dst).map_err(err)?;
    Ok(format!(
        "{} instalado. Reinicie o servidor para aplicar.",
        v.file
    ))
}
pub fn tool(args: &Value, write: bool) -> Result<Value, String> {
    let c = server_or_err(args)?;
    root(&c)?;
    let source = if args["source"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("hangar"))
    {
        "Hangar"
    } else {
        "Modrinth"
    };
    if !write {
        return Ok(json!(search(
            &c,
            args["query"].as_str().unwrap_or(""),
            source
        )?));
    }
    let id = args["project"].as_str().ok_or("Informe o projeto.")?;
    let v = versions(&c, source, id, id)?
        .into_iter()
        .find(|v| args["version"] == v.version)
        .ok_or("Versão incompatível ou indisponível.")?;
    Ok(json!({"message":install(&c,&v)?}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builds() {
        assert_eq!(paper(&json!({"builds":[{"build":8,"downloads":{"application":{"name":"x.jar","sha256":"abc"}}},{"build":2}]}),"1.21").unwrap().0,"https://api.papermc.io/v2/projects/paper/versions/1.21/builds/8/downloads/x.jar");
        assert_eq!(paper(&json!([{"id":1,"downloads":{"server:default":{"url":"x","checksums":{"sha256":"ok"}}}}]),"1").unwrap().1,"ok");
        assert!(purpur("1.21").ends_with("/purpur/1.21/latest/download"));
    }
    #[test]
    fn compose_and_toggle() {
        let t = tempfile::tempdir().unwrap();
        for loader in ["paper", "purpur"] {
            let c = ServerCfg {
                dir: t.path().into(),
                loader: loader.into(),
                ..Default::default()
            };
            assert!(compose_yaml(&c).contains(&format!("TYPE: \"{}\"", loader.to_uppercase())));
            fs::write(root(&c).unwrap().join("x.jar"), "x").unwrap();
            assert!(change(&c, "../x.jar", true).is_err());
            change(&c, "x.jar", false).unwrap();
            assert_eq!(list(&c).unwrap(), ["x.jar.disabled"]);
            change(&c, "x.jar.disabled", false).unwrap();
            change(&c, "x.jar", true).unwrap();
        }
    }
}
