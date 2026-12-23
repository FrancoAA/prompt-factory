//! New versions: asks GitHub for the newest release, one time a day, and puts
//! it in the snapshot when it is newer than this app. The banner over the board
//! and Settings → App → About show it. Nothing installs by itself.

use crate::engine::S;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/FrancoAA/prompt-factory/releases/latest";
/// The page and the files of a release start with this.
const RELEASES: &str = "https://github.com/FrancoAA/prompt-factory/releases/";

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Updates {
    /// The newer version, for example `0.19.0`. Empty: this app is the newest.
    pub version: String,
    /// The page of the release.
    pub url: String,
    /// The installer for this system. Empty: the release has none (Linux).
    pub download: String,
    /// When GitHub was asked. Empty: not yet.
    pub checked: String,
    /// Why the last question failed.
    pub error: String,
}

/// The parts of GitHub's answer that the app uses.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// `v0.19.0` → `[0, 19, 0]`. None: not a normal version, for example `v1.0.0-beta`.
fn numbers(tag: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = tag.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// What to show for the newest release, on a system with the installer `ending`.
fn newer(r: &Release, now: &str, ending: &str) -> Updates {
    let (Some(new), Some(old)) = (numbers(&r.tag_name), numbers(now)) else { return Updates::default() };
    if new <= old || !r.html_url.starts_with(RELEASES) {
        return Updates::default();
    }
    let file = r.assets.iter().find(|a| !ending.is_empty() && a.name.ends_with(ending) && a.browser_download_url.starts_with(RELEASES));
    Updates {
        version: r.tag_name.trim().trim_start_matches('v').into(),
        url: r.html_url.clone(),
        download: file.map(|a| a.browser_download_url.clone()).unwrap_or_default(),
        ..Default::default()
    }
}

async fn ask() -> Result<Updates> {
    // Only for tests of a debug build: another address.
    let test = if cfg!(debug_assertions) { std::env::var("PF_RELEASES_URL").ok() } else { None };
    let http = reqwest::Client::builder().user_agent("prompt-factory").timeout(Duration::from_secs(20)).build()?;
    let (status, text) = crate::http::fetch(&http, http.get(test.as_deref().unwrap_or(LATEST)), "GitHub", "Could not reach GitHub", false).await?;
    if !status.is_success() {
        bail!("GitHub answered {}. Try again later", status.as_u16());
    }
    let r: Release = serde_json::from_str(&text).context("Could not read the answer of GitHub")?;
    let ending = match std::env::consts::OS {
        "macos" => ".dmg",
        "windows" => "-setup.exe",
        _ => "",
    };
    Ok(newer(&r, env!("CARGO_PKG_VERSION"), ending))
}

/// Asks GitHub now. When it fails, a newer version that is known stays.
pub async fn check(sh: &S) {
    let answer = ask().await;
    {
        let mut u = sh.updates.lock().unwrap();
        match answer {
            Ok(new) => *u = new,
            Err(e) => u.error = format!("{e}."),
        }
        u.checked = Utc::now().to_rfc3339();
    }
    sh.emit();
}

/// True when it is time to ask: one time a day, or one hour after an error.
fn due(u: &Updates, now: DateTime<Utc>) -> bool {
    let Ok(last) = DateTime::parse_from_rfc3339(&u.checked) else { return true };
    now.signed_duration_since(last) >= chrono::Duration::hours(if u.error.is_empty() { 24 } else { 1 })
}

/// Follows the releases until the app ends. It looks at the clock often,
/// because a long sleep stops while the computer sleeps.
pub async fn watch(sh: S) {
    // First the board, then this.
    tokio::time::sleep(Duration::from_secs(5)).await;
    loop {
        let last = sh.updates.lock().unwrap().clone();
        if sh.config().system.check_updates && due(&last, Utc::now()) {
            check(&sh).await;
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        let file = |name: &str| Asset { name: name.into(), browser_download_url: format!("{RELEASES}download/{tag}/{name}") };
        Release {
            tag_name: tag.into(),
            html_url: format!("{RELEASES}tag/{tag}"),
            assets: vec![file("App_universal.app.tar.gz"), file("App_universal.dmg"), file("App_x64-setup.exe"), file("App_x64.msi")],
        }
    }

    #[test]
    fn only_a_higher_version_is_new() {
        let v = |tag: &str| newer(&release(tag), "0.18.0", "").version;
        assert_eq!(v("v0.18.1"), "0.18.1");
        assert_eq!(v("v0.100.0"), "0.100.0");
        assert_eq!(v("v1.0.0"), "1.0.0");
        for old in ["v0.18.0", "v0.17.9", "v0.9.0", "v0.19.0-beta", "nightly", "v1.0"] {
            assert_eq!(v(old), "", "{old}");
        }
    }

    #[test]
    fn each_system_gets_its_installer() {
        let d = |ending: &str| newer(&release("v0.19.0"), "0.18.0", ending).download;
        assert!(d(".dmg").ends_with("/v0.19.0/App_universal.dmg"));
        assert!(d("-setup.exe").ends_with("/App_x64-setup.exe"));
        assert_eq!(d(""), "");
        // A release with no file for this system, and links to another place.
        let mut r = release("v0.19.0");
        r.assets.clear();
        assert_eq!(newer(&r, "0.18.0", ".dmg").download, "");
        r.html_url = "https://example.com/".into();
        assert_eq!(newer(&r, "0.18.0", ".dmg"), Updates::default());
    }

    #[test]
    fn it_asks_one_time_a_day() {
        let now = Utc::now();
        let at = |hours: i64, error: &str| Updates { checked: (now - chrono::Duration::hours(hours)).to_rfc3339(), error: error.into(), ..Default::default() };
        assert!(due(&Updates::default(), now));
        assert!(!due(&at(23, ""), now));
        assert!(due(&at(24, ""), now));
        assert!(!due(&at(0, "No network."), now));
        assert!(due(&at(1, "No network."), now));
    }
}
