use super::backups::{err, offline, plain};
use super::*;
use std::fs;
pub const LISTS: [(&str, &str, &str); 3] = [
    ("Whitelist", "whitelist.json", "whitelist remove"),
    ("Operadores (OPs)", "ops.json", "deop"),
    ("Banidos", "banned-players.json", "pardon"),
];
fn valid(n: &str) -> bool {
    (1..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn read(p: &Path) -> Result<Vec<Value>, String> {
    if !plain(p)? {
        return Ok(vec![]);
    }
    serde_json::from_slice(&fs::read(p).map_err(err)?)
        .map_err(|e| format!("Lista de jogadores inválida: {e}"))
}
pub fn names(c: &ServerCfg, file: &str) -> Result<Vec<String>, String> {
    Ok(read(&c.dir.join(file))?
        .iter()
        .filter_map(|v| v["name"].as_str().filter(|n| valid(n)).map(String::from))
        .collect())
}
pub fn action(c: &ServerCfg, cmd: &str, n: &str) -> Result<String, String> {
    let toggle = matches!(cmd, "whitelist on" | "whitelist off");
    if !toggle
        && (!valid(n)
            || !matches!(
                cmd,
                "whitelist add" | "whitelist remove" | "op" | "deop" | "kick" | "ban" | "pardon"
            ))
    {
        return Err("Use de 1 a 32 letras, números ou _ no nome do jogador.".into());
    }
    let h = handle(&c.dir);
    let _guard = h.maintenance.lock().unwrap();
    if h.is_running() {
        let line = if toggle {
            cmd.into()
        } else {
            format!("{cmd} {n}")
        };
        send_command(&c.dir, &line)?;
        return Ok("Comando enviado ao servidor.".into());
    }
    offline(c)?;
    if toggle {
        plain(&c.dir.join("server.properties"))?;
        set_properties(
            &c.dir,
            &[("white-list".into(), (cmd == "whitelist on").to_string())],
        )?;
    } else {
        let (_, file, _) = LISTS
            .into_iter()
            .find(|(_, _, s)| *s == cmd)
            .ok_or("Ligue o servidor para usar esse comando.")?;
        let p = c.dir.join(file);
        let mut entries = read(&p)?;
        let before = entries.len();
        entries.retain(|v| {
            !v["name"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(n))
        });
        if entries.len() == before {
            return Err("Jogador não encontrado.".into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(&c.dir).map_err(err)?;
        serde_json::to_writer_pretty(&mut temp, &entries).map_err(err)?;
        temp.persist(p).map_err(err)?;
    }
    Ok("Alteração salva.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_injection() {
        for n in [
            "",
            "a b",
            "a\nstop",
            "a\r",
            "/op",
            "a;stop",
            "á",
            &"a".repeat(33),
        ] {
            assert!(!valid(n))
        }
        assert!(valid("Alex_42"));
    }
    #[test]
    fn edit_lists() {
        let dir = tempfile::tempdir().unwrap();
        let c = ServerCfg {
            dir: dir.path().into(),
            ..Default::default()
        };
        for (_, file, cmd) in LISTS {
            let p = c.dir.join(file);
            fs::write(&p, r#"[{"name":"Ana"},{"name":"Bob","level":4}]"#).unwrap();
            assert_eq!(names(&c, file).unwrap(), ["Ana", "Bob"]);
            action(&c, cmd, "ana").unwrap();
            assert_eq!(read(&p).unwrap(), [json!({"name":"Bob","level":4})]);
        }
    }
}
