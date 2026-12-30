use super::ServerCfg;
use crate::{
    export,
    packs::{self, Entry},
    port,
};
use serde_json::{json, Value};
use std::{fs, path::Path};

pub fn compare(c: &ServerCfg, root: &Path) -> Result<String, String> {
    let server = packs::inventory(&c.dir, &c.loader)?;
    let client = packs::inventory(root, &c.loader)?;
    Ok(diff(&server, &client))
}
fn diff(server: &[Entry], client: &[Entry]) -> String {
    let mut lines = Vec::new();
    let mut used = vec![false; client.len()];
    for s in server {
        let candidate = client
            .iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .min_by_key(|(_, m)| {
                if m.hash == s.hash {
                    0
                } else if m.ids.iter().any(|id| s.ids.contains(id)) {
                    1
                } else if m.name.eq_ignore_ascii_case(&s.name) {
                    2
                } else {
                    3
                }
            });
        match candidate {
            Some((i, m)) if m.hash == s.hash => used[i] = true,
            Some((i, m))
                if m.ids.iter().any(|id| s.ids.contains(id))
                    || m.name.eq_ignore_ascii_case(&s.name) =>
            {
                used[i] = true;
                lines.push(format!(
                    "Arquivo diferente · servidor {} ({}) / cliente {} ({})",
                    s.name, s.version, m.name, m.version
                ));
            }
            _ => lines.push(format!("Falta no cliente · {}", s.name)),
        }
    }
    for (i, m) in client.iter().enumerate() {
        if !used[i] && !m.client {
            lines.push(format!("Extra no cliente · {}", m.name));
        }
    }
    if lines.is_empty() {
        "Mods compatíveis. Mods exclusivos do cliente são opcionais.".into()
    } else {
        lines.join("\n")
    }
}

pub fn export_pack(c: &ServerCfg, args: &Value) -> Result<String, String> {
    if c.mc_version.is_empty() {
        return Err("Informe a versão do Minecraft.".into());
    }
    let source = port::Source {
        game_dir: c.dir.clone(),
        name: c.name.clone(),
        mc: Some(c.mc_version.clone()),
        loader: Some(c.loader.clone()),
    };
    let opts = json!({"offline_test":args["offline_test"],"out_dir":args["out_dir"]});
    let v = export::export_source(source, &opts, &|_| {}, Some(&c.loader_version))?;
    v["file"]
        .as_str()
        .map(str::to_owned)
        .ok_or("Não encontrei o pacote gerado.".into())
}
fn sensitive(text: &str) -> bool {
    let normalized = text.to_ascii_lowercase().replace(['_', '-', ' '], "");
    [
        "token",
        "secret",
        "password",
        "passwd",
        "credential",
        "apikey",
        "privatekey",
        "webhook",
        "authorization",
        "accesskey",
        "bearer",
        "rcon",
        "jdbc:",
        "discord.com/api/",
        "clientkey",
        "senha",
        "authkey",
        "connectionstring",
        "mongodb://",
        "postgres://",
        "mysql://",
        "discordapp.com/api/",
        "clientid",
        "accessid",
        "passphrase",
    ]
    .iter()
    .any(|s| normalized.contains(s))
}
pub(crate) fn private(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with('.')
        || n.contains(['\\', ':'])
        || sensitive(&n)
        || matches!(
            n.as_str(),
            "world"
                | "world_nether"
                | "world_the_end"
                | "serverconfig"
                | "logs"
                | "server.properties"
                | "ops.json"
                | "whitelist.json"
                | "usercache.json"
                | "banned-ips.json"
                | "banned-players.json"
                | "playerdata"
                | "backups"
        )
        || [
            ".log", ".pem", ".key", ".p12", ".jks", ".env", ".bak", ".db", ".sqlite", ".old",
        ]
        .iter()
        .any(|ext| n.ends_with(ext))
}
pub(crate) fn public_data(path: &Path) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let mut data = Vec::new();
    const LIMIT: u64 = 16 * 1024 * 1024;
    fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > LIMIT {
        return Ok(None);
    }
    let image = matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("png" | "jpg" | "jpeg" | "webp")
    ) && image::guess_format(&data).is_ok();
    if !image && (data.contains(&0) || std::str::from_utf8(&data).is_err()) {
        return Ok(None);
    }
    if sensitive(&String::from_utf8_lossy(&data)) {
        return Ok(None);
    }
    Ok(Some(data))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mods() {
        let item = |name: &str, hash: &str| Entry {
            name: name.into(),
            ids: vec![name.split('-').next().unwrap().into()],
            hash: hash.into(),
            ..Default::default()
        };
        let mut optional = item("visual", "z");
        optional.client = true;
        let report = diff(
            &[
                item("create-2", "a"),
                item("missing", "b"),
                item("same", "c"),
            ],
            &[item("create-1", "d"), optional, item("renamed", "c")],
        );
        assert!(
            report.contains("Arquivo diferente") && report.contains("Falta no cliente · missing")
        );
        assert!(!report.contains("visual") && !report.contains("renamed"));
    }
    #[test]
    fn archive() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let c = ServerCfg {
            dir: root.into(),
            loader: "fabric".into(),
            mc_version: "1.21.1".into(),
            loader_version: "0.16.9".into(),
            ..Default::default()
        };
        for name in [
            "mods/test.jar",
            "config/x.toml",
            "defaultconfigs/x.json",
            "kubejs/server_scripts/main.js",
            "world/level.dat",
            "server.properties",
            "whitelist.json",
            "ops.json",
            "logs/latest.log",
            "config/ftbquests/secret.txt",
            "config/db.toml",
            "config/.env",
            "config/server.properties",
            "resourcepacks/no.zip",
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                path,
                if name == "config/db.toml" {
                    "api_key = 'hidden'"
                } else {
                    "ok"
                },
            )
            .unwrap();
        }
        let file = export_pack(&c, &json!({"offline_test":true,"out_dir":root})).unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(file).unwrap()).unwrap();
        assert_eq!(zip.len(), 5);
        for name in [
            "mods/test.jar",
            "config/x.toml",
            "defaultconfigs/x.json",
            "kubejs/server_scripts/main.js",
        ] {
            assert!(zip.by_name(&format!("overrides/{name}")).is_ok());
        }
        let manifest: Value =
            serde_json::from_reader(zip.by_name("modrinth.index.json").unwrap()).unwrap();
        assert_eq!(manifest["dependencies"]["fabric-loader"], "0.16.9");
    }
}
