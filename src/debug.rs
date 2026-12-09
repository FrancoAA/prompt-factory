//! Debug mode: `prompt-factory --debug` or `HANDOFF_DEBUG=1`.
//!
//! The same app, with the same settings, runs and logins (the keyring), so
//! it shows the problems of the real boards. It adds:
//! - A log of Jira and GitLab requests, T3 CLI calls, run changes, web
//!   requests and UI errors, in `logs/handoff.log` of the data folder.
//!   Known secrets are replaced with `‹secret›` before a line is written.
//! - Settings → App → Debug (the live log and a report), and the inspector.

use serde::Serialize;
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static ON: OnceLock<bool> = OnceLock::new();

/// True when Prompt Factory started in debug mode.
pub fn on() -> bool {
    *ON.get().unwrap_or(&false)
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

}
