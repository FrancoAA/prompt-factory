//! T3 Code client. This app drives T3 Code through its `t3` CLI, which talks
//! to the running server. It only reads threads through the MCP endpoint (see
//! `Mcp`): T3 Code refuses a change to a thread with full access there.

use crate::config::{Harness, provider_display_name};
use crate::store::json_list;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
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
    pub archived: bool,
    /// The provider instance and the model of the thread.
    pub provider: String,
    pub model: String,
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
    /// A new turn can go to the thread with this harness: no agent works in
    /// it, it waits for nothing, it is not archived, and it has the same
    /// provider and model (a changed setting gets a new thread).
    pub fn can_take_turn(&self, h: &Harness) -> bool {
        !self.is_busy()
            && self.pending_requests == 0
            && !self.archived
            && (h.provider.is_empty() || h.provider == self.provider)
            && (h.model.is_empty() || h.model == self.model)
    }
    pub fn is_failed(&self) -> bool {
        let s = self.status.to_ascii_lowercase();
        s.contains("fail") || s.contains("error")
    }
    /// The user stopped the last turn. T3 Code has another status ("cancelled")
    /// for a turn that ended because T3 Code closed.
    pub fn is_stopped(&self) -> bool {
        self.status == STOPPED
    }
}

/// T3 Code's status of a turn that the user stopped.
const STOPPED: &str = "interrupted";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub link: String,
}

/// The text with its first letter in upper case.
pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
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
    /// T3 Code's status of the turn: completed | waiting | failed | interrupted | …
    pub status: String,
    pub thread_id: String,
    pub run_id: String,
    pub reply: String,
    pub error: String,
    pub output: Option<Value>,
}

impl TurnResult {
    /// The user stopped the agent in T3 Code.
    pub fn is_stopped(&self) -> bool {
        self.status == STOPPED
    }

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
        // A turn that the user stops ends its wait: the CLI process goes with it.
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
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

    /// "Claude · Haiku 5.5 · Low" for timeline text.
    pub fn harness_label(&self, h: &Harness) -> String {
        harness_label_in(&self.harnesses(), h)
    }

    // ---------- threads ----------

    /// The link of a thread. Empty when there is no thread or T3 Code does not know it.
    pub async fn thread_link(&self, id: &str) -> String {
        if id.is_empty() {
            return String::new();
        }
        self.thread_show(id).await.map(|t| t.link).unwrap_or_default()
    }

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
            archived: t["archived"].as_bool().unwrap_or(false),
            provider: str_of(&t["providerInstanceId"]),
            model: str_of(&t["model"]),
        })
    }

    /// The thread, when a new turn with this harness can go to it (see
    /// `ThreadState::can_take_turn`). None for an empty id or a thread that is gone.
    pub async fn reusable(&self, id: &str, h: &Harness) -> Option<ThreadState> {
        if id.is_empty() {
            return None;
        }
        self.thread_show(id).await.ok().filter(|s| s.can_take_turn(h))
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

    /// Settles the thread, like Settle in T3 Code's sidebar.
    pub async fn settle(&self, thread_id: &str) -> Result<()> {
        self.run(&["thread", "settle", "--json", thread_id]).await.map(|_| ())
    }

    /// Runs one agent turn and waits until it ends. The agent must return
    /// data that matches `schema`; it comes back in `TurnResult::output`.
    ///
    /// A message that the user sends while the agent works is the agent's next
    /// turn. The result must include it, so this waits for that turn too, then
    /// asks for the result.
    pub async fn run_turn(&self, target: &TurnTarget, message: &str, schema: &Value) -> Result<TurnResult> {
        let mut res = self.one_turn(target, message, schema).await?;
        while res.exit_code != 2
            && let Some(end) = self.later_turns(&res).await?
        {
            let done = end.status == "completed";
            res = TurnResult {
                exit_code: if end.pending_requests > 0 { 2 } else { 1 },
                error: if end.is_failed() { "The agent failed on your message. T3 Code shows why.".into() } else { String::new() },
                status: end.status,
                thread_id: end.id,
                run_id: end.latest_run_id,
                reply: end.last_assistant,
                output: None,
            };
            if !done {
                break;
            }
            let thread_id = res.thread_id.clone();
            res = self.one_turn(&TurnTarget::Send { thread_id }, crate::prompts::RESULT_NOW, schema).await?;
        }
        Ok(res)
    }

    /// Waits for the turns that came after this one, and gives the thread's
    /// state when they ended or when the agent waits for the user. None: no turn came after it.
    async fn later_turns(&self, res: &TurnResult) -> Result<Option<ThreadState>> {
        let Ok(mut s) = self.thread_show(&res.thread_id).await else { return Ok(None) };
        if res.run_id.is_empty() || s.latest_run_id.is_empty() || s.latest_run_id == res.run_id {
            return Ok(None);
        }
        while s.is_busy() && s.pending_requests == 0 {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            s = self.thread_show(&res.thread_id).await?;
        }
        Ok(Some(s))
    }

    async fn one_turn(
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
            status: str_of(&v["status"]),
            thread_id: str_of(&v["threadId"]),
            run_id: str_of(&v["runId"]),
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

// ---------- MCP ----------

/// A short session with T3 Code's MCP endpoint, to read a thread's messages and
/// steps (threads.rs): the CLI gives only the messages. The endpoint takes only
/// MCP client sessions, so the CLI issues one (`t3 auth session issue --subject
/// mcp-client`, 5 minutes, read only). The token stays in memory and is never
/// logged; `close` revokes it.
pub struct Mcp {
    t3: T3,
    http: reqwest::Client,
    url: String,
    token: String,
    /// The auth session id, to revoke it.
    auth_id: String,
    /// The MCP session id that the server gave at `initialize`.
    session: String,
    next_id: u64,
}

impl T3 {
    /// The address of the running server, from `userdata/server-runtime.json`.
    fn origin(&self) -> Result<String> {
        let text = std::fs::read_to_string(self.userdata().join("server-runtime.json")).context("T3 Code is not running")?;
        let v: Value = serde_json::from_str(&text).context("T3 Code's server-runtime.json is not JSON")?;
        let origin = str_of(&v["origin"]);
        if origin.is_empty() {
            bail!("T3 Code's server-runtime.json has no origin");
        }
        Ok(origin)
    }

    /// Opens an MCP session with the running server.
    pub async fn mcp(&self) -> Result<Mcp> {
        let url = format!("{}/mcp", self.origin()?.trim_end_matches('/'));
        let out = self
            .run(&[
                "auth", "session", "issue", "--subject", "mcp-client", "--scope", "orchestration:read", "--ttl", "5m", "--label", "Prompt Factory", "--json",
            ])
            .await?;
        let v: Value = serde_json::from_str(out.trim()).map_err(|_| anyhow!("t3 auth session issue did not return JSON"))?;
        let (token, auth_id) = (str_of(&v["token"]), str_of(&v["sessionId"]));
        if token.is_empty() || auth_id.is_empty() {
            bail!("t3 auth session issue returned no session");
        }
        let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build()?;
        let mut m = Mcp { t3: self.clone(), http, url, token, auth_id, session: String::new(), next_id: 0 };
        let init = serde_json::json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "prompt-factory", "version": env!("CARGO_PKG_VERSION") },
        });
        let started = match m.request("initialize", init).await {
            Ok(_) => m.notify("notifications/initialized").await,
            Err(e) => Err(e),
        };
        match started {
            Ok(()) => Ok(m),
            Err(e) => {
                m.close().await;
                Err(e)
            }
        }
    }
}

impl Mcp {
    async fn post(&mut self, body: &Value) -> Result<String> {
        let mut req = self.http.post(&self.url).bearer_auth(&self.token).header("Accept", "application/json, text/event-stream").json(body);
        if !self.session.is_empty() {
            req = req.header("Mcp-Session-Id", &self.session);
        }
        let res = req.send().await.context("Cannot reach T3 Code's MCP endpoint")?;
        if let Some(id) = res.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            self.session = id.to_string();
        }
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            bail!("T3 Code's MCP endpoint answered {status}: {}", first_lines(&text, 3));
        }
        Ok(text)
    }

    async fn notify(&mut self, method: &str) -> Result<()> {
        self.post(&serde_json::json!({ "jsonrpc": "2.0", "method": method })).await.map(|_| ())
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let text = self.post(&serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        let v = rpc_reply(&text, id).ok_or_else(|| anyhow!("T3 Code's MCP endpoint gave no answer to {method}"))?;
        if let Some(e) = v.get("error") {
            bail!("{}", e["message"].as_str().unwrap_or("The MCP request failed"));
        }
        Ok(v["result"].clone())
    }

    /// Calls a T3 Code tool. Its data: the structured content, else the text as JSON.
    pub async fn tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let r = self.request("tools/call", serde_json::json!({ "name": name, "arguments": args })).await?;
        if let Some(e) = tool_error(&r) {
            bail!("{e}");
        }
        if let Some(v) = r.get("structuredContent").filter(|v| !v.is_null()) {
            return Ok(v.clone());
        }
        let text = json_list(&r["content"]).find_map(|c| c["text"].as_str()).unwrap_or_default();
        Ok(serde_json::from_str(text).unwrap_or(Value::Null))
    }

    /// Ends the MCP session and revokes the token. Failures are only logged:
    /// the token ends by itself after 5 minutes.
    pub async fn close(self) {
        if !self.session.is_empty() {
            let _ = self.http.delete(&self.url).bearer_auth(&self.token).header("Mcp-Session-Id", &self.session).send().await;
        }
        if let Err(e) = self.t3.run(&["auth", "session", "revoke", &self.auth_id]).await {
            crate::debug::error("t3", &format!("Could not revoke Prompt Factory's MCP session: {e}"));
        }
    }
}

/// The JSON-RPC answer with this id, from a JSON body or an event stream.
fn rpc_reply(text: &str, id: u64) -> Option<Value> {
    let is_it = |v: &Value| v["id"].as_u64() == Some(id);
    if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
        return is_it(&v).then_some(v);
    }
    text.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(is_it)
}

/// The error text of a tool result with `isError`: the `message` of its JSON
/// text, else the text.
fn tool_error(r: &Value) -> Option<String> {
    if r["isError"].as_bool() != Some(true) {
        return None;
    }
    let text = json_list(&r["content"]).find_map(|c| c["text"].as_str()).unwrap_or("The tool failed").to_string();
    let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["message"].as_str().map(str::to_string));
    Some(msg.unwrap_or(text))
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
        out.push(HarnessInfo { id, name, enabled, default_model, models });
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
    fn a_new_turn_goes_only_to_a_free_thread_with_the_same_model() {
        let h = Harness { provider: "claudeAgent".into(), model: "m1".into(), options: vec![] };
        let free = ThreadState { status: "completed".into(), provider: "claudeAgent".into(), model: "m1".into(), ..Default::default() };
        assert!(free.can_take_turn(&h));
        assert!(free.can_take_turn(&Harness::default()), "the default agent: any model");
        assert!(!ThreadState { active_run_id: "r".into(), ..free.clone() }.can_take_turn(&h), "busy");
        assert!(!ThreadState { pending_requests: 1, ..free.clone() }.can_take_turn(&h), "waits for an approval");
        assert!(!ThreadState { archived: true, ..free.clone() }.can_take_turn(&h), "archived");
        assert!(!ThreadState { model: "m2".into(), ..free.clone() }.can_take_turn(&h), "another model");
        assert!(!ThreadState { provider: "codex".into(), ..free }.can_take_turn(&h), "another provider");
    }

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

        let h = Harness { provider: "codex".into(), model: "gpt-a".into(), options: vec![] };
        assert_eq!(harness_label_in(&list, &h), format!("{} · GPT A", x.name));
        assert_eq!(harness_label_in(&list, &Harness::default()), "Default harness");
    }

    #[test]
    fn mcp_answers_come_from_json_or_an_event_stream() {
        let json = r#"{"jsonrpc":"2.0","id":2,"result":{"ok":true}}"#;
        assert_eq!(rpc_reply(json, 2).unwrap()["result"]["ok"], true);
        assert!(rpc_reply(json, 3).is_none(), "another request's answer");
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/message\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":5,\"result\":{}}\n\n";
        assert!(rpc_reply(sse, 5).is_some());
        assert!(rpc_reply("not json", 1).is_none());
    }

    #[test]
    fn a_tool_error_gives_its_message() {
        // The answer of T3 Code 0.1.15 for a thread that is not there.
        let r = json!({ "content": [{ "type": "text", "text": "{\"_tag\":\"OrchestratorMcpFailure\",\"code\":\"thread_not_found\",\"message\":\"The thread was not found.\"}" }], "isError": true });
        assert_eq!(tool_error(&r).as_deref(), Some("The thread was not found."));
        assert_eq!(tool_error(&json!({ "content": [{ "type": "text", "text": "boom" }], "isError": true })).as_deref(), Some("boom"));
        assert!(tool_error(&json!({ "content": [], "structuredContent": {} })).is_none());
    }
}
