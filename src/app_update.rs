//! Non-blocking check for newer Packpilot releases on GitHub (`kirwsy/packpilot`).

use crate::http;

pub const REPO_RELEASES_API: &str = "https://api.github.com/repos/kirwsy/packpilot/releases/latest";
pub const REPO_RELEASES_PAGE: &str = "https://github.com/kirwsy/packpilot/releases/latest";

#[derive(Clone, Debug)]
pub struct AppReleaseInfo {
    pub current: String,
    pub latest: String,
    pub has_update: bool,
    pub release_url: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub checksums_url: Option<String>,
    pub sha256: Option<String>,
    pub notes_preview: String,
}

/// Parse `"v0.2.1"` or `"0.2.1"` into `(major, minor, patch)`.
pub fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts
        .next()
        .and_then(|x| x.parse::<u64>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|x| x.parse::<u64>().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Query GitHub's latest release for Packpilot (read-only, short timeout).
pub fn check_latest_release() -> Result<AppReleaseInfo, String> {
    fetch_release(REPO_RELEASES_API)
}

pub fn check_version(version: &str) -> Result<AppReleaseInfo, String> {
    let version = version.trim().trim_start_matches('v');
    let invalid = tr("Use uma versão como 0.8.5.", "Enter a version like 0.8.5.");
    let (a, b, c) = parse_semver(version).ok_or(invalid)?;
    if version != format!("{a}.{b}.{c}") {
        return Err(invalid.into());
    }
    let url = format!("https://api.github.com/repos/kirwsy/packpilot/releases/tags/v{version}");
    let info = fetch_release(&url)?;
    if info.latest != format!("v{version}") {
        return Err(invalid.into());
    }
    Ok(info)
}

fn fetch_release(url: &str) -> Result<AppReleaseInfo, String> {
    let v = get(url)?
        .into_json::<serde_json::Value>()
        .map_err(|e| e.to_string())?;
    release_info(&v)
}

fn release_info(v: &serde_json::Value) -> Result<AppReleaseInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = v["tag_name"].as_str().unwrap_or("").trim().to_string();
    if latest.is_empty() {
        return Err(tr(
            "Nenhuma release encontrada no GitHub.",
            "No release found on GitHub.",
        )
        .into());
    }
    let release_url = v["html_url"]
        .as_str()
        .filter(|s| Url::parse(s).is_ok_and(|u| allowed(&u)))
        .unwrap_or(REPO_RELEASES_PAGE)
        .to_string();
    let notes_preview = v["body"]
        .as_str()
        .unwrap_or("")
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    let assets = v["assets"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let (platform, suffixes): (&str, &[&str]) = if cfg!(windows) {
        ("windows", &["windows-x64.exe"])
    } else if cfg!(target_os = "macos") {
        ("macos", &["macos-universal.dmg", "macos-universal.zip"])
    } else if cfg!(target_arch = "x86_64") {
        ("linux", &["linux-x86_64.tar.gz", "linux-x86_64.deb"])
    } else {
        ("linux", &[])
    };
    let find = |name: &str| {
        assets.iter().find(|a| {
            a["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
    };
    let asset = suffixes
        .iter()
        .find_map(|suffix| find(&format!("Packpilot-{latest}-{suffix}")));
    let url = |a: &serde_json::Value| a["browser_download_url"].as_str().map(str::to_owned);
    let download_url = asset.and_then(url);
    let asset_name = asset.and_then(|a| a["name"].as_str()).map(str::to_owned);
    let sha256 = asset
        .and_then(|a| a["digest"].as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .and_then(hash);
    let checksums_url = find(&format!("SHA256SUMS-{platform}.txt")).and_then(url);
    let has_update = is_newer(&latest, &current);
    Ok(AppReleaseInfo {
        current,
        latest,
        has_update,
        release_url,
        download_url,
        asset_name,
        checksums_url,
        sha256,
        notes_preview,
    })
}

use crate::i18n::tr;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tempfile::NamedTempFile;
use url::Url;

fn hash(s: &str) -> Option<String> {
    (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_ascii_lowercase())
}

fn parse_sha256_sums(text: &str, name: &str) -> Option<String> {
    let mut found = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((digest, path)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let file = path
            .trim()
            .trim_start_matches('*')
            .rsplit(['/', '\\'])
            .next()?;
        if file.eq_ignore_ascii_case(name) {
            let value = hash(digest)?;
            if found.as_ref().is_some_and(|old| old != &value) {
                return None;
            }
            found = Some(value);
        }
    }
    found
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "objects.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
                    | "api.github.com"
            )
        )
}

fn get(raw: &str) -> Result<ureq::Response, String> {
    let agent = ureq::AgentBuilder::new()
        .user_agent(http::USER_AGENT)
        .redirects(0)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .build();
    let invalid = tr(
        "URL de atualização não permitida.",
        "Update URL not allowed.",
    );
    let mut url = Url::parse(raw).map_err(|_| invalid)?;
    for _ in 0..=5 {
        if !allowed(&url) {
            return Err(invalid.into());
        }
        let response = agent
            .get(url.as_str())
            .call()
            .map_err(|_| tr("Falha ao acessar o GitHub.", "Could not reach GitHub."))?;
        match response.status() {
            200 => return Ok(response),
            301 | 302 | 303 | 307 | 308 => {
                url = url
                    .join(response.header("Location").ok_or(invalid)?)
                    .map_err(|_| invalid)?
            }
            _ => return Err(invalid.into()),
        }
    }
    Err(invalid.into())
}

pub enum Progress {
    Download { downloaded: u64, total: Option<u64> },
    Verifying,
    Done(Result<Outcome, String>),
}
pub enum Outcome {
    #[cfg(not(target_os = "macos"))]
    Restart,
    Manual(String),
}
fn missing() -> String {
    tr(
        "SHA-256 ausente ou inválido. Atualização bloqueada.",
        "Missing or invalid SHA-256. Update blocked.",
    )
    .into()
}
fn mismatch() -> String {
    tr(
        "SHA-256 divergente. Arquivo descartado.",
        "SHA-256 mismatch. File discarded.",
    )
    .into()
}
fn io(e: std::io::Error) -> String {
    e.to_string()
}
fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err(tr("Atualização cancelada.", "Update cancelled.").into())
    } else {
        Ok(())
    }
}

// Own the temporary file so every error path removes it, including interrupted reads.
fn stage(
    mut file: NamedTempFile,
    mut reader: impl Read,
    total: Option<u64>,
    expected: Option<&str>,
    cancel: &AtomicBool,
    notify: &impl Fn(Progress),
) -> Result<NamedTempFile, String> {
    let expected = expected.and_then(hash).ok_or_else(missing)?;
    let mut buf = [0; 65536];
    let mut downloaded = 0;
    let mut last = 0;
    loop {
        check_cancel(cancel)?;
        let n = reader.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        downloaded += n as u64;
        if downloaded > 512 * 1024 * 1024 {
            return Err(tr("Pacote grande demais.", "Package too large.").into());
        }
        file.write_all(&buf[..n]).map_err(io)?;
        if downloaded - last >= 262144 || last == 0 || total == Some(downloaded) {
            notify(Progress::Download { downloaded, total });
            last = downloaded;
        }
    }
    notify(Progress::Verifying);
    file.as_file().sync_all().map_err(io)?;
    let mut digest = Sha256::new();
    let mut input = file.reopen().map_err(io)?;
    loop {
        check_cancel(cancel)?;
        let n = input.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    if downloaded == 0
        || total.is_some_and(|n| n != downloaded)
        || format!("{:x}", digest.finalize()) != expected
    {
        return Err(mismatch());
    }
    check_cancel(cancel)?;
    Ok(file)
}

pub fn install(
    info: &AppReleaseInfo,
    cancel: Arc<AtomicBool>,
    notify: impl Fn(Progress),
) -> Result<Outcome, String> {
    let name = info.asset_name.as_deref().ok_or_else(missing)?;
    let expected = if let Some(d) = &info.sha256 {
        d.clone()
    } else {
        let mut sums = String::new();
        get(info.checksums_url.as_deref().ok_or_else(missing)?)?
            .into_reader()
            .take(1024 * 1024)
            .read_to_string(&mut sums)
            .map_err(io)?;
        parse_sha256_sums(&sums, name).ok_or_else(missing)?
    };
    check_cancel(&cancel)?;
    let dir = crate::storage::data_dir().join("updates");
    std::fs::create_dir_all(&dir).map_err(io)?;
    let suffix = [".exe", ".zip", ".dmg", ".tar.gz", ".deb"]
        .into_iter()
        .find(|ext| name.to_ascii_lowercase().ends_with(ext))
        .ok_or_else(missing)?;
    let file = tempfile::Builder::new()
        .prefix("Packpilot-")
        .suffix(suffix)
        .tempfile_in(dir)
        .map_err(io)?;
    let response = get(info.download_url.as_deref().ok_or_else(missing)?)?;
    let total = response
        .header("Content-Length")
        .and_then(|s| s.parse().ok());
    let verified = stage(
        file,
        response.into_reader(),
        total,
        Some(&expected),
        &cancel,
        &notify,
    )?;
    apply(verified, &expected, &cancel)
}

fn manual(file: NamedTempFile) -> Result<Outcome, String> {
    let (_, path) = file.keep().map_err(|e| io(e.error))?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(&path)
        .spawn()
        .map_err(io)?;
    #[cfg(not(target_os = "macos"))]
    crate::minecraft::open_folder(&path.parent().unwrap().to_string_lossy());
    Ok(Outcome::Manual(format!(
        "{} {}",
        tr(
            "SHA-256 confirmado. Instale manualmente o pacote salvo em",
            "SHA-256 verified. Manually install the package saved at"
        ),
        path.display()
    )))
}

#[cfg(target_os = "macos")]
fn apply(file: NamedTempFile, _: &str, cancel: &AtomicBool) -> Result<Outcome, String> {
    check_cancel(cancel)?;
    manual(file)
}

#[cfg(windows)]
pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        if std::env::var_os("PACKPILOT_UPDATED_FROM").as_deref() == Some(old.as_os_str()) {
            let _ = std::fs::remove_file(old);
        }
    }
}

#[cfg(windows)]
fn apply(file: NamedTempFile, expected: &str, cancel: &AtomicBool) -> Result<Outcome, String> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().map_err(io)?;
    let Ok(mut sibling) = NamedTempFile::new_in(exe.parent().unwrap()) else {
        return manual(file);
    };
    std::io::copy(&mut file.reopen().map_err(io)?, &mut sibling).map_err(io)?;
    sibling.as_file().sync_all().map_err(io)?;
    let path = sibling.into_temp_path();
    check_cancel(cancel)?;
    // Paths are environment data, never interpolated into PowerShell source.
    let script = r#"
$ErrorActionPreference='Stop'
$current=$env:PP_CURRENT
$staged=$env:PP_STAGED
$old=$current+'.old'
try {
  $parent=Get-Process -Id $env:PP_PID -ErrorAction SilentlyContinue
  if ($parent) { $parent.WaitForExit() }
  if ((Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ne $env:PP_HASH) { throw 'SHA-256' }
  [IO.File]::Move($current,$old)
  try {
    [IO.File]::Move($staged,$current)
    $env:PACKPILOT_UPDATED_FROM=$old
    Start-Process -FilePath $current
  } catch {
    if ([IO.File]::Exists($current)) { [IO.File]::Move($current,$staged) }
    [IO.File]::Move($old,$current)
    throw
  }
} catch {
  if ([IO.File]::Exists($current)) { Start-Process -FilePath $current }
} finally { [IO.File]::Delete($staged) }
"#;
    let powershell = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if std::process::Command::new(powershell)
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("PP_PID", std::process::id().to_string())
        .env("PP_CURRENT", &exe)
        .env("PP_HASH", expected)
        .env("PP_STAGED", path.as_os_str())
        .spawn()
        .is_err()
    {
        return manual(file);
    }
    path.keep().map_err(|e| io(e.error))?;
    Ok(Outcome::Restart)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn apply(file: NamedTempFile, _: &str, cancel: &AtomicBool) -> Result<Outcome, String> {
    use std::os::unix::fs::PermissionsExt;
    let exe = std::env::current_exe().map_err(io)?;
    if exe.starts_with("/usr")
        || exe.starts_with("/bin")
        || file.path().extension().is_some_and(|s| s == "deb")
    {
        return manual(file);
    }
    let parent = exe.parent().unwrap();
    let Ok(mut next) = NamedTempFile::new_in(parent) else {
        return manual(file);
    };
    extract_portable(file.reopen().map_err(io)?, &mut next, cancel)?;
    next.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o755))
        .map_err(io)?;
    next.as_file().sync_all().map_err(io)?;
    let backup = tempfile::tempdir_in(parent).map_err(io)?;
    let old = backup.path().join("packpilot");
    std::fs::hard_link(&exe, &old).map_err(io)?;
    check_cancel(cancel)?;
    drop(next.persist(&exe).map_err(|e| io(e.error))?);
    if let Err(e) = std::process::Command::new(&exe).spawn() {
        std::fs::rename(old, &exe).map_err(io)?;
        return Err(io(e));
    }
    Ok(Outcome::Restart)
}

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn extract_portable(
    source: impl Read,
    next: &mut impl Write,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(source));
    let mut found = false;
    for item in archive.entries().map_err(io)? {
        let mut entry = item.map_err(io)?;
        // No archive path is ever used as an output path.
        check_cancel(cancel)?;
        if !entry.header().entry_type().is_file()
            || entry.path().map_err(io)?.as_ref() != std::path::Path::new("packpilot")
        {
            continue;
        }
        if found || entry.size() == 0 || entry.size() > 512 * 1024 * 1024 {
            return Err(mismatch());
        }
        std::io::copy(&mut entry, &mut *next).map_err(io)?;
        found = true;
    }
    if !found {
        return Err(tr("Binário ausente no pacote.", "Missing package binary.").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_only_copies_regular_root_binary() {
        for path in ["packpilot", "bin/packpilot", "../packpilot", "/packpilot"] {
            let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            let mut tar = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
            h.set_size(3);
            h.set_mode(0o755);
            h.set_cksum();
            tar.append(&h, &b"abc"[..]).unwrap();
            let bytes = tar.into_inner().unwrap().finish().unwrap();
            let mut out = Vec::new();
            let result = extract_portable(&bytes[..], &mut out, &AtomicBool::new(false));
            assert_eq!(result.is_ok(), path == "packpilot");
            assert_eq!(out.len(), if path == "packpilot" { 3 } else { 0 });
        }
    }

    #[test]
    fn assets_and_digest() {
        let platform = if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        let suffix = match platform {
            "windows" => "windows-x64.exe",
            "macos" => "macos-universal.dmg",
            _ => "linux-x86_64.tar.gz",
        };
        let name = format!("Packpilot-v99.0.0-{suffix}");
        let digest = "ab".repeat(32);
        let v = serde_json::json!({"tag_name":"v99.0.0","assets":[
            {"name":"other.exe","browser_download_url":"https://github.com/other"},
            {"name":name,"browser_download_url":"https://github.com/download","digest":format!("sha256:{digest}")},
            {"name":format!("SHA256SUMS-{platform}.txt"),"browser_download_url":"https://github.com/sums"}
        ]});
        let info = release_info(&v).unwrap();
        if cfg!(any(windows, target_os = "macos", target_arch = "x86_64")) {
            assert_eq!(info.asset_name, Some(name));
            assert_eq!(info.sha256, Some(digest));
        }
        assert_eq!(
            info.checksums_url.as_deref(),
            Some("https://github.com/sums")
        );
        assert!(check_version("../bad").is_err());
    }

    #[test]
    fn sums_and_urls() {
        let h = "AB".repeat(32);
        for path in [
            "  FILE.exe",
            " *file.exe",
            "  dist/file.exe",
            " *dist\\file.exe",
        ] {
            assert_eq!(
                parse_sha256_sums(&format!("{h}{path}\r\n"), "file.exe"),
                Some(h.to_lowercase())
            );
        }
        assert_eq!(
            parse_sha256_sums(&format!("{h}  notfile.exe"), "file.exe"),
            None
        );
        assert_eq!(parse_sha256_sums("bad  file.exe", "file.exe"), None);
        for host in [
            "github.com",
            "api.github.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
        ] {
            assert!(allowed(
                &Url::parse(&format!("https://{host}/file")).unwrap()
            ));
        }
        for raw in [
            "https://github.com.evil.org",
            "http://github.com",
            "https://evil.com@github.com",
            "https://github.com:8443",
            "file:///bad",
            "https://github.com@evil.org",
        ] {
            assert!(!allowed(&Url::parse(raw).unwrap()));
        }
    }
    #[test]
    fn staged_integrity() {
        let digest = format!("{:x}", Sha256::digest(b"abc"));
        for (expected, cancel, ok) in [
            (Some(digest.as_str()), false, true),
            (None, false, false),
            (Some("0".repeat(64).as_str()), false, false),
            (Some(&digest), true, false),
        ] {
            let file = NamedTempFile::new().unwrap();
            let path = file.path().to_owned();
            let res = stage(
                file,
                &b"abc"[..],
                Some(3),
                expected,
                &AtomicBool::new(cancel),
                &|_| {},
            );
            assert_eq!(res.is_ok(), ok);
            assert_eq!(path.exists(), ok);
            if ok {
                assert_eq!(std::fs::read(&path).unwrap(), b"abc");
            }
            drop(res);
            assert!(!path.exists());
        }
    }
    #[test]
    fn compares_release_versions() {
        assert_eq!(parse_semver("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("1.3.12-beta.1"), Some((1, 3, 12)));
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
    }
}

#[test]
fn rc_stress_update() {
    let h = "ab".repeat(32);
    let sums = format!("\u{feff}{h} *app\r\n{h}  app");
    assert_eq!(parse_sha256_sums(&sums, "app"), Some(h.clone()));
    for line in [&h, "app", "   app", "bad app"] {
        assert_eq!(parse_sha256_sums(line, "app"), None);
    }
    assert_eq!(parse_sha256_sums(&format!("{sums}\n{} app", "cd".repeat(32)), "app"), None);
    for raw in ["", "https://", "ftp://github.com", "https://user:pw@github.com",
                "https://github.com:65536", "https://github.com:80", "file:///tmp/app"] {
        assert!(!Url::parse(raw).is_ok_and(|url| allowed(&url)));
    }
    for s in crate::rc_stress::corpus() {
        let _ = parse_sha256_sums(&s, "app");
        assert!(!Url::parse(&s).is_ok_and(|url| allowed(&url)));
    }
}
