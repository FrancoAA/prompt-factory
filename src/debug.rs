//! Debug mode: `prompt-factory --debug` or `HANDOFF_DEBUG=1`.
//!
//! - Its own profile (`handoff-debug` folders), so it never changes the daily
//!   settings and runs, and both can run at the same time. The first start
//!   copies the daily settings, without secrets and with web access off.
//! - The logins are in `credentials.json` in the debug config folder (mode
//!   600), not in the keyring. Edit the file and restart to change them.
//! - A log of Jira and GitLab requests, T3 CLI calls, run changes, web
//!   requests and UI errors, in `logs/handoff.log` of the debug data folder.
//!   Known secrets are replaced with `‹secret›` before a line is written.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static ON: OnceLock<bool> = OnceLock::new();

/// True when Prompt Factory started in debug mode.
pub fn on() -> bool {
    *ON.get().unwrap_or(&false)
}

/// The folder name of the profile, under the config, data and cache folders.
pub fn profile_dir_name() -> &'static str {
    if on() { "handoff-debug" } else { "handoff" }
}

/// Reads the flag and the environment. Call it first in `main`.
pub fn init() {
    let flag = std::env::args().skip(1).any(|a| a == "--debug");
    let env = std::env::var("HANDOFF_DEBUG")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false);
    let _ = ON.set(flag || env);
    if !on() {
        return;
    }
    open_log();
    log(
        "app",
        &format!(
            "Prompt Factory {} ({}) started in debug mode. Config: {}. Data: {}.",
            env!("CARGO_PKG_VERSION"),
            if cfg!(debug_assertions) { "debug build" } else { "release build" },
            crate::config::app_config_dir().display(),
            crate::config::app_data_dir().display()
        ),
    );
    seed_profile();
}

// ---------------------------------------------------------------- log

const KEEP: usize = 2000;
const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub seq: u64,
    pub time: String,
    /// info | error
    pub level: &'static str,
    pub area: String,
    pub text: String,
}

struct Log {
    file: Option<std::fs::File>,
    size: u64,
    seq: u64,
    tail: VecDeque<Line>,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);
static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn log_dir() -> PathBuf {
    crate::config::app_data_dir().join("logs")
}

pub fn log_file() -> PathBuf {
    log_dir().join("handoff.log")
}

/// Starts a new log file. The log of the previous start becomes `handoff.1.log`.
fn open_log() {
    let _ = std::fs::create_dir_all(log_dir());
    let path = log_file();
    if path.exists() {
        let _ = std::fs::rename(&path, log_dir().join("handoff.1.log"));
    }
    let file = new_file(&path);
    *LOG.lock().unwrap() = Some(Log { file, size: 0, seq: 0, tail: VecDeque::new() });
}

fn new_file(path: &std::path::Path) -> Option<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path).ok()
}

/// A line of normal activity. Does nothing out of debug mode.
pub fn log(area: &str, text: &str) {
    write("info", area, text);
}

/// A line about something that went wrong. Does nothing out of debug mode.
pub fn error(area: &str, text: &str) {
    write("error", area, text);
}

fn write(level: &'static str, area: &str, text: &str) {
    if !on() {
        return;
    }
    let text = redact(text);
    let now = chrono::Local::now();
    let mut guard = LOG.lock().unwrap();
    let Some(lg) = guard.as_mut() else { return };
    lg.seq += 1;
    let line = Line {
        seq: lg.seq,
        time: now.format("%H:%M:%S%.3f").to_string(),
        level,
        area: area.to_string(),
        text,
    };
    let row = format!(
        "{} {:5} {:6} {}\n",
        now.format("%Y-%m-%d %H:%M:%S%.3f"),
        level.to_uppercase(),
        line.area,
        line.text.replace('\n', "\n    ")
    );
    eprint!("{row}");
    if lg.size > MAX_FILE {
        let _ = std::fs::rename(log_file(), log_dir().join("handoff.1.log"));
        lg.file = new_file(&log_file());
        lg.size = 0;
    }
    if let Some(f) = lg.file.as_mut()
        && f.write_all(row.as_bytes()).is_ok()
    {
        lg.size += row.len() as u64;
    }
    lg.tail.push_back(line);
    while lg.tail.len() > KEEP {
        lg.tail.pop_front();
    }
}

/// The lines after `after` (a `seq`), at most `max`, oldest first.
pub fn tail(after: u64, max: usize) -> Vec<Line> {
    let guard = LOG.lock().unwrap();
    let Some(lg) = guard.as_ref() else { return vec![] };
    let new: Vec<&Line> = lg.tail.iter().filter(|l| l.seq > after).collect();
    new[new.len().saturating_sub(max)..].iter().map(|l| (*l).clone()).collect()
}

/// Adds a value that must never show in the log. Short values are skipped,
/// so common words are not hidden.
pub fn secret(value: &str) {
    let v = value.trim();
    if v.len() < 8 {
        return;
    }
    let mut s = SECRETS.lock().unwrap();
    if !s.iter().any(|x| x == v) {
        s.push(v.to_string());
    }
}

/// Replaces the known secrets, and the value of a `token=` query parameter.
pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    for s in SECRETS.lock().unwrap().iter() {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "‹secret›");
        }
    }
    let mut from = 0;
    while let Some(i) = out[from..].find("token=") {
        let start = from + i + "token=".len();
        let end = out[start..]
            .find(|c: char| c == '&' || c == ' ' || c == '"' || c == '\'' || c.is_whitespace())
            .map_or(out.len(), |j| start + j);
        if end > start && &out[start..end] != "‹secret›" {
            out.replace_range(start..end, "‹secret›");
        }
        from = start;
    }
    out
}

/// A command line for the log: each argument cut to 80 characters.
pub fn args_text<S: AsRef<str>>(args: &[S]) -> String {
    args.iter()
        .map(|a| {
            let a = a.as_ref();
            let short: String = a.chars().take(80).collect();
            let short = if short.len() < a.len() { format!("{short}…") } else { short };
            if short.contains(char::is_whitespace) || short.is_empty() { format!("{short:?}") } else { short }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first `n` lines of a text, for error output in the log.
pub fn head(text: &str, n: usize) -> String {
    let t: Vec<&str> = text.trim().lines().take(n).collect();
    let mut s = t.join("\n");
    if s.len() > 1200 {
        s = s.chars().take(1200).collect::<String>() + "…";
    }
    s
}

/// The path and query of a request URL, for the log.
pub fn url_text(u: &reqwest::Url) -> String {
    match u.query() {
        Some(q) => format!("{}?{q}", u.path()),
        None => u.path().to_string(),
    }
}

pub fn ms(t0: std::time::Instant) -> u128 {
    t0.elapsed().as_millis()
}

/// An error and its causes on one line.
pub fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(s) = cur {
        out.push_str(": ");
        out.push_str(&s.to_string());
        cur = s.source();
    }
    out
}

pub fn size(n: usize) -> String {
    if n < 1024 { format!("{n} B") } else if n < 1024 * 1024 { format!("{:.1} KB", n as f64 / 1024.0) } else { format!("{:.1} MB", n as f64 / 1048576.0) }
}

/// Logs one HTTP exchange: a line for a success, an error line with the
/// start of the body for a failure.
pub fn http(area: &str, what: &Option<String>, t0: std::time::Instant, status: reqwest::StatusCode, body: &str) {
    let Some(w) = what else { return };
    if status.is_success() {
        log(area, &format!("{w} → {} in {} ms, {}", status.as_u16(), ms(t0), size(body.len())));
    } else {
        error(area, &format!("{w} → {} in {} ms: {}", status.as_u16(), ms(t0), head(body, 6)));
    }
}

// ---------------------------------------------------------------- profile

/// The first start of the debug profile copies the daily settings. Web
/// access is turned off, so the two instances do not want the same port.
fn seed_profile() {
    let dir = crate::config::app_config_dir();
    let path = dir.join("config.json");
    if !path.exists() {
        let daily = dirs::config_dir().unwrap_or_default().join("handoff").join("config.json");
        if let Ok(text) = std::fs::read_to_string(&daily)
            && let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text)
        {
            if let Some(w) = v.get_mut("web").and_then(|w| w.as_object_mut()) {
                w.insert("enabled".into(), false.into());
            }
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(out) = serde_json::to_string_pretty(&v)
                && std::fs::write(&path, out).is_ok()
            {
                log("app", &format!("Copied the settings from {}. Web access is off.", daily.display()));
            }
        }
    }
    if !credentials_path().exists() {
        // A file to fill in: the site and email come from the copied settings.
        let mut c = Credentials::default();
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        {
            c.jira.site = v["jira"]["site"].as_str().unwrap_or_default().to_string();
            c.jira.email = v["jira"]["email"].as_str().unwrap_or_default().to_string();
            c.gitlab.url = v["gitlab"]["url"].as_str().unwrap_or_default().to_string();
        }
        match save_credentials(&c) {
            Ok(()) => log("app", &format!("Made {}. Put the tokens in it, or sign in.", credentials_path().display())),
            Err(e) => error("app", &format!("Cannot write {}: {e}", credentials_path().display())),
        }
    }
}

// ---------------------------------------------------------------- credentials

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JiraLogin {
    pub site: String,
    pub email: String,
    pub token: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitLabLogin {
    pub url: String,
    pub token: String,
}

/// `credentials.json` of the debug profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Credentials {
    pub jira: JiraLogin,
    pub gitlab: GitLabLogin,
    /// The access token of Settings → App → Web access.
    pub web_token: String,
    /// Secret header values of webhook actions, by action id.
    pub action_secrets: BTreeMap<String, String>,
}

static CREDS: Mutex<()> = Mutex::new(());

pub fn credentials_path() -> PathBuf {
    crate::config::app_config_dir().join("credentials.json")
}

pub fn credentials() -> Credentials {
    let Ok(text) = std::fs::read_to_string(credentials_path()) else {
        return Credentials::default();
    };
    match serde_json::from_str::<Credentials>(&text) {
        Ok(c) => {
            for t in [&c.jira.token, &c.gitlab.token, &c.web_token].into_iter().chain(c.action_secrets.values()) {
                secret(t);
            }
            c
        }
        Err(e) => {
            error("app", &format!("{} is not valid JSON: {e}", credentials_path().display()));
            Credentials::default()
        }
    }
}

/// Writes the file with mode 600, through a temporary file.
fn save_credentials(c: &Credentials) -> anyhow::Result<()> {
    let path = credentials_path();
    std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(serde_json::to_string_pretty(c)?.as_bytes())?;
    f.write_all(b"\n")?;
    drop(f);
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn change(f: impl FnOnce(&mut Credentials)) -> anyhow::Result<()> {
    let _lock = CREDS.lock().unwrap();
    let mut c = credentials();
    f(&mut c);
    save_credentials(&c)
}

fn same_site(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim().trim_end_matches('/').to_ascii_lowercase();
    !a.trim().is_empty() && n(a) == n(b)
}

use crate::config::Vault;

pub fn load_secret(v: Vault, site: &str) -> Option<String> {
    let c = credentials();
    let t = match v {
        Vault::Jira => same_site(&c.jira.site, site).then_some(c.jira.token),
        Vault::GitLab => same_site(&c.gitlab.url, site).then_some(c.gitlab.token),
        Vault::Web => Some(c.web_token),
        Vault::Action => c.action_secrets.get(site).cloned(),
    };
    t.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn store_secret(v: Vault, site: &str, token: &str) -> anyhow::Result<()> {
    secret(token);
    change(|c| match v {
        Vault::Jira => {
            c.jira.site = site.to_string();
            c.jira.token = token.to_string();
        }
        Vault::GitLab => {
            c.gitlab.url = site.to_string();
            c.gitlab.token = token.to_string();
        }
        Vault::Web => c.web_token = token.to_string(),
        Vault::Action => {
            c.action_secrets.insert(site.to_string(), token.to_string());
        }
    })?;
    log("app", &format!("Saved the {} secret in {}.", vault_name(v), credentials_path().display()));
    Ok(())
}

/// Clears the token; the site, the URL and the email stay, for the next sign-in.
pub fn delete_secret(v: Vault, site: &str) {
    let r = change(|c| match v {
        Vault::Jira if same_site(&c.jira.site, site) => c.jira.token.clear(),
        Vault::GitLab if same_site(&c.gitlab.url, site) => c.gitlab.token.clear(),
        Vault::Web => c.web_token.clear(),
        Vault::Action => {
            c.action_secrets.remove(site);
        }
        _ => {}
    });
    match r {
        Ok(()) => log("app", &format!("Removed the {} secret from {}.", vault_name(v), credentials_path().display())),
        Err(e) => error("app", &format!("Cannot write {}: {e}", credentials_path().display())),
    }
}

fn vault_name(v: Vault) -> &'static str {
    match v {
        Vault::Jira => "Jira",
        Vault::GitLab => "GitLab",
        Vault::Web => "web access",
        Vault::Action => "action",
    }
}

/// Keeps the Jira email next to the token after a sign-in.
pub fn remember_jira_email(email: &str) {
    if on() {
        let _ = change(|c| c.jira.email = email.trim().to_string());
    }
}

/// At start: a complete login in the file wins over the site in the settings,
/// so an edit of the file and a restart signs in with it. True when `cfg` changed.
pub fn apply_logins(cfg: &mut crate::config::Config) -> bool {
    if !on() {
        return false;
    }
    let c = credentials();
    let mut changed = false;
    if !c.jira.token.trim().is_empty()
        && let Ok(site) = crate::jira::normalize_site(&c.jira.site)
        && (cfg.jira.site != site || (!c.jira.email.trim().is_empty() && cfg.jira.email != c.jira.email.trim()))
    {
        cfg.jira.site = site;
        if !c.jira.email.trim().is_empty() {
            cfg.jira.email = c.jira.email.trim().to_string();
        }
        changed = true;
    }
    if !c.gitlab.token.trim().is_empty()
        && let Ok(url) = crate::gitlab::normalize_url(&c.gitlab.url)
        && cfg.gitlab.url != url
    {
        cfg.gitlab.url = url;
        changed = true;
    }
    if changed {
        log("app", "Took the Jira and GitLab logins from credentials.json.");
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens() {
        secret("abcdefgh12345678");
        assert_eq!(redact("Bearer abcdefgh12345678 x"), "Bearer ‹secret› x");
        assert_eq!(redact("GET /?token=xyz&a=1"), "GET /?token=‹secret›&a=1");
        assert_eq!(redact("GET /?token=xyz"), "GET /?token=‹secret›");
        assert_eq!(redact("short abc"), "short abc");
        assert_eq!(args_text(&["thread", "send", "a b"]), "thread send \"a b\"");
    }

    #[test]
    fn sites_match() {
        assert!(same_site("https://x.atlassian.net/", "https://X.atlassian.net"));
        assert!(!same_site("", ""));
        assert!(!same_site("https://a.net", "https://b.net"));
    }
}
