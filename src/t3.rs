//! T3 Code client. The T3 MCP endpoint accepts only credentials that T3
//! issues to its own agents, so this app drives T3 Code through its `t3` CLI,
//! which talks to the same running server.

use crate::config::{Harness, provider_display_name};
use crate::store::json_list;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Clone)]
pub struct T3 {
    /// The CLI can change while the app runs: the setup checklist installs it.
    cli: std::sync::Arc<std::sync::RwLock<PathBuf>>,
    home: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub title: String,
    pub root: String,
    pub is_git: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub slug: String,
    pub name: String,
    pub options: Vec<ModelOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessInfo {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub enabled: bool,
    pub default_model: String,
    pub models: Vec<ModelInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branches {
    pub branches: Vec<String>,
    pub default: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadState {
    pub id: String,
    pub title: String,
    pub status: String,
    pub pending_requests: u64,
    pub latest_run_id: String,
    pub active_run_id: String,
    pub branch: String,
    pub worktree_path: String,
    pub link: String,
    pub last_assistant: String,
    /// The pull and merge requests that T3 Code links to the thread.
    pub pull_requests: Vec<ThreadPr>,
}

/// A pull or merge request that T3 Code links to a thread.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadPr {
    pub host: String,
    /// The project path, for example `group/app`.
    pub repository: String,
    pub number: u64,
    pub url: String,
    /// What T3 Code knows: open | merged | closed, or "" when it does not know.
    pub state: String,
}

impl ThreadState {
    pub fn is_busy(&self) -> bool {
        !self.active_run_id.is_empty()
            || matches!(
                self.status.as_str(),
                "running" | "starting" | "queued" | "pending"
            )
    }
    pub fn is_failed(&self) -> bool {
        let s = self.status.to_ascii_lowercase();
        s.contains("fail") || s.contains("error")
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub link: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub id: String,
    pub label: String,
    pub status: String,
    pub access: String,
    pub expires_at: String,
    pub urls: Vec<String>,
    pub last_error: String,
}

/// The harnesses of a linked environment, as a scout agent read them.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct EnvHarnesses {
    /// RFC 3339 time of the read.
    pub fetched_at: String,
    pub harnesses: Vec<HarnessInfo>,
}

fn env_harness_file() -> PathBuf {
    crate::config::app_data_dir().join("environment-harnesses.json")
}

/// Every cached harness list, by environment id.
pub fn cached_env_harnesses() -> BTreeMap<String, EnvHarnesses> {
    crate::store::load_json(&env_harness_file())
}

pub fn cached_env_harness(env_id: &str) -> Option<EnvHarnesses> {
    cached_env_harnesses().remove(env_id)
}

fn store_env_harnesses(env_id: &str, v: &EnvHarnesses) -> Result<()> {
    let mut all = cached_env_harnesses();
    all.insert(env_id.to_string(), v.clone());
    let path = env_harness_file();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(&all)?)?;
    Ok(())
}

/// Reads the scout's output into the same shape as the local harness list.
fn parse_scout(out: &Value) -> Vec<HarnessInfo> {
    let mut list: Vec<HarnessInfo> = json_list(&out["providers"])
        .filter_map(|p| {
            let id = str_of(&p["instance_id"]).trim().to_string();
            if id.is_empty() {
                return None;
            }
            let models: Vec<ModelInfo> = json_list(&p["models"])
                .filter_map(|m| {
                    let slug = str_of(&m["slug"]).trim().to_string();
                    if slug.is_empty() {
                        return None;
                    }
                    let options = json_list(&m["options"])
                        .filter_map(|o| {
                            let oid = str_of(&o["id"]);
                            let choices: Vec<Choice> = json_list(&o["values"])
                                .filter_map(|c| {
                                    let cid = str_of(&c["id"]);
                                    (!cid.is_empty()).then(|| Choice {
                                        label: value_label(&str_of(&c["label"]), &cid),
                                        is_default: c["is_default"].as_bool().unwrap_or(false),
                                        id: cid,
                                    })
                                })
                                .collect();
                            // One value is not a choice.
                            (!oid.is_empty() && choices.len() > 1).then(|| ModelOption {
                                label: option_label(&str_of(&o["label"]), &oid),
                                id: oid,
                                choices,
                            })
                        })
                        .collect();
                    Some(ModelInfo {
                        name: non_empty(str_of(&m["name"]), &slug),
                        slug,
                        options,
                    })
                })
                .collect();
            let mut models = models;
            // Two models with one name ("Auto", "Auto") get their ids.
            let names: Vec<String> = models.iter().map(|m| m.name.clone()).collect();
            for m in &mut models {
                if names.iter().filter(|n| **n == m.name).count() > 1 && m.name != m.slug {
                    m.name = format!("{} ({})", m.name, m.slug);
                }
            }
            let default_model = Some(str_of(&p["default_model"]))
                .filter(|d| models.iter().any(|m| &m.slug == d))
                .or_else(|| models.first().map(|m| m.slug.clone()))
                .unwrap_or_default();
            Some(HarnessInfo {
                name: non_empty(str_of(&p["display_name"]), &provider_display_name(&id)),
                driver: non_empty(str_of(&p["driver"]), &id),
                enabled: p["enabled"].as_bool().unwrap_or(true),
                default_model,
                models,
                id,
            })
        })
        .collect();
    list.sort_by_key(|h| !h.enabled);
    list
}

/// "reasoningEffort" or "optimize_for" → "Reasoning effort", "Optimize for".
fn option_label(label: &str, id: &str) -> String {
    let label = label.trim();
    if !label.is_empty() && label != id {
        return label.to_string();
    }
    let mut words = String::new();
    for (i, ch) in id.chars().enumerate() {
        if ch == '_' || ch == '-' {
            words.push(' ');
        } else if ch.is_uppercase() && i > 0 {
            words.push(' ');
            words.extend(ch.to_lowercase());
        } else {
            words.push(ch);
        }
    }
    capitalize(words.trim())
}

/// The text with its first letter in upper case.
pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A value label as T3 Code shows it: "Extra high" for xhigh, else Title case.
fn value_label(label: &str, id: &str) -> String {
    let label = label.trim();
    if !label.is_empty() && !label.eq_ignore_ascii_case(id) {
        return label.to_string();
    }
    match id {
        "xhigh" => "Extra High".into(),
        _ => capitalize(id),
    }
}

fn non_empty(s: String, fallback: &str) -> String {
    if s.trim().is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

/// "Claude · Haiku 5.5 · Low" from a harness list.
pub fn harness_label_in(infos: &[HarnessInfo], h: &Harness) -> String {
    if h.provider.trim().is_empty() {
        return "Default harness".into();
    }
    let info = infos.iter().find(|i| i.id == h.provider);
    let prov = info
        .map(|i| i.name.clone())
        .unwrap_or_else(|| provider_display_name(&h.provider));
    let model = info
        .and_then(|i| i.models.iter().find(|m| m.slug == h.model))
        .map(|m| m.name.trim_start_matches("Claude ").to_string())
        .unwrap_or_else(|| h.model.clone());
    let mut parts = vec![prov, model];
    if let Some(o) = h.options.iter().find(|o| !o.value.is_empty()) {
        // Same casing as the UI's labels: "Low", not "low".
        parts.push(capitalize(&o.value));
    }
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// One agent turn: start a new thread, or send a message to an existing one.
#[derive(Debug, Clone)]
pub enum TurnTarget {
    Start {
        project_id: String,
        title: String,
        harness: Harness,
        worktree_base: String,
        branch: String,
    },
    Send {
        thread_id: String,
    },
}

impl TurnTarget {
    /// A new thread with no worktree: in "No project" or in a project's folder.
    pub fn scratch(project_id: String, title: String, harness: Harness) -> Self {
        TurnTarget::Start { project_id, title, harness, worktree_base: String::new(), branch: String::new() }
    }

    /// The title of a new thread. Empty for a message to a thread.
    pub fn title(&self) -> String {
        match self {
            TurnTarget::Start { title, .. } => title.clone(),
            TurnTarget::Send { .. } => String::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TurnResult {
    /// 0 = finished, 1 = the run failed, 2 = the agent waits for an answer.
    pub exit_code: i32,
    pub thread_id: String,
    pub reply: String,
    pub error: String,
    pub output: Option<Value>,
}

impl TurnResult {
    /// Why the turn gave no result: its error, else its reply, else `fallback`.
    pub fn why(&self, fallback: &str) -> String {
        [self.error.trim(), self.reply.trim()].into_iter().find(|s| !s.is_empty()).unwrap_or(fallback).to_string()
    }
}

/// Debug log of one CLI call. `ok` says if the exit code is a normal one.
fn trace<A: AsRef<str>>(args: &[A], t0: std::time::Instant, out: &std::process::Output, ok: bool) {
    if !crate::debug::on() {
        return;
    }
    let code = out.status.code().map_or("a signal".to_string(), |c| c.to_string());
    let line = format!("t3 {} → exit {code} in {} ms", crate::debug::args_text(args), crate::debug::ms(t0));
    if ok {
        crate::debug::log("t3", &line);
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let text = if err.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { err };
        crate::debug::error("t3", &format!("{line}\n{}", crate::debug::head(&text, 12)));
    }
}

fn spawn_failed<A: AsRef<str>>(args: &[A], e: &std::io::Error) {
    crate::debug::error("t3", &format!("t3 {} did not start: {e}", crate::debug::args_text(args)));
}

impl T3 {
    pub fn discover() -> Self {
        let home = std::env::var_os("T3CODE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".t3"));
        let cli = find_cli(&home);
        Self { cli: std::sync::Arc::new(std::sync::RwLock::new(cli)), home }
    }

    /// Looks for the CLI again, for example after an install.
    pub fn rediscover(&self) -> PathBuf {
        let cli = find_cli(&self.home);
        if let Ok(mut w) = self.cli.write() {
            *w = cli.clone();
        }
        cli
    }
}

/// The T3 Code CLI path, or the bare name `t3` when no install was found.
pub fn find_cli(home: &Path) -> PathBuf {
    // A desktop app does not get the shell's PATH on macOS, so the usual
    // install folders are tried first. Windows: t3.exe or an npm t3.cmd.
    let user = dirs::home_dir().unwrap_or_default();
    let names: &[&str] = if cfg!(windows) { &["t3.exe", "t3.cmd"] } else { &["t3"] };
    let folders = [
        home.join("bin"),
        user.join(".local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        user.join("AppData/Roaming/npm"),
    ];
    std::env::var_os("T3CODE_CLI_PATH")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| folders.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.exists()))
        .unwrap_or_else(|| PathBuf::from("t3"))
}

impl T3 {
    pub fn cli_path(&self) -> PathBuf {
        self.cli.read().map(|c| c.clone()).unwrap_or_else(|_| PathBuf::from("t3"))
    }

    pub fn userdata(&self) -> PathBuf {
        self.home.join("userdata")
    }

    /// True when the T3 Code server process is alive.
    pub fn server_running(&self) -> bool {
        let Ok(text) = std::fs::read_to_string(self.userdata().join("server-runtime.json")) else {
            return false;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return false;
        };
        match v["pid"].as_u64() {
            Some(pid) if cfg!(target_os = "linux") => Path::new(&format!("/proc/{pid}")).exists(),
            // No /proc: the server runs when its port takes a connection.
            Some(_) => v["port"].as_u64().is_some_and(|port| {
                let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port as u16));
                std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(150)).is_ok()
            }),
            None => false,
        }
    }

    /// True when the T3 Code CLI is a file on this computer.
    pub fn cli_installed(&self) -> bool {
        let p = self.cli_path();
        p.is_absolute() && p.is_file()
    }

    /// Runs the CLI with these arguments and returns its output.
    pub async fn cli(&self, args: &[&str]) -> Result<String> {
        self.run(args).await
    }

    /// Runs the CLI with `input` on stdin and waits until it ends. The caller
    /// traces the end: only it knows which exit codes are good.
    async fn run_piped<A: AsRef<str> + AsRef<std::ffi::OsStr>>(&self, args: &[A], input: &str) -> Result<std::process::Output> {
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .spawn()
            .inspect_err(|e| spawn_failed(args, e))
            .context("Cannot run the T3 Code CLI")?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input.as_bytes()).await?;
        }
        Ok(child.wait_with_output().await?)
    }

    fn command(&self) -> Command {
        let mut c = Command::new(self.cli_path());
        c.current_dir(dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")));
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    async fn run(&self, args: &[&str]) -> Result<String> {
        let t0 = std::time::Instant::now();
        let out = self
            .command()
            .args(args)
            .output()
            .await
            .inspect_err(|e| spawn_failed(args, e))
            .with_context(|| format!("Cannot run the T3 Code CLI at {}", self.cli_path().display()))?;
        trace(args, t0, &out, out.status.success());
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let msg = if err.trim().is_empty() {
                String::from_utf8_lossy(&out.stdout).to_string()
            } else {
                err.to_string()
            };
            bail!(
                "t3 {}: {}",
                args.first().copied().unwrap_or(""),
                first_lines(&msg, 4)
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    // ---------- projects ----------

    /// T3 Code has no `project list` command. Read the server's state
    /// database in read-only mode instead.
    pub fn projects(&self) -> Result<Vec<Project>> {
        let db = self.userdata().join("statev2.sqlite");
        let conn = rusqlite::Connection::open_with_flags(
            &db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("Cannot open {}", db.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        let mut stmt = conn.prepare(
            "SELECT project_id, title, workspace_root FROM projection_projects
             WHERE deleted_at IS NULL AND archived_at IS NULL
             ORDER BY pinned_at IS NULL, updated_at DESC",
        )?;
        let scratch = self.home.join("scratch");
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, root) = row?;
            if Path::new(&root) == scratch {
                continue;
            }
            let is_git = Path::new(&root).join(".git").exists();
            out.push(Project {
                id,
                title,
                root,
                is_git,
            });
        }
        Ok(out)
    }

    /// The "No project" project. Each thread started in it gets its own new
    /// scratch folder, and the agent decides where to work.
    pub fn no_project_id(&self) -> Result<String> {
        let db = self.userdata().join("statev2.sqlite");
        let conn =
            rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .with_context(|| format!("Cannot open {}", db.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        let scratch = self.home.join("scratch").to_string_lossy().to_string();
        conn.query_row(
            "SELECT project_id FROM projection_projects WHERE workspace_root = ?1 AND deleted_at IS NULL LIMIT 1",
            [scratch],
            |r| r.get::<_, String>(0),
        )
        .map_err(|_| anyhow!("T3 Code has no \"No project\" folder yet. Start one thread without a project in T3 Code, then try again."))
    }

    pub async fn branches(&self, root: &str) -> Result<Branches> {
        let git = |args: Vec<&str>| {
            let root = root.to_string();
            let args: Vec<String> = args.into_iter().map(String::from).collect();
            async move {
                let out = Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(&args)
                    .output()
                    .await
                    .ok()?;
                out.status
                    .success()
                    .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
            }
        };
        let list = git(vec![
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)",
            "refs/heads",
        ])
        .await
        .ok_or_else(|| anyhow!("{root} is not a git repository"))?;
        let branches: Vec<String> = list
            .lines()
            .map(String::from)
            .filter(|s| !s.is_empty())
            .collect();
        let remote_default = git(vec!["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
            .await
            .map(|s| s.trim_start_matches("origin/").to_string())
            .filter(|b| branches.contains(b));
        let default = remote_default
            .or_else(|| {
                ["main", "master", "develop"]
                    .iter()
                    .map(|s| s.to_string())
                    .find(|b| branches.contains(b))
            })
            .or_else(|| branches.first().cloned())
            .unwrap_or_else(|| "main".into());
        Ok(Branches { branches, default })
    }

    // ---------- theme ----------

    /// The T3 Code theme the user picked, so Prompt Factory can wear the same colours.
    /// `file` is the theme file for a custom theme; built-in themes have none.
    pub fn theme(&self) -> Value {
        let read = read_json;
        let settings = read(self.userdata().join("settings.json"));
        let client = read(self.userdata().join("client-settings.json"));
        let id = settings["defaultTheme"].as_str().unwrap_or("").to_string();
        // A theme id is a file name; refuse anything that could leave the folder.
        let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let file = if safe { read(self.userdata().join("themes").join(format!("{id}.json"))) } else { Value::Null };
        serde_json::json!({
            "id": id,
            "file": file,
            "fontSans": client["fontFamilySans"].as_str().unwrap_or(""),
            "fontMono": client["fontFamilyCode"].as_str().unwrap_or(""),
        })
    }

    // ---------- harnesses ----------

    /// Lists provider instances and their models, as T3 Code shows them. See `harness_list`.
    pub fn harnesses(&self) -> Vec<HarnessInfo> {
        let read = |name: &str| read_json(self.userdata().join(name));
        let caches = self.home.join("caches");
        harness_list(&read("model-manifest.json"), &read("settings.json"), &|id| read_json(caches.join(format!("{id}.json"))))
    }

    /// "Claude · Haiku 5.5 · Low" for timeline text. `env_id` names a
    /// linked environment; its cached list gives the names there.
    pub fn harness_label(&self, h: &Harness, env_id: &str) -> String {
        if env_id.is_empty() {
            harness_label_in(&self.harnesses(), h)
        } else {
            harness_label_in(
                &cached_env_harness(env_id).map(|c| c.harnesses).unwrap_or_default(),
                h,
            )
        }
    }

    // ---------- linked environments ----------

    /// Environments linked to this T3 Code server (`t3 environment link`).
    /// Agents here can work there through T3's tools.
    pub async fn environments(&self) -> Result<Vec<Environment>> {
        let out = self.run(&["environment", "list", "--json"]).await?;
        let v: Value = serde_json::from_str(out.trim())
            .context("t3 environment list returned bad JSON")?;
        Ok(json_list(&v)
            .map(|e| Environment {
                id: str_of(&e["environmentId"]),
                label: str_of(&e["label"]),
                status: str_of(&e["status"]),
                access: str_of(&e["access"]),
                expires_at: str_of(&e["expiresAt"]),
                urls: json_list(&e["urls"])
                    .filter_map(|u| u.as_str().map(String::from))
                    .collect(),
                last_error: str_of(&e["lastError"]),
            })
            .filter(|e| !e.id.is_empty())
            .collect())
    }

    /// Links another environment. The pairing code goes through stdin
    /// (`--from -`), so it does not show in the process list.
    pub async fn link_environment(&self, url: &str, code: &str, access: &str) -> Result<String> {
        let (url, code) = (url.trim(), code.trim());
        if url.is_empty() || code.is_empty() {
            bail!("Enter the address and the pairing code.");
        }
        if url.contains(char::is_whitespace) || code.contains(char::is_whitespace) {
            bail!("The address and the pairing code cannot contain spaces.");
        }
        let args = ["environment", "link", "--access", access, "--from", "-"];
        let t0 = std::time::Instant::now();
        let out = self.run_piped(&args, &format!("{url} {code}\n")).await?;
        trace(&args, t0, &out, out.status.success());
        // Keep the CLI's sentences; drop its log lines and stack traces.
        let text: String = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('[') && !l.starts_with("at "))
        .collect::<Vec<_>>()
        .join("\n");
        if !out.status.success() {
            bail!("{}", first_lines(&text, 3));
        }
        Ok(first_lines(&text, 2))
    }

    pub async fn unlink_environment(&self, id: &str) -> Result<String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            bail!("Bad environment id.");
        }
        let out = self.run(&["environment", "unlink", id]).await?;
        let mut all = cached_env_harnesses();
        if all.remove(id).is_some() {
            let _ = std::fs::write(env_harness_file(), serde_json::to_string_pretty(&all)?);
        }
        Ok(out)
    }

    /// Reads the harnesses of a linked environment. The CLI cannot list
    /// them, so a short agent turn here calls `orchestrator_capabilities`.
    /// The result goes into a cache.
    pub async fn discover_env_harnesses(
        &self,
        env_id: &str,
        env_label: &str,
        scout: &Harness,
    ) -> Result<EnvHarnesses> {
        let target = TurnTarget::scratch(self.no_project_id()?, format!("Prompt Factory · read harnesses on {env_label}"), scout.clone());
        let res = self
            .run_turn(
                &target,
                &crate::prompts::harnesses_scout(env_id, env_label),
                &crate::prompts::harnesses_schema(),
            )
            .await?;
        let Some(out) = res.output else {
            bail!("Could not read the harnesses on {env_label}: {}", first_lines(&res.why("The agent returned no list."), 3));
        };
        let list = parse_scout(&out);
        if list.is_empty() {
            let err = str_of(&out["error"]);
            bail!(
                "Could not read the harnesses on {env_label}: {}",
                if err.is_empty() { "the list is empty." } else { err.as_str() }
            );
        }
        let v = EnvHarnesses {
            fetched_at: chrono::Utc::now().to_rfc3339(),
            harnesses: list,
        };
        store_env_harnesses(env_id, &v)?;
        Ok(v)
    }

    // ---------- threads ----------

    pub async fn thread_show(&self, id: &str) -> Result<ThreadState> {
        let out = self
            .run(&["thread", "show", "--json", "--messages", "4", id])
            .await?;
        let v: Value = serde_json::from_str(&out).context("t3 thread show returned bad JSON")?;
        let t = &v["thread"];
        let last_assistant = json_list(&v["messages"])
            .rev()
            .find(|m| m["role"].as_str() == Some("assistant"))
            .and_then(|m| m["text"].as_str())
            .unwrap_or_default()
            .to_string();
        Ok(ThreadState {
            id: str_of(&t["threadId"]),
            title: str_of(&t["title"]),
            status: str_of(&t["status"]),
            pending_requests: t["pendingRequestCount"].as_u64().unwrap_or(0),
            latest_run_id: str_of(&t["latestRunId"]),
            active_run_id: str_of(&t["activeRunId"]),
            branch: str_of(&t["branch"]),
            worktree_path: str_of(&t["worktreePath"]),
            link: str_of(&t["link"]),
            last_assistant,
            pull_requests: json_list(&t["pullRequests"])
                .map(|p| ThreadPr {
                    host: str_of(&p["host"]),
                    repository: str_of(&p["repository"]),
                    number: p["number"].as_u64().unwrap_or(0),
                    url: str_of(&p["url"]),
                    state: str_of(&p["state"]),
                })
                .filter(|p| p.number > 0 && !p.repository.is_empty())
                .collect(),
        })
    }

    /// Looks for a new thread by its title every 3 s, at most `tries` times,
    /// until `stop` is true. A thread made more than 90 s before the search
    /// does not count.
    pub async fn find_new_thread(&self, project_id: &str, title: &str, tries: u32, stop: impl Fn() -> bool) -> Option<ThreadSummary> {
        let started = chrono::Utc::now() - chrono::Duration::seconds(90);
        for _ in 0..tries {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if stop() {
                return None;
            }
            let Ok(list) = self.thread_list(project_id).await else { continue };
            let found = list.into_iter().find(|t| {
                t.title == title && chrono::DateTime::parse_from_rfc3339(&t.created_at).map(|d| d >= started).unwrap_or(true)
            });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    pub async fn thread_list(&self, project_id: &str) -> Result<Vec<ThreadSummary>> {
        let out = self
            .run(&["thread", "list", "--json", "--project", project_id])
            .await?;
        let v: Value = serde_json::from_str(&out).context("t3 thread list returned bad JSON")?;
        Ok(json_list(&v)
            .map(|t| ThreadSummary {
                id: str_of(&t["threadId"]),
                title: str_of(&t["title"]),
                created_at: str_of(&t["createdAt"]),
                link: str_of(&t["link"]),
            })
            .collect())
    }

    /// Sends a message and returns at once (no result tracking).
    pub async fn send_no_wait(&self, thread_id: &str, message: &str) -> Result<()> {
        let args = ["thread", "send", "--json", thread_id, "-"];
        let t0 = std::time::Instant::now();
        let out = self.run_piped(&args, message).await?;
        trace(&args, t0, &out, out.status.success());
        if !out.status.success() {
            bail!(
                "t3 thread send: {}",
                first_lines(&String::from_utf8_lossy(&out.stderr), 4)
            );
        }
        Ok(())
    }

    /// Runs one agent turn and waits until it ends. The agent must return
    /// data that matches `schema`; it comes back in `TurnResult::output`.
    pub async fn run_turn(
        &self,
        target: &TurnTarget,
        message: &str,
        schema: &Value,
    ) -> Result<TurnResult> {
        let schema_dir = crate::config::app_data_dir().join("schemas");
        std::fs::create_dir_all(&schema_dir)?;
        let schema_text = serde_json::to_string_pretty(schema)?;
        let schema_path = schema_dir.join(format!("{:016x}.json", fnv1a(schema_text.as_bytes())));
        if !schema_path.exists() {
            std::fs::write(&schema_path, &schema_text)?;
        }
        let schema_arg = schema_path.to_string_lossy().to_string();

        let mut args: Vec<String> = Vec::new();
        match target {
            TurnTarget::Start {
                project_id,
                title,
                harness,
                worktree_base,
                branch,
            } => {
                args.extend(["thread", "start", "--title"].map(String::from));
                args.push(title.clone());
                if !harness.provider.is_empty() && !harness.model.is_empty() {
                    args.extend([
                        "--provider".into(),
                        harness.provider.clone(),
                        "--model".into(),
                        harness.model.clone(),
                    ]);
                    for o in &harness.options {
                        if !o.id.is_empty() && !o.value.is_empty() {
                            args.extend(["--option".into(), format!("{}={}", o.id, o.value)]);
                        }
                    }
                }
                if !worktree_base.is_empty() {
                    args.extend(["--worktree".into(), worktree_base.clone()]);
                    if !branch.is_empty() {
                        args.extend(["--branch".into(), branch.clone()]);
                    }
                }
                args.extend([
                    "--output-schema".into(),
                    schema_arg,
                    "--wait".into(),
                    "--json".into(),
                ]);
                args.extend([project_id.clone(), "-".into()]);
            }
            TurnTarget::Send { thread_id } => {
                args.extend(["thread", "send", "--output-schema"].map(String::from));
                args.push(schema_arg);
                args.extend([
                    "--wait".into(),
                    "--json".into(),
                    thread_id.clone(),
                    "-".into(),
                ]);
            }
        }

        let t0 = std::time::Instant::now();
        crate::debug::log("t3", &format!("t3 {} started ({} message)", crate::debug::args_text(&args), crate::debug::size(message.len())));
        let out = self.run_piped(&args, message).await?;
        let code = out.status.code().unwrap_or(1);
        // 2 = the agent waits for an answer: a normal end of a turn.
        trace(&args, t0, &out, code == 0 || code == 2);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let parsed = stdout
            .lines()
            .rev()
            .find_map(|l| {
                serde_json::from_str::<Value>(l.trim())
                    .ok()
                    .filter(|v| v.is_object())
            })
            .or_else(|| serde_json::from_str::<Value>(stdout.trim()).ok());
        let Some(v) = parsed else {
            let msg = if stderr.trim().is_empty() {
                stdout.to_string()
            } else {
                stderr.to_string()
            };
            bail!("T3 Code CLI failed (exit {code}): {}", first_lines(&msg, 6));
        };
        Ok(TurnResult {
            exit_code: code,
            thread_id: str_of(&v["threadId"]),
            reply: str_of(&v["reply"]),
            error: match &v["error"] {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => other.to_string(),
            },
            output: v.get("output").filter(|o| !o.is_null()).cloned(),
        })
    }
}

/// The harnesses from T3 Code's files:
/// - `caches/<provider>.json`: the models that the provider gives now (T3 Code
///   reads them from the provider and shows them in its model picker).
/// - `userdata/model-manifest.json`: T3 Code's downloaded model list. It marks old
///   models as `legacy`, and it is the list when a provider has no cache yet.
///   It does not have models that a provider adds later.
/// - `userdata/settings.json`: the provider instances, their names and on/off.
///
/// Old (`legacy`) models do not show, but a custom model always does.
fn harness_list(manifest: &Value, settings: &Value, cache_of: &dyn Fn(&str) -> Value) -> Vec<HarnessInfo> {
    let providers = &manifest["manifest"]["providers"];
    let instances = &settings["providerInstances"];
    let mut ids: Vec<String> = vec!["claudeAgent".into(), "codex".into()];
    for src in [providers, instances] {
        for k in src.as_object().into_iter().flat_map(|o| o.keys()) {
            if !ids.contains(k) {
                ids.push(k.clone());
            }
        }
    }
    let mut out = Vec::new();
    for id in ids {
        let inst = &instances[&id];
        let driver = inst["driver"].as_str().unwrap_or(&id).to_string();
        let cache = Some(cache_of(&id)).filter(|c| c.is_object()).unwrap_or_else(|| cache_of(&driver));
        let p = &providers[&driver];
        let enabled = inst["enabled"].as_bool().or(cache["enabled"].as_bool()).unwrap_or(true);
        let name = [&inst["displayName"], &cache["displayName"]]
            .iter()
            .find_map(|v| v.as_str().filter(|s| !s.is_empty()).map(String::from))
            .unwrap_or_else(|| provider_display_name(&driver));
        let legacy: Vec<&str> = json_list(&p["models"])
            .filter(|m| m["status"].as_str().is_some_and(|s| s != "current"))
            .filter_map(|m| m["slug"].as_str())
            .collect();
        let live: Vec<&Value> = json_list(&cache["models"]).collect();
        let mut default_model = String::new();
        let mut models = Vec::new();
        if !live.is_empty() {
            for m in live {
                let slug = str_of(&m["slug"]);
                if slug.is_empty() || (legacy.contains(&slug.as_str()) && m["isCustom"].as_bool() != Some(true)) {
                    continue;
                }
                if m["isDefault"].as_bool() == Some(true) {
                    default_model = slug.clone();
                }
                let options = select_options(&m["capabilities"]["optionDescriptors"]);
                models.push((slug, str_of(&m["name"]), options));
            }
        } else {
            for m in json_list(&p["models"]).filter(|m| m["status"].as_str().is_none_or(|s| s == "current")) {
                let slug = str_of(&m["slug"]);
                if slug.is_empty() {
                    continue;
                }
                let profile = m["profile"].as_str().map_or(&Value::Null, |pr| &p["profiles"][pr]["capabilities"]["optionDescriptors"]);
                models.push((slug, str_of(&m["name"]), select_options(profile)));
            }
        }
        let models: Vec<ModelInfo> = models
            .into_iter()
            .map(|(slug, name, mut options)| {
                if options.is_empty() && driver == "codex" {
                    options.push(codex_effort());
                }
                ModelInfo { name: if name.is_empty() { slug.clone() } else { name }, slug, options }
            })
            .collect();
        if !models.iter().any(|m| m.slug == default_model) {
            default_model = p["defaults"]["chat"]
                .as_str()
                .filter(|d| models.iter().any(|m| m.slug == *d))
                .map(String::from)
                .or_else(|| models.first().map(|m| m.slug.clone()))
                .unwrap_or_default();
        }
        out.push(HarnessInfo { id, name, driver, enabled, default_model, models });
    }
    out.sort_by_key(|h| !h.enabled);
    out
}

/// The `select` options of a model (T3 Code's `optionDescriptors`), for example the reasoning effort.
fn select_options(descriptors: &Value) -> Vec<ModelOption> {
    json_list(descriptors)
        .filter(|d| d["type"].as_str() == Some("select"))
        .map(|d| ModelOption {
            id: str_of(&d["id"]),
            label: d["label"].as_str().unwrap_or("Option").into(),
            choices: json_list(&d["options"])
                .map(|o| Choice { id: str_of(&o["id"]), label: str_of(&o["label"]), is_default: o["isDefault"].as_bool().unwrap_or(false) })
                .collect(),
        })
        .collect()
}

fn codex_effort() -> ModelOption {
    let c = |id: &str, label: &str, d: bool| Choice {
        id: id.into(),
        label: label.into(),
        is_default: d,
    };
    ModelOption {
        id: "reasoningEffort".into(),
        label: "Reasoning".into(),
        choices: vec![
            c("low", "Low", false),
            c("medium", "Medium", true),
            c("high", "High", false),
            c("xhigh", "Extra High", false),
        ],
    }
}

/// The JSON in the file. Null when the file is missing or bad.
fn read_json(path: PathBuf) -> Value {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

fn str_of(v: &Value) -> String {
    v.as_str().map(String::from).unwrap_or_default()
}

fn first_lines(s: &str, n: usize) -> String {
    s.lines()
        .filter(|l| !l.trim().is_empty())
        .take(n)
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn harnesses_follow_the_provider_lists() {
        let effort = json!({ "optionDescriptors": [
            { "id": "effort", "label": "Reasoning", "type": "select", "options": [ { "id": "low", "label": "Low" }, { "id": "high", "label": "High", "isDefault": true } ] },
            { "id": "fastMode", "label": "Fast Mode", "type": "boolean" } ] });
        let manifest = json!({ "manifest": { "providers": {
            "claudeAgent": { "defaults": { "chat": "opus-old" }, "models": [
                { "slug": "opus-new", "status": "current" }, { "slug": "opus-old", "status": "legacy" } ] },
            "codex": { "defaults": { "chat": "gpt-a" }, "models": [
                { "slug": "gpt-a", "name": "GPT A", "status": "current" }, { "slug": "gpt-0", "status": "legacy" } ] } } } });
        let settings = json!({ "providerInstances": {
            "codex": { "driver": "codex", "enabled": false },
            "work": { "driver": "opencode", "displayName": "Work box" } } });
        let caches = json!({
            "claudeAgent": { "enabled": true, "models": [
                { "slug": "opus-new", "name": "Opus New", "isDefault": true, "capabilities": effort },
                { "slug": "fable-new", "name": "Fable New", "capabilities": effort },
                { "slug": "opus-old", "name": "Opus Old" },
                { "slug": "my-model", "name": "Mine", "isCustom": true } ] },
            "codex": { "enabled": false, "models": [] },
            "opencode": { "displayName": "OpenCode", "models": [ { "slug": "oc/x", "name": "X" } ] } });
        let list = harness_list(&manifest, &settings, &|id| caches[id].clone());
        let get = |id: &str| list.iter().find(|h| h.id == id).unwrap();
        // The provider's own list: new models show, old ones do not, custom ones always.
        let c = get("claudeAgent");
        let slugs: Vec<_> = c.models.iter().map(|m| m.slug.as_str()).collect();
        assert_eq!(slugs, ["opus-new", "fable-new", "my-model"]);
        assert_eq!(c.default_model, "opus-new");
        assert_eq!(c.models[0].options.len(), 1);
        assert!(c.models[0].options[0].choices[1].is_default);
        // No models in the cache: the manifest's current models.
        let x = get("codex");
        assert!(!x.enabled);
        assert_eq!(x.models.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(), ["gpt-a"]);
        assert_eq!(x.models[0].options[0].id, "reasoningEffort");
        // An instance reads the cache of its driver, and keeps its own name.
        let w = get("work");
        assert_eq!((w.name.as_str(), w.default_model.as_str(), w.models.len()), ("Work box", "oc/x", 1));
        // Disabled providers go last.
        assert_eq!(list.last().unwrap().id, "codex");
    }

    #[test]
    fn scout_output() {
        let out = json!({
            "providers": [
                { "instance_id": "grok", "display_name": "Grok", "driver": "grok", "enabled": false, "default_model": "", "models": [] },
                { "instance_id": "codex", "display_name": "", "driver": "", "enabled": true, "default_model": "gpt-x",
                  "models": [
                    { "slug": "gpt-6.2-sol", "name": "GPT-6.2 Sol", "options": [
                        { "id": "reasoningEffort", "label": "", "values": [
                            { "id": "low", "label": "Low", "is_default": false },
                            { "id": "high", "label": "", "is_default": true } ] },
                        { "id": "tier", "label": "Tier", "values": [ { "id": "standard", "label": "Standard", "is_default": true } ] },
                        { "id": "empty", "label": "Empty", "values": [] } ] },
                    { "slug": "", "name": "no slug", "options": [] } ] },
                { "instance_id": " ", "display_name": "x", "driver": "x", "enabled": true, "default_model": "", "models": [] }
            ],
            "error": ""
        });
        let list = parse_scout(&out);
        assert_eq!(list.len(), 2);
        let c = &list[0];
        assert_eq!((c.id.as_str(), c.name.as_str(), c.driver.as_str()), ("codex", "Codex", "codex"));
        assert!(c.enabled && list[1].id == "grok" && !list[1].enabled);
        // An unknown default falls back to the first model.
        assert_eq!(c.default_model, "gpt-6.2-sol");
        assert_eq!(c.models.len(), 1);
        let o = &c.models[0].options;
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].label, "Reasoning effort");
        assert_eq!(o[0].choices[1].label, "High");
        assert_eq!(option_label("", "optimize_for"), "Optimize for");
        assert_eq!(value_label("Xhigh", "xhigh"), "Extra High");
        assert!(o[0].choices[1].is_default);

        let h = Harness { provider: "codex".into(), model: "gpt-6.2-sol".into(), options: vec![] };
        assert_eq!(harness_label_in(&list, &h), "Codex · GPT-6.2 Sol");
        assert_eq!(harness_label_in(&list, &Harness::default()), "Default harness");
    }
}
