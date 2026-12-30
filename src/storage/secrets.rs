#[cfg(windows)]
mod dpapi;
#[cfg(windows)]
const PREFIX: &str = "dpapi:v1:";
#[cfg(target_os = "macos")]
const PREFIX: &str = "keychain:v1:";
#[cfg(all(unix, not(target_os = "macos")))]
const PREFIX: &str = "secret-service:v1:";

pub(super) fn reserved(value: &str) -> bool {
    let value = value.trim_start().as_bytes();
    ["dpapi:", "keychain:", "secret-service:"]
        .iter()
        .any(|tag| {
            value
                .get(..tag.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(tag.as_bytes()))
        })
}

const INVALID:&str="A chave está danificada ou pertence a outro cofre. Abra as configurações na conta e no sistema de origem.";

pub(super) fn decode(id: &str, value: &str) -> Result<(String, bool), String> {
    if !reserved(value) {
        return Ok((value.to_owned(), !value.is_empty()));
    }
    let token = value
        .strip_prefix(PREFIX)
        .filter(|s| !s.is_empty())
        .ok_or(INVALID)?;
    #[cfg(windows)]
    let key = {
        let _ = id;
        dpapi::unlock(token)?
    };
    #[cfg(unix)]
    let key = {
        if token != id {
            return Err(INVALID.into());
        }
        vault(id, Action::Read)?
    };
    if reserved(&key) || key.trim().is_empty() {
        return Err(INVALID.into());
    }
    Ok((key, false))
}

pub(super) fn encode(id: &str, key: &str, _unchanged: bool) -> Result<String, String> {
    if key.is_empty() {
        return Ok(String::new());
    }
    if reserved(key) {
        return Err(INVALID.into());
    }
    #[cfg(windows)]
    {
        let _ = id;
        dpapi::protect(key)
    }
    #[cfg(unix)]
    {
        if !_unchanged {
            vault(id, Action::Write(key))?;
        }
        Ok(format!("{PREFIX}{id}"))
    }
}

#[cfg(unix)]
pub(super) fn clear(id: &str) -> Result<(), String> {
    vault(id, Action::Delete).map(drop)
}

#[cfg(unix)]
enum Action<'a> {
    Read,
    Write(&'a str),
    Delete,
}

#[cfg(target_os = "macos")]
const UNAVAILABLE: &str =
    "Não consegui acessar as Chaves do macOS. Desbloqueie o chaveiro e tente de novo.";
#[cfg(all(unix, not(target_os = "macos")))]
const UNAVAILABLE:&str="Cofre indisponível. As alterações ficam só nesta sessão. Instale o secret-tool (libsecret-tools) e desbloqueie o cofre da sessão D-Bus.";

#[cfg(unix)]
fn vault(id: &str, action: Action<'_>) -> Result<String, String> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return Err(INVALID.into());
    }
    let mut input = None;
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("/usr/bin/security");
        let args = ["-s", "com.kirwsy.packpilot", "-a", id];
        match action {
            Action::Read => {
                c.args(["find-generic-password", "-w"]).args(args);
            }
            Action::Delete => {
                c.arg("delete-generic-password").args(args);
            }
            Action::Write(key) => {
                if key.chars().any(char::is_control) {
                    return Err(INVALID.into());
                }
                // Interactive mode keeps the password out of the process argument list.
                let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
                input = Some(format!(
                    "add-generic-password -U -s com.kirwsy.packpilot -a {id} -w \"{escaped}\"\n"
                ));
                c.arg("-i");
            }
        }
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("secret-tool");
        match action {
            Action::Read => {
                c.arg("lookup");
            }
            Action::Delete => {
                c.arg("clear");
            }
            Action::Write(key) => {
                input = Some(key.to_owned());
                c.args(["store", "--label=Packpilot"]);
            }
        }
        c.args(["application", "com.kirwsy.packpilot", "provider", id]);
        c
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| UNAVAILABLE)?;
    let written = if let Some(data) = input {
        child
            .stdin
            .take()
            .ok_or(UNAVAILABLE)?
            .write_all(data.as_bytes())
    } else {
        Ok(())
    };
    let out = child.wait_with_output().map_err(|_| UNAVAILABLE)?;
    if written.is_err() || !out.status.success() {
        return Err(UNAVAILABLE.into());
    }
    #[cfg(target_os = "macos")]
    if let Action::Write(key) = action {
        if vault(id, Action::Read)? != key {
            return Err(UNAVAILABLE.into());
        }
    }
    Ok(String::from_utf8(out.stdout)
        .map_err(|_| INVALID)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

#[test]
fn vault_markers_and_migration() {
    for tag in [
        "dpapi:v1:",
        "keychain:v1:",
        "secret-service:v1:",
        " DPAPI:v2:",
    ] {
        assert!(reserved(tag));
        assert!(decode("test", tag).is_err());
        assert!(decode("test", &format!("{tag}wrong-provider")).is_err());
        assert!(encode("test", tag, false).is_err());
    }
    assert!(decode("test", "legacy").unwrap().1);
    assert!(!decode("test", "").unwrap().1);
}
