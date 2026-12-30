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
    pub notes_preview: String,
}

/// Parse `"v0.2.1"` or `"0.2.1"` into `(major, minor, patch)`.
pub fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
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
    let current = env!("CARGO_PKG_VERSION").to_string();
    let v = http::agent(12)
        .get(REPO_RELEASES_API)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| http::from_ureq(e).to_string())?
        .into_json::<serde_json::Value>()
        .map_err(|e| e.to_string())?;
    let latest = v["tag_name"].as_str().unwrap_or("").trim().to_string();
    if latest.is_empty() {
        return Err("Nenhuma release encontrada no GitHub.".into());
    }
    let release_url = v["html_url"].as_str().unwrap_or(REPO_RELEASES_PAGE).to_string();
    let notes_preview = v["body"].as_str().unwrap_or("").lines().take(6).collect::<Vec<_>>().join("\n");
    let want_ext: &[&str] = if cfg!(target_os = "macos") { &[".dmg"][..] } else if cfg!(windows) { &[".exe"] } else { &[".tar.gz", ".deb"] };
    let download_url = v["assets"].as_array().and_then(|arr| {
        arr.iter()
            .find(|a| a["name"].as_str().map(|n| want_ext.iter().any(|ext| n.ends_with(ext))).unwrap_or(false))
            .and_then(|a| a["browser_download_url"].as_str().map(|s| s.to_string()))
    });
    let has_update = is_newer(&latest, &current);
    Ok(AppReleaseInfo { current, latest, has_update, release_url, download_url, notes_preview })
}

#[cfg(test)]
mod tests {
    use super::*;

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
