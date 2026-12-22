//! The setup checklist: install T3 Code, start its background service, find
//! the agents and their sign-in, and add repositories as T3 Code projects.
//!
//! Every check reads state again when the page asks. Nothing here is cached
//! except the T3 Code version, because `t3 --version` is slow.

use crate::engine::S;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tauri::Emitter;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// The official installer, as the T3 Code site shows it.
pub const INSTALL_UNIX: &str = "curl -fsSL https://t3.codes/install.sh | sh";
pub const INSTALL_WINDOWS: &str = "irm https://t3.codes/install.ps1 | iex";
pub const DOWNLOAD_PAGE: &str = "https://t3.codes";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupState {
    pub t3: T3State,
    pub agents: Vec<AgentState>,
    /// T3 Code projects, without the scratch project.
    pub projects: usize,
    /// The command that installs T3 Code on this system.
    pub install_command: String,
    pub download_page: String,
    /// "linux", "macos" or "windows".
    pub platform: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct T3State {
    pub installed: bool,
    /// The CLI path, with `~` for the home folder.
    pub cli: String,
    pub version: Option<String>,
    /// The T3 Code server runs: the background service or the T3 Code app.
    pub running: bool,
    /// None: unknown (no CLI, or the status command failed).
    pub service: Option<bool>,
    /// False on a system where T3 Code has no background service.
    pub service_supported: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentState {
    pub id: String,
    pub name: String,
    pub installed: bool,
    /// None: Prompt Factory cannot check the sign-in for this agent.
    pub signed_in: Option<bool>,
    /// The command that signs in. Empty when there is none.
    pub login: String,
    pub help_url: String,
}

struct AgentDef {
    id: &'static str,
    name: &'static str,
    bin: &'static str,
    login: &'static str,
    help_url: &'static str,
}

const AGENTS: &[AgentDef] = &[
    AgentDef {
        id: "claude",
        name: "Claude Code",
        bin: "claude",
        login: "claude auth login",
        help_url: "https://docs.claude.com/en/docs/claude-code/setup",
    },
    AgentDef {
        id: "codex",
        name: "Codex",
        bin: "codex",
        login: "codex login",
        help_url: "https://github.com/openai/codex",
    },
    AgentDef {
        id: "opencode",
        name: "OpenCode",
        bin: "opencode",
        login: "opencode auth login",
        help_url: "https://opencode.ai/docs",
    },
];

pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn install_command() -> &'static str {
    if cfg!(windows) { INSTALL_WINDOWS } else { INSTALL_UNIX }
}

/// `~/x` for a path in the home folder.
pub fn tilde(p: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rest) = p.strip_prefix(&home)
    {
        if rest.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display());
    }
    p.display().to_string()
}

/// `~/x` → the home folder and `x`.
pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p == "~" {
        return dirs::home_dir().unwrap_or_default();
    }
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        return dirs::home_dir().unwrap_or_default().join(rest);
    }
    PathBuf::from(p)
}

// ---------------------------------------------------------------- agent PATH

/// The folders to look in for an agent CLI. A desktop app does not get the
/// login shell's PATH, so T3 Code's copy of it comes first.
pub fn search_path(t3_userdata: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let cached = std::fs::read_to_string(t3_userdata.join("shell-environment-cache.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["environment"]["PATH"].as_str().map(String::from));
    for list in [cached, std::env::var("PATH").ok()].into_iter().flatten() {
        out.extend(std::env::split_paths(&list));
    }
    let home = dirs::home_dir().unwrap_or_default();
    out.extend([
        home.join(".local/bin"),
        home.join(".claude/local"),
        home.join(".npm-global/bin"),
        home.join(".bun/bin"),
        home.join(".opencode/bin"),
        home.join("AppData/Roaming/npm"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
    ]);
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| !p.as_os_str().is_empty() && seen.insert(p.clone()));
    out
}

pub fn find_in(name: &str, path: &[PathBuf]) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd"), name.to_string()]
    } else {
        vec![name.to_string()]
    };
    path.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

fn joined(path: &[PathBuf]) -> std::ffi::OsString {
    std::env::join_paths(path).unwrap_or_default()
}

/// Sets a command to run unseen in the home folder: no input, its output goes
/// to this app, and it ends when the app drops it.
fn in_background(c: &mut Command, path: &[PathBuf]) {
    c.env("PATH", joined(path))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(home) = dirs::home_dir() {
        c.current_dir(home);
    }
}

/// Runs a short command with a time limit. None: it did not start or ran too long.
async fn quick(bin: &Path, args: &[&str], path: &[PathBuf], secs: u64) -> Option<std::process::Output> {
    let mut c = Command::new(bin);
    in_background(c.args(args), path);
    tokio::time::timeout(Duration::from_secs(secs), c.output()).await.ok()?.ok()
}

/// True when `claude auth status` says the user is signed in. Reads only the
/// `loggedIn` field: the output also has the account email.
pub fn claude_logged_in(out: &[u8]) -> Option<bool> {
    let v: Value = serde_json::from_slice(out).ok()?;
    v["loggedIn"].as_bool()
}

async fn agent_state(def: &AgentDef, path: &[PathBuf]) -> AgentState {
    let bin = find_in(def.bin, path);
    let signed_in = match (&bin, def.id) {
        (None, _) => None,
        (Some(b), "claude") => quick(b, &["auth", "status"], path, 8)
            .await
            .and_then(|o| claude_logged_in(&o.stdout).or(Some(o.status.success()))),
        (Some(b), "codex") => quick(b, &["login", "status"], path, 8).await.map(|o| o.status.success()),
        _ => None,
    };
    AgentState {
        id: def.id.into(),
        name: def.name.into(),
        installed: bin.is_some(),
        signed_in,
        login: def.login.into(),
        help_url: def.help_url.into(),
    }
}

// ---------------------------------------------------------------- T3 Code

static VERSION: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

/// The version in `t3 v0.1.13` or `0.1.13`.
pub fn parse_version(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_start_matches('v'))
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.contains('.'))
        .map(String::from)
}

async fn t3_version(cli: &Path, path: &[PathBuf], runtime: &Value) -> Option<String> {
    if let Some(v) = runtime["serverVersion"].as_str() {
        return Some(v.trim_start_matches('v').to_string());
    }
    if let Some((p, v)) = VERSION.lock().unwrap().clone()
        && p == cli
    {
        return Some(v);
    }
    let out = quick(cli, &["--version"], path, 30).await?;
    let v = parse_version(&String::from_utf8_lossy(&out.stdout))?;
    *VERSION.lock().unwrap() = Some((cli.to_path_buf(), v.clone()));
    Some(v)
}

pub async fn state(sh: &S) -> SetupState {
    let cli = sh.t3.rediscover();
    let installed = cli.is_absolute() && cli.is_file();
    let userdata = sh.t3.userdata();
    let path = search_path(&userdata);
    let runtime: Value = std::fs::read_to_string(userdata.join("server-runtime.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let running = sh.t3.server_running();

    let status = async {
        if !installed {
            return None;
        }
        let out = quick(&cli, &["status", "--json"], &path, 20).await?;
        serde_json::from_slice::<Value>(&out.stdout).ok()
    };
    let version = async {
        if !installed {
            return None;
        }
        t3_version(&cli, &path, if running { &runtime } else { &Value::Null }).await
    };
    let agents = futures_util::future::join_all(AGENTS.iter().map(|d| agent_state(d, &path)));
    let (status, version, agents) = tokio::join!(status, version, agents);

    let service = status.as_ref().and_then(|s| s["service"]["installed"].as_bool());
    let service_supported = status
        .as_ref()
        .and_then(|s| s["service"]["supported"].as_bool())
        .unwrap_or(true);
    SetupState {
        t3: T3State {
            installed,
            cli: if installed { tilde(&cli) } else { String::new() },
            version,
            running,
            service,
            service_supported,
        },
        agents,
        projects: sh.t3.projects().map(|p| p.len()).unwrap_or(0),
        install_command: install_command().into(),
        download_page: DOWNLOAD_PAGE.into(),
        platform: platform().into(),
    }
}

// ---------------------------------------------------------------- install

/// Set while the installer runs; `cancel_install` fires it.
static INSTALL_CANCEL: Mutex<Option<std::sync::Arc<tokio::sync::Notify>>> = Mutex::new(None);

/// One line of the installer's output, for the Install dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub text: String,
    pub err: bool,
}

/// Runs the official installer and sends each output line as a
/// `setup-log` event. Returns the CLI path that it installed.
pub async fn install(sh: &S) -> Result<String> {
    let cancel = std::sync::Arc::new(tokio::sync::Notify::new());
    {
        let mut slot = INSTALL_CANCEL.lock().unwrap();
        if slot.is_some() {
            bail!("The installer runs already.");
        }
        *slot = Some(cancel.clone());
    }
    let res = run_installer(sh, &cancel).await;
    *INSTALL_CANCEL.lock().unwrap() = None;
    res?;
    let cli = sh.t3.rediscover();
    if !(cli.is_absolute() && cli.is_file()) {
        bail!("The installer finished, but Prompt Factory cannot find the t3 command. Look at the output above.");
    }
    *VERSION.lock().unwrap() = None;
    sh.emit();
    Ok(tilde(&cli))
}

pub fn cancel_install() -> bool {
    match INSTALL_CANCEL.lock().unwrap().as_ref() {
        Some(n) => {
            n.notify_one();
            true
        }
        None => false,
    }
}

async fn run_installer(sh: &S, cancel: &tokio::sync::Notify) -> Result<()> {
    let path = search_path(&sh.t3.userdata());
    let mut c = if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", INSTALL_WINDOWS]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", INSTALL_UNIX]);
        c
    };
    in_background(&mut c, &path);
    // Its own process group: Stop ends the download and the shell together.
    #[cfg(unix)]
    c.process_group(0);
    crate::debug::log("setup", &format!("installer: {}", install_command()));
    let mut child = c.spawn().context("Cannot start the installer")?;
    let pid = child.id();
    let send = |text: String, err: bool| {
        let _ = sh.app.emit("setup-log", LogLine { text, err });
    };
    let out = child.stdout.take().map(|o| BufReader::new(o).lines());
    let err = child.stderr.take().map(|o| BufReader::new(o).lines());
    let pump = async {
        let a = async {
            if let Some(mut l) = out {
                while let Ok(Some(line)) = l.next_line().await {
                    send(strip_ansi(&line), false);
                }
            }
        };
        let b = async {
            if let Some(mut l) = err {
                while let Ok(Some(line)) = l.next_line().await {
                    send(strip_ansi(&line), true);
                }
            }
        };
        tokio::join!(a, b);
        child.wait().await
    };
    tokio::select! {
        status = pump => {
            let status = status.context("The installer stopped")?;
            if !status.success() {
                bail!("The installer failed ({status}). Look at the output above.");
            }
            Ok(())
        }
        _ = cancel.notified() => {
            #[cfg(unix)]
            if let Some(pid) = pid {
                let _ = std::process::Command::new("kill").args(["-TERM", &format!("-{pid}")]).status();
            }
            let _ = pid;
            bail!("You stopped the installer.")
        }
    }
}

/// Removes terminal color codes from installer output.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\r' {
            continue;
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------- service and doctor

/// `t3 service install|restart|uninstall`. After install or restart, waits
/// up to 15 seconds for the server to run.
pub async fn service(sh: &S, action: &str) -> Result<String> {
    if !matches!(action, "install" | "restart" | "uninstall") {
        bail!("Unknown service action: {action}");
    }
    let out = sh.t3.cli(&["service", action]).await?;
    if action != "uninstall" {
        for _ in 0..30 {
            if sh.t3.server_running() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    sh.emit();
    Ok(strip_ansi(&out))
}

/// `t3 doctor`: only shows the repairs unless `fix` is true.
pub async fn doctor(sh: &S, fix: bool) -> Result<String> {
    let args: &[&str] = if fix { &["doctor", "--fix"] } else { &["doctor", "--dry-run"] };
    let out = sh.t3.cli(args).await?;
    if fix {
        sh.emit();
    }
    Ok(strip_ansi(&out))
}

// ---------------------------------------------------------------- repositories

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundRepo {
    pub name: String,
    pub path: String,
    /// `~/code/web-app`.
    pub display: String,
    /// `github.com/acme/web-app`, or empty when the repository has no remote.
    pub remote: String,
    /// A T3 Code project has this folder already.
    pub project: bool,
}

const SKIP: &[&str] = &["node_modules", "target", "vendor", "dist", "build", "Library", "AppData"];

/// The git repositories in `root` and the folders under it, at most `depth`
/// levels down. A repository's own folders are not searched.
pub fn scan(root: &Path, depth: usize, known: &[PathBuf]) -> Vec<FoundRepo> {
    let mut out = Vec::new();
    walk(root, depth, known, &mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn walk(dir: &Path, depth: usize, known: &[PathBuf], out: &mut Vec<FoundRepo>) {
    if out.len() >= 300 {
        return;
    }
    if dir.join(".git").exists() {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        out.push(FoundRepo {
            name,
            path: dir.display().to_string(),
            display: tilde(dir),
            remote: remote_of(dir).map(|u| short_remote(&u)).unwrap_or_default(),
            project: known.iter().any(|k| same_dir(k, dir)),
        });
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            !n.starts_with('.') && !SKIP.contains(&n.as_str())
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for d in dirs {
        walk(&d, depth - 1, known, out);
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

/// The `origin` URL (else the first remote) in the repository's git config.
fn remote_of(repo: &Path) -> Option<String> {
    let git = repo.join(".git");
    // A worktree or submodule has a `.git` file: "gitdir: <path>".
    let config = if git.is_file() {
        let text = std::fs::read_to_string(&git).ok()?;
        let gd = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
        let gd = if gd.is_absolute() { gd } else { repo.join(gd) };
        let common = std::fs::read_to_string(gd.join("commondir"))
            .ok()
            .map(|c| gd.join(c.trim()))
            .unwrap_or(gd);
        common.join("config")
    } else {
        git.join("config")
    };
    parse_remote(&std::fs::read_to_string(config).ok()?)
}

pub fn parse_remote(config: &str) -> Option<String> {
    let mut section = String::new();
    let mut first = None;
    for line in config.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            section = l.to_string();
            continue;
        }
        if !section.starts_with("[remote ") {
            continue;
        }
        if let Some((k, v)) = l.split_once('=')
            && k.trim() == "url"
        {
            let v = v.trim().to_string();
            if section == "[remote \"origin\"]" {
                return Some(v);
            }
            first.get_or_insert(v);
        }
    }
    first
}

/// `git@github.com:acme/web.git` and `https://github.com/acme/web.git` → `github.com/acme/web`.
pub fn short_remote(url: &str) -> String {
    let mut s = url.trim();
    for p in ["https://", "http://", "ssh://", "git://"] {
        if let Some(r) = s.strip_prefix(p) {
            s = r;
        }
    }
    if let Some((_, r)) = s.split_once('@') {
        s = r;
    }
    let s = s.trim_end_matches('/').trim_end_matches(".git");
    // scp form: host:path. A port in an ssh URL is dropped too.
    match s.split_once(':') {
        Some((host, rest)) => {
            let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches('/');
            format!("{host}/{rest}")
        }
        None => s.to_string(),
    }
}

pub fn scan_folder(sh: &S, folder: &str) -> Result<Vec<FoundRepo>> {
    let root = expand(folder);
    if !root.is_dir() {
        bail!("{} is not a folder.", root.display());
    }
    let known: Vec<PathBuf> = sh.t3.projects().unwrap_or_default().into_iter().map(|p| PathBuf::from(p.root)).collect();
    Ok(scan(&root, 3, &known))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    pub added: Vec<String>,
    /// "path: why", for each folder that T3 Code did not add.
    pub failed: Vec<String>,
}

pub async fn add_projects(sh: &S, paths: &[String]) -> Result<AddResult> {
    let mut res = AddResult { added: Vec::new(), failed: Vec::new() };
    for p in paths {
        let dir = expand(p);
        if !dir.is_dir() {
            res.failed.push(format!("{}: not a folder", tilde(&dir)));
            continue;
        }
        let path = dir.display().to_string();
        match sh.t3.cli(&["project", "add", &path]).await {
            Ok(_) => res.added.push(tilde(&dir)),
            Err(e) => res.failed.push(format!("{}: {e}", tilde(&dir))),
        }
    }
    sh.emit();
    Ok(res)
}

/// A good first folder for the scan: the first of these that exists.
pub fn guess_folder() -> String {
    let home = dirs::home_dir().unwrap_or_default();
    ["code", "src", "projects", "Projects", "dev", "repos", "git", "work", "Developer"]
        .iter()
        .map(|n| home.join(n))
        .find(|p| p.is_dir())
        .map(|p| tilde(&p))
        .unwrap_or_else(|| "~".into())
}

// ---------------------------------------------------------------- sign-in terminal

/// Opens a terminal window that runs the agent's sign-in command. Only the
/// fixed commands in `AGENTS` can run.
pub fn open_terminal(sh: &S, agent: &str) -> Result<()> {
    let def = AGENTS.iter().find(|d| d.id == agent).context("Unknown agent")?;
    let path = search_path(&sh.t3.userdata());
    let path_os = joined(&path);
    if cfg!(target_os = "macos") {
        let script = format!(
            "tell application \"Terminal\"\nactivate\ndo script \"export PATH='{}'; {}\"\nend tell",
            path_os.to_string_lossy().replace('\'', ""),
            def.login
        );
        std::process::Command::new("osascript").args(["-e", &script]).spawn().context("Cannot open Terminal")?;
        return Ok(());
    }
    if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", "cmd", "/K", def.login]).env("PATH", &path_os);
        c.spawn().context("Cannot open a command window")?;
        return Ok(());
    }
    let shell_line = format!(
        "{}; echo; echo 'You can close this window.'; exec \"${{SHELL:-sh}}\"",
        def.login
    );
    for (term, flag) in linux_terminals() {
        let Some(bin) = find_in(&term, &path) else { continue };
        let mut c = std::process::Command::new(bin);
        c.args(flag).args(["sh", "-c", &shell_line]).env("PATH", &path_os);
        if let Some(home) = dirs::home_dir() {
            c.current_dir(home);
        }
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if c.spawn().is_ok() {
            crate::debug::log("setup", &format!("sign-in terminal: {term}"));
            return Ok(());
        }
    }
    bail!("Prompt Factory found no terminal app. Copy the command and run it in a terminal.")
}

/// Terminal apps and the flag before the command, `$TERMINAL` first.
fn linux_terminals() -> Vec<(String, Vec<&'static str>)> {
    let mut out: Vec<(String, Vec<&'static str>)> = Vec::new();
    if let Ok(t) = std::env::var("TERMINAL")
        && !t.trim().is_empty()
    {
        let name = Path::new(t.trim()).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let flag = match name.as_str() {
            "gnome-terminal" | "kgx" | "ptyxis" => vec!["--"],
            "xfce4-terminal" => vec!["-x"],
            "wezterm" => vec!["start", "--"],
            _ => vec!["-e"],
        };
        out.push((t.trim().to_string(), flag));
    }
    for (n, f) in [
        ("x-terminal-emulator", vec!["-e"]),
        ("ghostty", vec!["-e"]),
        ("kitty", vec!["-e"]),
        ("alacritty", vec!["-e"]),
        ("foot", vec!["-e"]),
        ("wezterm", vec!["start", "--"]),
        ("gnome-terminal", vec!["--"]),
        ("ptyxis", vec!["--"]),
        ("kgx", vec!["--"]),
        ("konsole", vec!["-e"]),
        ("xfce4-terminal", vec!["-x"]),
        ("xterm", vec!["-e"]),
    ] {
        out.push((n.to_string(), f));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_get_short() {
        assert_eq!(short_remote("git@github.com:acme/web.git"), "github.com/acme/web");
        assert_eq!(short_remote("https://github.com/acme/web.git"), "github.com/acme/web");
        assert_eq!(short_remote("ssh://git@gitlab.com:2222/acme/infra.git"), "gitlab.com/acme/infra");
        assert_eq!(short_remote("https://user@host.com/a/b/"), "host.com/a/b");
    }

    #[test]
    fn origin_wins() {
        let cfg = "[core]\n\tbare = false\n[remote \"up\"]\n\turl = git@a.com:x/y.git\n[remote \"origin\"]\n\turl = git@b.com:x/z.git\n";
        assert_eq!(parse_remote(cfg).as_deref(), Some("git@b.com:x/z.git"));
        let cfg = "[remote \"up\"]\n\turl = git@a.com:x/y.git\n";
        assert_eq!(parse_remote(cfg).as_deref(), Some("git@a.com:x/y.git"));
        assert_eq!(parse_remote("[core]\n"), None);
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("t3 v0.1.13\n").as_deref(), Some("0.1.13"));
        assert_eq!(parse_version("0.2.0").as_deref(), Some("0.2.0"));
        assert_eq!(parse_version("nothing"), None);
    }

    #[test]
    fn claude_status_reads_only_logged_in() {
        assert_eq!(claude_logged_in(br#"{"loggedIn":true,"email":"x"}"#), Some(true));
        assert_eq!(claude_logged_in(br#"{"loggedIn":false}"#), Some(false));
        assert_eq!(claude_logged_in(b"not json"), None);
    }

    #[test]
    fn ansi_goes() {
        assert_eq!(strip_ansi("\u{1b}[32mok\u{1b}[0m done\r"), "ok done");
    }

    #[test]
    fn scan_finds_repos_and_skips() {
        let base = std::env::temp_dir().join(format!("pf-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mk = |p: &str| std::fs::create_dir_all(base.join(p)).unwrap();
        mk("a/.git");
        std::fs::write(base.join("a/.git/config"), "[remote \"origin\"]\n\turl = git@github.com:me/a.git\n").unwrap();
        mk("group/b/.git");
        mk("a/inner/.git"); // inside a repository: not searched
        mk("node_modules/c/.git");
        mk(".hidden/d/.git");
        mk("x/y/z/w/deep/.git"); // too deep
        let found = scan(&base, 3, &[base.join("group/b")]);
        let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(found[0].remote, "github.com/me/a");
        assert!(!found[0].project);
        assert_eq!(found[1].remote, "");
        assert!(found[1].project);
        let _ = std::fs::remove_dir_all(&base);
    }
}
