//! T3 Code client. Two doors to the same running server:
//!
//! - **Read:** T3 Code's MCP endpoint, with a session that can only read
//!   (`orchestration:read`). One list of all threads takes a few milliseconds.
//! - **Write:** the `t3` CLI, the documented way for a program on this
//!   computer. The endpoint refuses a write on a full-access thread, and the
//!   threads of this app are full-access.

use crate::config::Harness;
use crate::store::json_list;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Clone)]
pub struct T3 {
    cli: PathBuf,
    home: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub slug: String,
    pub name: String,
    pub options: Vec<ModelOption>,
}

#[derive(Debug, Clone, Serialize)]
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

fn provider_display_name(id: &str) -> String {
    match id {
        "claudeAgent" => "Claude".into(),
        "codex" => "Codex".into(),
        "opencode" => "OpenCode".into(),
        "cursor" => "Cursor".into(),
        "antigravity" => "Antigravity".into(),
        other => other.to_string(),
    }
}

/// A new thread.
#[derive(Debug, Clone, Default)]
pub struct NewThread {
    pub project: String,
    pub title: String,
    pub agent: Harness,
    /// The branch that the new worktree starts from. Empty: no worktree.
    pub base: String,
    pub branch: String,
}

impl NewThread {
    fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = ["thread", "start", "--json", "--title", &self.title].map(String::from).to_vec();
        let mut flag = |name: &str, v: &str| {
            if !v.is_empty() {
                a.extend([name.to_string(), v.to_string()]);
            }
        };
        if !self.agent.provider.is_empty() && !self.agent.model.is_empty() {
            flag("--provider", &self.agent.provider);
            flag("--model", &self.agent.model);
            for o in self.agent.options.iter().filter(|o| !o.id.is_empty() && !o.value.is_empty()) {
                flag("--option", &format!("{}={}", o.id, o.value));
            }
        }
        if !self.base.is_empty() {
            flag("--worktree", &self.base);
            flag("--branch", &self.branch);
        }
        a.extend([self.project.clone(), "-".into()]);
        a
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
        Self { cli, home }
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
    pub fn cli_path(&self) -> &Path {
        &self.cli
    }

    /// The folder of T3 Code's "No project" threads.
    pub fn scratch(&self) -> PathBuf {
        self.home.join("scratch")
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

    /// Runs the CLI with `input` on stdin and returns its output. The error
    /// is the CLI's own text.
    async fn run<A: AsRef<str> + AsRef<std::ffi::OsStr>>(&self, args: &[A], input: &str) -> Result<String> {
        let t0 = std::time::Instant::now();
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .spawn()
            .inspect_err(|e| spawn_failed(args, e))
            .with_context(|| format!("Cannot run the T3 Code CLI at {}", self.cli_path().display()))?;
        if let Some(mut stdin) = child.stdin.take() {
            // A CLI that ends early closes its input: its exit code says why.
            let _ = stdin.write_all(input.as_bytes()).await;
        }
        let out = child.wait_with_output().await?;
        trace(args, t0, &out, out.status.success());
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("T3 Code: {}", first_lines(if err.trim().is_empty() { &text } else { &err }, 4));
        }
        Ok(text)
    }

    // ---------- threads ----------

    /// Starts a thread and returns its id. Does not wait for the agent.
    pub async fn start(&self, new: &NewThread, message: &str) -> Result<String> {
        let out = self.run(&new.args(), message).await?;
        let id = last_json(&out).map(|v| str_of(&v["threadId"])).unwrap_or_default();
        if id.is_empty() {
            bail!("T3 Code started the thread but gave no id.");
        }
        Ok(id)
    }

    /// Sends a message to a thread. When the thread waits for one answer, the message is the answer.
    pub async fn send(&self, thread: &str, message: &str) -> Result<()> {
        self.run(&["thread", "send", "--json", thread, "-"], message).await.map(|_| ())
    }

    pub async fn settle(&self, thread: &str) -> Result<()> {
        self.run(&["thread", "settle", thread], "").await.map(|_| ())
    }

    pub async fn unsettle(&self, thread: &str) -> Result<()> {
        self.run(&["thread", "unsettle", thread], "").await.map(|_| ())
    }

    /// A thread with its last message, why it failed, and all its pull
    /// requests (the endpoint's list has only the open ones).
    pub async fn show(&self, thread: &str) -> Result<Value> {
        let out = self.run(&["thread", "show", "--json", "--messages", "1", thread], "").await?;
        serde_json::from_str(&out).context("t3 thread show returned bad JSON")
    }

    // ---------- git ----------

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
}

// ---------- MCP ----------

/// How long a session's token lasts. The board opens a new one before that.
const TTL: &str = "30m";

/// A session with T3 Code's MCP endpoint that can only read. The CLI issues
/// it (`t3 auth session issue --subject mcp-client`). The token stays in
/// memory and is never logged; `close` revokes it.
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
                "auth", "session", "issue", "--subject", "mcp-client", "--scope", "orchestration:read", "--ttl", TTL,
                "--label", "Prompt Factory 2", "--json",
            ], "")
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
            "clientInfo": { "name": "prompt-factory-2", "version": env!("CARGO_PKG_VERSION") },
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
    /// the token ends by itself.
    pub async fn close(self) {
        if !self.session.is_empty() {
            let _ = self.http.delete(&self.url).bearer_auth(&self.token).header("Mcp-Session-Id", &self.session).send().await;
        }
        if let Err(e) = self.t3.run(&["auth", "session", "revoke", &self.auth_id], "").await {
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

/// The last line of the output that is a JSON object, else the whole output as JSON.
fn last_json(out: &str) -> Option<Value> {
    let line = out.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok().filter(Value::is_object));
    line.or_else(|| serde_json::from_str(out.trim()).ok())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::HarnessOption;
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
    fn a_start_gives_only_the_flags_that_it_needs() {
        let mut n = NewThread { project: "p1".into(), title: "PAY-1 Fix".into(), branch: "pay-1-fix".into(), ..Default::default() };
        assert_eq!(n.args(), ["thread", "start", "--json", "--title", "PAY-1 Fix", "p1", "-"], "no base: no worktree and no branch");
        n.base = "main".into();
        n.agent = Harness { provider: "codex".into(), model: "gpt".into(), options: vec![HarnessOption { id: "reasoningEffort".into(), value: "high".into() }] };
        let a = n.args();
        assert_eq!(a[5..], ["--provider", "codex", "--model", "gpt", "--option", "reasoningEffort=high", "--worktree", "main", "--branch", "pay-1-fix", "p1", "-"]);
        assert_eq!(last_json("note\n{\"threadId\":\"t1\"}\n").unwrap()["threadId"], "t1");
        assert_eq!(last_json("{\n \"threadId\": \"t2\"\n}").unwrap()["threadId"], "t2");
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
