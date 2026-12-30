//! Local, opt-in diagnostics. Never walk a pack or the app data tree recursively.
use crate::{
    minecraft::Profile,
    storage::{self, Settings},
};
use regex::Regex;
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::LazyLock,
};
use zip::{write::SimpleFileOptions, ZipWriter};

const REDACTED: &str = "[REDACTED]";
pub fn sanitize_text(input: &str) -> String {
    static HOME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:[a-z]:[\\/]+users[\\/]+|/(?:home|users)/)[^\\/\r\n"']+"#).unwrap()
    });
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?ix)
        (?:api[\s_-]?key|authorization|x-auth|auth[\s_-]?key|session[\s_-]?key|chave\s+de\s+api|senha|client[\s_-]?secret|set-cookie|cookie|password|passwd|secret|token|sessionid|bearer|credentials?|private[_-]?key|chat\b|mensagem\b|whispers?\b|<[^>\r\n]+>\s|(?:user|assistant|system)["\x27]?\s*[:=])[^\r\n]*
        |(?:https?://|discord(?:app)?\.com/api/(?:v\d+/)?webhooks/|packpilot-vault:|dpapi:|sk-|AIza|gh[pousr]_|github_pat_|eyJ)[^\s"']+
        |[\w.+-]+@[\w.-]+
        |(?:[a-f0-9]{0,4}:){2,}[a-f0-9:.]+
        |(?:\d{1,3}\.){3}\d{1,3}
        |(?:[\w-]+\.)+[a-z][\w-]*
        |[a-z0-9_+/=-]{32,}
    "#).unwrap()
    });
    SECRET
        .replace_all(&HOME.replace_all(input, "<USER_HOME>"), REDACTED)
        .into_owned()
}

// Default deny, including future Settings fields, provider identifiers, models and endpoints.
fn preferences(s: &Settings) -> Value {
    let language = match s.language.as_str() {
        "pt-BR" => "pt-BR",
        "en" => "en",
        _ => "auto",
    };
    json!({"language":language,"dark":s.dark,"high_contrast":s.high_contrast,"ui_scale_pct":s.clamped_ui_scale_pct(),"cache_limit_mb":s.cache_limit_mb})
}
pub fn sanitize_settings(s: &Settings) -> Value {
    let mut result = preferences(s);
    for field in [
        "last_pack",
        "minecraft_dir",
        "prism_dir",
        "providers",
        "provider",
        "favorites",
        "pinned_chats",
        "mc_version",
        "loader",
        "dismissed_release",
    ] {
        result[field] = json!(REDACTED);
    }
    result["onboarding_done"] = s.onboarding_done.into();
    result["max_tokens"] = s.max_tokens.into();
    for (key, v) in [
        ("launcher", &s.launcher),
        ("play_launcher", &s.play_launcher),
    ] {
        result[key] = json!(match v.as_str() {
            "auto" | "official" | "prism" | "modrinth" | "curseforge" => v.as_str(),
            _ => REDACTED,
        });
    }
    result
}

fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
}
fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}
fn tail(path: &Path, s: &Settings) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let start = f.metadata()?.len().saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.take(256 * 1024).read_to_end(&mut buf)?;
    // Ignore the cut line: it may be missing a credential prefix.
    let bytes = if start == 0 {
        &buf[..]
    } else {
        buf.splitn(2, |b| *b == b'\n').nth(1).unwrap_or_default()
    };
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    for provider in s.providers.values() {
        if !provider.api_key.is_empty() {
            text = text.replace(&provider.api_key, REDACTED);
        }
    }
    Ok(sanitize_text(&text))
}
fn mods(dir: &Path) -> Value {
    let mut count = 0;
    let mut disabled = 0;
    let mut empty = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            if name.ends_with(".jar.disabled") {
                disabled += 1;
            }
            if name.ends_with(".jar") {
                count += 1;
                if e.metadata().is_ok_and(|m| m.len() == 0) {
                    empty += 1;
                }
            }
        }
    }
    json!({"mods":count,"disabled":disabled,"empty_jars":empty,"mods_directory":dir.is_dir()})
}

fn network(path: &Path) -> Option<Value> {
    if !regular(path) || path.metadata().ok()?.len() > 1024 * 1024 {
        return None;
    }
    let rows: Vec<Value> = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    Some(Value::Array(
        rows.iter()
            .take(10)
            .map(|row| {
                let mut out = json!({"ipv4":REDACTED,"ipv6":REDACTED,"hostname":REDACTED});
                for key in [
                    "timestamp",
                    "port",
                    "upnp",
                    "firewall",
                    "listening",
                    "reachable",
                ] {
                    if row[key].is_boolean() || row[key].is_u64() {
                        out[key] = row[key].clone();
                    }
                }
                if matches!(
                    row["verdict"].as_str(),
                    Some("cgnat" | "open" | "closed" | "unknown")
                ) {
                    out["verdict"] = row["verdict"].clone();
                }
                out
            })
            .collect(),
    ))
}

pub fn build_support_bundle_in(
    root: &Path,
    s: &Settings,
    profiles: &[Profile],
    active: Option<&Path>,
    dest: &Path,
) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(dest.parent().unwrap_or(Path::new(".")))?;
    let mut zip = ZipWriter::new(temp.as_file_mut());
    let mut add = |name: &str, body: &str| -> io::Result<()> {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )?;
        zip.write_all(body.as_bytes())
    };
    let cache = storage::cache::inspect_in(root);
    let mut launchers = std::collections::BTreeMap::new();
    let rows: Vec<_> = profiles
        .iter()
        .map(|p| {
            let id = crate::minecraft::launcher_id(p);
            *launchers.entry(id).or_insert(0usize) += 1;
            let mut row = mods(Path::new(&p.mods_dir));
            row["launcher"] = json!(id);
            row["loader"] = json!(match p.loader.as_str() {
                "vanilla" | "forge" | "neoforge" | "fabric" | "quilt" => &p.loader,
                _ => "unknown",
            });
            row["mc"] = json!(p.mc_version.as_deref().filter(|v| v.len() <= 20
                && v.bytes().all(|c| c.is_ascii_digit() || c == b'.')
                && v.matches('.').count() <= 2));
            row
        })
        .collect();
    let summary = json!({"version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "settings":preferences(s),"cache":{"bytes":cache.total_bytes,"files":cache.file_count,"icons_bytes":cache.icons_bytes,"jar_bytes":cache.jar_cache_bytes},
        "launcher_count":launchers.len(),"launchers":launchers,"profile_count":rows.len(),"profiles":rows});
    let report = serde_json::to_string_pretty(&summary)?;
    add("summary.json", &report)?;
    add(
        "summary.md",
        &format!(
            "# Packpilot v{} · {} / {}\n\n~~~json\n{report}\n~~~\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    )?;
    add("settings_redacted.json", &sanitize_settings(s).to_string())?;
    let logs = root.join("logs");
    if directory(&logs) {
        for (n, e) in fs::read_dir(logs)?.flatten().enumerate() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !regular(&path)
                || !name.ends_with(".log")
                || [
                    "cookie",
                    "credential",
                    "chat",
                    "token",
                    "secret",
                    "auth",
                    "password",
                    "key",
                    "session",
                    "attach",
                ]
                .iter()
                .any(|k| name.contains(k))
            {
                continue;
            }
            let archive_name = if name == "rede.log" {
                "logs/rede.log".to_string()
            } else {
                format!("logs/app-{n}.log")
            };
            add(&archive_name, &tail(&path, s)?)?;
        }
    }
    if let Some(history) = network(&root.join("net_history.json")) {
        add("net_history_redacted.json", &history.to_string())?;
    }
    if let Some(dir) = active.filter(|d| directory(d)) {
        let mut health = mods(&dir.join("mods"));
        let logs = dir.join("logs");
        let latest = logs.join("latest.log");
        if directory(&logs) && regular(&latest) {
            health["latest_log"] = json!(tail(&latest, s)?);
        }
        let crashes = dir.join("crash-reports");
        if directory(&crashes) {
            if let Some(file) = fs::read_dir(crashes)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    regular(p)
                        && p.extension().is_some_and(|ext| ext == "txt")
                        && p.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("crash-")
                })
                .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
            {
                health["crash_log"] = json!(tail(&file, s)?);
            }
        }
        add("active_pack_summary.json", &health.to_string())?;
    }
    zip.finish()?;
    temp.persist(dest)?;
    Ok(())
}

pub fn export_support_bundle(
    s: &Settings,
    profiles: &[Profile],
    active: Option<&Path>,
    dest: &Path,
) -> io::Result<()> {
    build_support_bundle_in(&storage::data_dir(), s, profiles, active, dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters() {
        for raw in [
            r"C:\Users\PRIVATE\dir",
            r"C:\\Users\\PRIVATE\\dir",
            "/Users/PRIVATE/foo",
            "/home/PRIVATE/foo",
            "sk-PRIVATE",
            "sk-ant-PRIVATE",
            "AIzaPRIVATE",
            "ghp_PRIVATE",
            "github_pat_PRIVATE",
            "Bearer PRIVATE",
            "eyJPRIVATE.payload.signature",
            "packpilot-vault:PRIVATE",
            "dpapi:PRIVATE",
            "https://discord.com/api/webhooks/123/PRIVATE",
            "Cookie: id=PRIVATE",
            "--accessToken PRIVATE",
            "api_key=PRIVATE",
            "API key: PRIVATE",
            "Chave de API: PRIVATE",
            "Authorization: Basic PRIVATE",
            "session key=PRIVATE",
            "Cookie: a=1; b=PRIVATE",
            "sk-ant-api03-PRIVATE",
            "[CHAT] <player> PRIVATE",
            "PRIVATE.example.org",
        ] {
            assert!(!sanitize_text(raw).contains("PRIVATE"), "{raw}");
        }
        for ip in ["8.8.8.8", "2606:4700:4700::1111", "::1", "2001:db8::"] {
            assert_eq!(sanitize_text(ip), REDACTED);
        }
    }
    #[test]
    fn truncated_log_discards_partial_secret() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("app.log");
        let content = format!(
            "Authorization: Bearer {}\nrecent error\n",
            "x".repeat(300 * 1024)
        );
        fs::write(&path, content).unwrap();
        assert_eq!(tail(&path, &Settings::default()).unwrap(), "recent error\n");
    }

    #[test]
    fn inspect_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut s = Settings::default();
        s.current_mut().api_key = "PRIVATE".into();
        s.last_pack = "/home/PRIVATE".into();
        for dir in [
            "logs",
            "chats",
            "attachments",
            "pack/logs",
            "pack/saves",
            "pack/mods",
            "pack/crash-reports",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for f in [
            "chats/1.json",
            "attachments/image.png",
            "pack/saves/level.dat",
            "logs/credentials.log",
            "logs/chat.log",
            "logs/cookies.log",
            "logs/tokens.log",
        ] {
            fs::write(root.join(f), "CONVERSATION").unwrap();
        }
        for f in [
            "logs/rede.log",
            "pack/logs/latest.log",
            "pack/crash-reports/crash-1.txt",
        ] {
            fs::write(
                root.join(f),
                "error PRIVATE 8.8.8.8 ghp_PRIVATE\n[CHAT] CONVERSATION",
            )
            .unwrap();
        }
        fs::write(
            root.join("net_history.json"),
            r#"[{"hostname":"PRIVATE","ipv4":"8.8.8.8","ipv6":"2001:db8::1","port":25565}]"#,
        )
        .unwrap();
        fs::write(root.join("pack/mods/PRIVATE.jar"), b"").unwrap();
        let dest = root.join("bundle.zip");
        build_support_bundle_in(root, &s, &[], Some(&root.join("pack")), &dest).unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(dest).unwrap()).unwrap();
        assert_eq!(zip.len(), 6);
        for name in [
            "summary.json",
            "summary.md",
            "logs/rede.log",
            "active_pack_summary.json",
            "settings_redacted.json",
            "net_history_redacted.json",
        ] {
            let mut data = String::new();
            zip.by_name(name)
                .unwrap()
                .read_to_string(&mut data)
                .unwrap();
            for secret in ["PRIVATE", "CONVERSATION", "8.8.8.8", "2001:db8"] {
                assert!(!data.contains(secret), "{name}");
            }
            if name.ends_with(".json") {
                serde_json::from_str::<Value>(&data).unwrap();
            }
            if name == "active_pack_summary.json" {
                let value: Value = serde_json::from_str(&data).unwrap();
                assert_eq!(value["mods"], 1);
                assert_eq!(value["empty_jars"], 1);
                assert!(value["crash_log"].is_string() && value["latest_log"].is_string());
            }
            if name == "logs/rede.log" {
                assert!(data.contains("error"));
            }
        }
    }
}
