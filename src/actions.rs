//! Custom lane actions (Settings → Actions): an agent with the user's prompt,
//! a shell command, or a webhook. Lanes run them when a card enters; the
//! ticket panel can run one by hand. Every run goes in a short log.

use crate::config::{ActionKind, CustomAction, Vault, app_data_dir, load_secret};
use crate::engine::{self, Run, S};
use crate::jira::Ticket;
use crate::prompts;
use crate::t3::{TurnResult, TurnTarget};
use crate::store::json_list;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;

/// The log keeps this many runs.
const KEEP: usize = 200;

/// One run of a lane step or a custom action.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ActionRun {
    pub id: String,
    pub key: String,
    /// The board of the lane that ran it.
    pub board: String,
    /// The custom action id, or a built-in step id.
    pub action: String,
    pub name: String,
    /// agent | shell | webhook | comment | stage
    pub kind: String,
    /// The lane name. Empty for a run by hand.
    pub lane: String,
    /// running | ok | failed | input (the agent waits for an answer in T3 Code)
    /// | waits (a stage outcome that waits for the user) | stopped (by the user)
    pub state: String,
    pub started: String,
    pub finished: String,
    /// The result: the agent's summary, the end of the command output, or the HTTP answer.
    pub detail: String,
    /// The agent thread in T3 Code.
    pub link: String,
    /// Its thread id. The next run of the same step on the card can go to it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thread: String,
    /// A readiness check's verdict: can a developer agent implement the ticket now?
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
    /// A readiness check found that the code already does what the ticket asks.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub already_done: bool,
    /// When not ready: what the reporter must give.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// The user's answers to `missing`, in the same order. Empty text: no answer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<String>,
    /// A stage's outcome name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outcome: String,
    /// A stage's result fields, as the agent gave them.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub result: Value,
    /// The user dismissed a stage run that failed or asked a question. The log keeps it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cleared: bool,
    /// A stage's effects for this result (see stages.rs and effects.rs).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectRun>,
    /// The merge request that a stage looked at, with the head commit then.
    /// Its effects comment on this one, not on the card's MR at send time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mr: Option<crate::gitlab::MergeRequest>,
}

/// One effect of a stage result.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct EffectRun {
    /// The stage's effect id.
    pub effect: String,
    /// asks (waits for the user to choose and click) | sending | done | failed | skipped
    pub state: String,
    /// The list items that went out.
    pub sent: Vec<SentItem>,
    /// Why the last send failed, item by item.
    pub error: String,
}

/// A list item that an effect sent.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SentItem {
    /// The item's place in the list (0 = first).
    pub item: usize,
    /// The comment or the issue: a web link.
    pub link: String,
    /// What to show: a Jira key, or "file:line".
    pub label: String,
}

/// The questions of readiness checks that the user answered in Prompt Factory, for
/// the ticket, oldest first: (question, answer). A question asked again keeps
/// its newest answer.
pub fn user_answers(sh: &S, key: &str) -> Vec<(String, String)> {
    let log = sh.action_runs.lock().unwrap();
    let mut out: Vec<(String, String)> = Vec::new();
    for r in log.iter().filter(|r| r.key == key) {
        for (q, a) in r.missing.iter().zip(&r.answers) {
            if a.trim().is_empty() {
                continue;
            }
            out.retain(|(x, _)| x != q);
            out.push((q.clone(), a.trim().to_string()));
        }
    }
    out
}

/// Saves the user's answers to a readiness check's questions. Then, if asked,
/// adds them to Jira as a comment and runs the check again (in the background).
pub async fn answer(sh: &S, key: &str, run_id: &str, answers: Vec<String>, check_again: bool, to_jira: bool) -> Result<()> {
    let (action, name, pairs) = {
        let mut log = sh.action_runs.lock().unwrap();
        let r = log
            .iter_mut()
            .find(|r| r.id == run_id && r.key == key)
            .ok_or_else(|| anyhow!("The check is gone from the action log. Run it again."))?;
        if r.missing.is_empty() {
            bail!("This check has no questions.");
        }
        let mut a: Vec<String> = answers.into_iter().map(|x| x.trim().chars().take(4_000).collect()).collect();
        a.resize(r.missing.len(), String::new());
        r.answers = a;
        let pairs: Vec<(String, String)> =
            r.missing.iter().cloned().zip(r.answers.iter().cloned()).filter(|(_, a)| !a.is_empty()).collect();
        (r.action.clone(), r.name.clone(), pairs)
    };
    save_log(sh);
    sh.emit();
    if to_jira && !pairs.is_empty() {
        let text = format!(
            "Answers to the questions from {name}{}:\n{}",
            if sh.config().git.attribution { " (given in Prompt Factory)" } else { "" },
            pairs.iter().map(|(q, a)| format!("- {q}\n  {a}")).collect::<Vec<_>>().join("\n")
        );
        engine::add_note(sh, key, &text).await?;
    }
    if check_again {
        run_by_hand(sh, key, &action)?;
    }
    Ok(())
}

pub(crate) fn log_path() -> std::path::PathBuf {
    app_data_dir().join("action-runs.json")
}

/// The saved log. Runs that were at work when Prompt Factory stopped have no waiter now.
pub fn load_log() -> Vec<ActionRun> {
    let mut log: Vec<ActionRun> = crate::store::load_json(&log_path());
    for r in log.iter_mut().filter(|r| r.state == "running") {
        r.state = "failed".into();
        r.finished = now();
        r.detail = "Prompt Factory stopped before the action finished.".into();
    }
    crate::effects::recover(&mut log);
    log
}

pub(crate) fn save_log(sh: &S) {
    // Write while the lock is held: else a save with an older copy can end last.
    crate::store::save_json(&log_path(), &*sh.action_runs.lock().unwrap());
}

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(crate) fn begin(sh: &S, key: &str, action: &str, name: &str, kind: &str, mv: &Moving) -> String {
    let lane = if mv.by_hand { "" } else { mv.lane.as_str() };
    let id = format!("{}-{}", chrono::Utc::now().timestamp_millis(), fastrand());
    crate::debug::log("action", &format!("{key}: {kind} action {name:?} started{}", if lane.is_empty() { " by hand".to_string() } else { format!(" in lane {lane}") }));
    {
        let mut log = sh.action_runs.lock().unwrap();
        log.push(ActionRun {
            id: id.clone(),
            key: key.into(),
            board: mv.board.clone(),
            action: action.into(),
            name: name.into(),
            kind: kind.into(),
            lane: lane.into(),
            state: "running".into(),
            started: now(),
            ..Default::default()
        });
        // The oldest runs go first, but a stage result that waits for the user stays.
        let mut extra = log.len().saturating_sub(KEEP);
        log.retain(|r| {
            if extra > 0 && r.state != "waits" {
                extra -= 1;
                return false;
            }
            true
        });
    }
    save_log(sh);
    sh.emit();
    id
}

/// The run's thread: its id and link. An empty value keeps the old one.
pub(crate) fn set_thread(sh: &S, id: &str, thread: &str, link: &str) {
    if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == id) {
        if !thread.is_empty() {
            r.thread = thread.into();
        }
        if !link.is_empty() {
            r.link = link.into();
        }
    }
    sh.emit();
}

/// The first line of a message to the thread of an earlier run.
pub(crate) const AGAIN: &str = "This is a new run of this step on the card. Work from this message: the card can have changed since your last run.\n\n";

/// The thread of the last run of this step on the card (the stage on this
/// board, or the custom action), when a new turn with this harness can go to it.
/// It is set as the run's thread now, so the log links to it while the agent works.
pub(crate) async fn reuse_thread(sh: &S, log_id: &str, key: &str, board: Option<&str>, action: &str, h: &crate::config::Harness) -> Option<String> {
    let last = sh
        .action_runs
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|r| r.id != log_id && r.key == key && r.action == action && board.is_none_or(|b| r.board == b) && !r.thread.is_empty())
        .map(|r| r.thread.clone())?;
    let t = sh.t3.reusable(&last, h).await?;
    set_thread(sh, log_id, &t.id, &t.link);
    Some(t.id)
}

fn set_verdict(sh: &S, id: &str, ready: bool, already_done: bool, missing: Vec<String>) {
    if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == id) {
        // "Already done" wins: there is nothing to implement and nothing to ask.
        r.already_done = already_done;
        r.ready = Some(ready && !already_done);
        r.missing = if ready || already_done { Vec::new() } else { missing };
    }
}

pub(crate) fn finish(sh: &S, id: &str, state: &str, detail: String, link: String) {
    if let Some(r) = sh.action_runs.lock().unwrap().iter().find(|r| r.id == id) {
        let line = format!("{}: action {:?} {state}{}", r.key, r.name, if detail.trim().is_empty() { String::new() } else { format!("\n{}", crate::debug::head(&detail, 12)) });
        if state == "ok" || state == "waits" { crate::debug::log("action", &line) } else { crate::debug::error("action", &line) }
    }
    if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == id) {
        r.finished = now();
        // The user stopped it: the end of the turn does not change that.
        if r.state != "stopped" {
            r.state = state.into();
            r.detail = detail.trim().to_string();
        }
        if !link.is_empty() {
            r.link = link;
        }
    }
    save_log(sh);
    sh.emit();
}

/// A small random number for unique log ids (no extra crate).
pub(crate) fn fastrand() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    h.finish() as u32
}

// ---------------------------------------------------------------- context

/// Where the card goes, and from where. For a run by hand both are the current lane.
#[derive(Debug, Clone, Default)]
pub struct Moving {
    /// The board of the lane.
    pub board: String,
    pub lane: String,
    pub from: String,
    /// Run from the ticket panel, not by a move.
    pub by_hand: bool,
    /// A notification runs it (notices.rs): what happened. Else empty.
    pub message: String,
}

impl Moving {
    /// A run by hand from the ticket panel: in the lane where the card is now.
    pub fn by_hand(sh: &S, board: &crate::config::Board, key: &str) -> Moving {
        let lane_id = engine::ticket_lane(sh, &board.id, key);
        let name = board.lane(&lane_id).map(|l| l.name.clone()).unwrap_or_default();
        Moving { board: board.id.clone(), lane: name.clone(), from: name, by_hand: true, message: String::new() }
    }
}

/// Placeholders that actions add to the ticket placeholders of the prompts.
pub const PLACEHOLDERS: &[(&str, &str)] = &[
    ("status", "The Jira status after the move."),
    ("lane", "The lane the card entered."),
    ("from_lane", "The lane the card came from."),
    ("message", "What happened. Only when a notification runs the action, else empty."),
    ("branch", "The agent's branch. Empty when no agent worked on the ticket."),
    ("base_branch", "The branch the agent's work started from."),
    ("worktree", "The folder of the agent's worktree."),
    ("repository", "The repository the agent changed."),
    ("machine", "The machine where the agents work: \"this machine\"."),
    ("developer_summary", "The developer agent's summary of its work."),
    ("qa_summary", "The QA agent's summary."),
    ("mr_url", "The link to the merge request. Empty when there is none."),
    ("mr_branch", "The source branch of the merge request."),
    ("mr_target", "The target branch of the merge request."),
    ("mr_author", "The author of the merge request."),
    ("mr_project", "The GitLab project of the merge request, for example group/app."),
];

/// Everything an action can know about the ticket, by name.
pub(crate) struct Context {
    pub ticket: Ticket,
    pub run: Option<Run>,
    /// The card's merge request: its run's, one that GitLab search found, or its source's.
    pub mr: Option<crate::gitlab::MergeRequest>,
    pub vars: Vec<(&'static str, String)>,
    /// The user's answers to earlier readiness questions.
    pub answers: Vec<(String, String)>,
}

impl Context {
    pub fn get(&self, name: &str) -> &str {
        self.vars.iter().find(|(k, _)| *k == name).map_or("", |(_, v)| v.as_str())
    }

    /// Prompt Factory's own JSON of the ticket: the webhook body and `$HANDOFF_JSON`.
    fn payload(&self, action: &str) -> Value {
        let v = |k: &str| self.get(k).to_string();
        json!({
            "event": if self.get("message").is_empty() { "lane.enter" } else { "notification" },
            "message": v("message"),
            "action": action,
            "ticket": {
                "key": self.ticket.key,
                "summary": self.ticket.summary,
                "url": self.ticket.url,
                "status": self.ticket.status,
                "type": self.ticket.issue_type,
                "priority": self.ticket.priority,
                "project": self.ticket.project_name,
                "labels": self.ticket.labels,
                "components": self.ticket.components,
            },
            "lane": v("lane"),
            "fromLane": v("from_lane"),
            "agent": self.run.as_ref().map(|_| json!({
                "branch": v("branch"),
                "baseBranch": v("base_branch"),
                "worktree": v("worktree"),
                "repository": v("repository"),
                "machine": v("machine"),
                "developerSummary": v("developer_summary"),
                "qaSummary": v("qa_summary"),
                "mergeRequest": v("mr_url"),
            })),
        })
    }
}

pub(crate) async fn context(sh: &S, key: &str, mv: &Moving) -> Result<Context> {
    let (ticket, comments) = engine::ticket_and_comments(sh, key).await?;
    let run = sh.get_run(key);
    let mut vars = prompts::ticket_vars(&ticket, &comments);
    let r = run.clone().unwrap_or_default();
    let thread = r.impl_thread.clone().unwrap_or_default();
    let branch = r.work_branch();
    vars.extend([
        ("status", ticket.status.clone()),
        ("lane", mv.lane.clone()),
        ("from_lane", mv.from.clone()),
        ("message", mv.message.clone()),
        ("branch", branch),
        ("base_branch", r.base_branch.clone()),
        ("worktree", thread.worktree_path),
        ("repository", r.project_root.clone()),
        (
            "machine",
            if run.is_none() { String::new() } else { "this machine".into() },
        ),
        ("developer_summary", r.impl_summary.clone()),
        ("qa_summary", r.qa_summary),
    ]);
    let mr = engine::ticket_mr(sh, key);
    let m = mr.clone().unwrap_or_default();
    vars.extend([
        ("mr_url", m.web_url.clone()),
        ("mr_branch", m.source_branch.clone()),
        ("mr_target", m.target_branch.clone()),
        ("mr_author", m.author.clone()),
        ("mr_project", m.project_path),
    ]);
    let answers = user_answers(sh, key);
    Ok(Context { ticket, run, mr, vars, answers })
}

// ---------------------------------------------------------------- running

/// Runs a custom action for a ticket and waits until it ends. The result goes
/// in the log; an error is only for "could not start".
pub async fn run(sh: &S, key: &str, action: &CustomAction, mv: &Moving) {
    let kind = match action.kind {
        ActionKind::Agent => "agent",
        ActionKind::Shell => "shell",
        ActionKind::Webhook => "webhook",
    };
    let busy = is_running(sh, key, &action.id);
    let id = begin(sh, key, &action.id, &action.name, kind, mv);
    if busy {
        finish(sh, &id, "failed", "Skipped: this action was still running for the ticket.".into(), String::new());
        return;
    }
    let ctx = match context(sh, key, mv).await {
        Ok(c) => c,
        Err(e) => {
            finish(sh, &id, "failed", format!("Could not read the ticket: {e}"), String::new());
            return;
        }
    };
    let (state, detail, link) = match action.kind {
        ActionKind::Shell => shell(action, &ctx).await,
        ActionKind::Webhook => webhook(action, &ctx).await,
        ActionKind::Agent => agent(sh, &id, action, &ctx).await,
    };
    finish(sh, &id, state, detail.clone(), link.clone());
    if action.kind == ActionKind::Agent && action.post_comment && state == "ok" && !detail.trim().is_empty() {
        let missing = sh
            .action_runs
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.missing.clone())
            .unwrap_or_default();
        let questions = if missing.is_empty() {
            String::new()
        } else {
            format!("\n\nInformation needed before the work can start:\n{}", missing.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n"))
        };
        let credit = if sh.config().git.attribution { " (Prompt Factory action)" } else { "" };
        let text = format!("{}{credit}\n\n{}{questions}{}", action.name, detail.trim(), if link.is_empty() { String::new() } else { format!("\n\nAgent thread: {link}") });
        let res = engine::add_note(sh, key, &text).await;
        if let Err(e) = res {
            if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == id) {
                r.detail.push_str(&format!("\n\nCould not add the Jira comment: {e}"));
            }
            save_log(sh);
            sh.emit();
        }
    }
}

/// The built-in comment step, with placeholders, in the same log.
pub async fn comment(sh: &S, key: &str, text: &str, mv: &Moving) {
    let id = begin(sh, key, crate::config::step::COMMENT, "Jira comment", "comment", mv);
    let res: Result<()> = async {
        let ctx = context(sh, key, mv).await?;
        let body = prompts::render(text, &ctx.vars);
        engine::add_note(sh, key, body.trim()).await
    }
    .await;
    match res {
        Ok(()) => finish(sh, &id, "ok", String::new(), String::new()),
        Err(e) => finish(sh, &id, "failed", e.to_string(), String::new()),
    }
}

/// The values for the shell command, as environment variables.
fn env_vars(ctx: &Context, action: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = [
        "key", "summary", "url", "status", "type", "priority", "project", "labels", "components",
        "lane", "from_lane", "branch", "base_branch", "worktree", "repository", "machine", "mr_url", "message",
    ]
    .iter()
    .map(|k| (format!("HANDOFF_{}", k.to_uppercase()), ctx.get(k).to_string()))
    .collect();
    out.push(("HANDOFF_JSON".into(), ctx.payload(action).to_string()));
    out
}

pub const SHELL_VARS: &[&str] = &[
    "HANDOFF_KEY", "HANDOFF_SUMMARY", "HANDOFF_URL", "HANDOFF_STATUS", "HANDOFF_TYPE", "HANDOFF_PRIORITY",
    "HANDOFF_PROJECT", "HANDOFF_LABELS", "HANDOFF_COMPONENTS", "HANDOFF_LANE", "HANDOFF_FROM_LANE",
    "HANDOFF_BRANCH", "HANDOFF_BASE_BRANCH", "HANDOFF_WORKTREE", "HANDOFF_REPOSITORY", "HANDOFF_MACHINE",
    "HANDOFF_MR_URL", "HANDOFF_MESSAGE", "HANDOFF_JSON",
];

fn expand_home(p: &str) -> std::path::PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| "/".into());
    match p.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => p.into(),
    }
}

/// The end of a long text: the last lines are where errors are.
fn tail(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.len() <= max {
        return s.to_string();
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &s[start..])
}

async fn shell(a: &CustomAction, ctx: &Context) -> (&'static str, String, String) {
    if a.command.trim().is_empty() {
        return ("failed", "The action has no command. Add one in Settings → Actions.".into(), String::new());
    }
    // The folder: the action's own, else the agent's worktree on this machine, else home.
    let local_tree = ctx
        .run
        .as_ref()
        .map(|_| ctx.get("worktree"))
        .filter(|w| !w.is_empty() && std::path::Path::new(w).is_dir());
    let dir = if !a.folder.trim().is_empty() {
        expand_home(a.folder.trim())
    } else if let Some(w) = local_tree {
        w.into()
    } else {
        dirs::home_dir().unwrap_or_else(|| "/".into())
    };
    if !dir.is_dir() {
        return ("failed", format!("The folder {} does not exist.", dir.display()), String::new());
    }
    // Windows has no `sh`: the command runs in cmd.exe there.
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").raw_arg(&a.command);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c").arg(&a.command);
        c
    };
    cmd.current_dir(&dir)
        .envs(env_vars(ctx, &a.id))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return ("failed", format!("Could not start the command: {e}"), String::new()),
    };
    let pid = child.id();
    let limit = Duration::from_secs(u64::from(a.timeout_minutes.max(1)) * 60);
    match tokio::time::timeout(limit, child.wait_with_output()).await {
        Ok(Ok(out)) => {
            let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.trim().is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(err.trim());
            }
            let text = tail(&text, 3_000);
            match out.status.code() {
                Some(0) => ("ok", text, String::new()),
                Some(c) => ("failed", format!("Exit code {c}.{}{text}", if text.is_empty() { "" } else { "\n" }), String::new()),
                None => ("failed", format!("The command was stopped by a signal.\n{text}"), String::new()),
            }
        }
        Ok(Err(e)) => ("failed", format!("The command failed: {e}"), String::new()),
        Err(_) => {
            // Stop the whole process group, not only `sh`.
            #[cfg(unix)]
            if let Some(pid) = pid {
                let _ = std::process::Command::new("kill").args(["-TERM", &format!("-{pid}")]).status();
            }
            // Elsewhere `kill_on_drop` stops the shell.
            #[cfg(not(unix))]
            let _ = pid;
            ("failed", format!("Stopped after {} minute(s) (the time limit).", a.timeout_minutes.max(1)), String::new())
        }
    }
}

/// A placeholder value inside a JSON string: escaped, without the quotes.
fn json_inner(s: &str) -> String {
    let q = serde_json::to_string(s).unwrap_or_default();
    q[1..q.len() - 1].to_string()
}

/// The body of a webhook: Prompt Factory's own JSON, or the action's body
/// with the placeholders in. Err: why it is not JSON, and the text after the
/// placeholders went in.
fn webhook_body(a: &CustomAction, ctx: &Context) -> std::result::Result<Value, (String, String)> {
    if a.body.trim().is_empty() {
        return Ok(ctx.payload(&a.id));
    }
    let vars: Vec<(&str, String)> = ctx.vars.iter().map(|(k, v)| (*k, json_inner(v))).collect();
    let text = prompts::render(&a.body, &vars);
    serde_json::from_str::<Value>(&text).map_err(|e| (format!("The body is not valid JSON after the placeholders go in: {e}"), text))
}

/// The address, or why the action has none.
fn webhook_url(a: &CustomAction) -> std::result::Result<&str, String> {
    let url = a.url.trim();
    if url.starts_with("https://") || url.starts_with("http://") {
        Ok(url)
    } else {
        Err("The action has no http:// or https:// address. Add one in Settings → Actions.".into())
    }
}

/// The secret header and its value: the `typed` value (not saved yet), else
/// the keyring. None: the action has no secret header. Err: no value.
fn webhook_secret(a: &CustomAction, typed: Option<&str>) -> std::result::Result<Option<(String, String)>, String> {
    if a.secret_header.trim().is_empty() {
        return Ok(None);
    }
    let value = typed.filter(|v| !v.trim().is_empty()).map(|v| v.trim().to_string()).or_else(|| load_secret(Vault::Action, &a.id));
    match value {
        Some(v) => Ok(Some((a.secret_header.trim().to_string(), v))),
        None => Err(format!("No value is saved for the {} header. Add it in Settings → Actions.", a.secret_header.trim())),
    }
}

/// Sends the POST. Returns the HTTP status and the end of the answer.
async fn webhook_send(url: &str, body: &Value, secret: Option<&(String, String)>, test: bool) -> std::result::Result<(u16, String), String> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().map_err(|e| e.to_string())?;
    let mut req = http.post(url).json(body).header("User-Agent", "prompt-factory/0.1");
    if let Some((name, value)) = secret {
        req = req.header(name.as_str(), value.as_str());
    }
    if test {
        req = req.header("X-Prompt-Factory-Test", "true");
    }
    let res = req.send().await.map_err(|e| format!("The request failed: {e}"))?;
    let code = res.status().as_u16();
    let text = res.text().await.unwrap_or_default();
    Ok((code, tail(&text, 1_500)))
}

async fn webhook(a: &CustomAction, ctx: &Context) -> (&'static str, String, String) {
    let url = match webhook_url(a) {
        Ok(u) => u,
        Err(e) => return ("failed", e, String::new()),
    };
    let body = match webhook_body(a, ctx) {
        Ok(b) => b,
        Err((e, _)) => return ("failed", e, String::new()),
    };
    let secret = match webhook_secret(a, None) {
        Ok(s) => s,
        Err(e) => return ("failed", e, String::new()),
    };
    match webhook_send(url, &body, secret.as_ref(), false).await {
        Ok((code, text)) => {
            let detail = format!("HTTP {code}{}", if text.trim().is_empty() { String::new() } else { format!("\n{text}") });
            (if (200..300).contains(&code) { "ok" } else { "failed" }, detail, String::new())
        }
        Err(e) => ("failed", e, String::new()),
    }
}

/// What a webhook test shows: the request for a real ticket and, after a send, the answer.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WebhookTest {
    pub url: String,
    /// The body as it goes out (formatted JSON). When it is not JSON: the text after the placeholders went in.
    pub body: String,
    /// The request headers. The secret header's value is hidden.
    pub headers: Vec<(String, String)>,
    /// Why the webhook cannot send. Empty: it can.
    pub error: String,
    /// The HTTP status of a test send. 0: nothing was sent.
    pub status: u16,
    pub response: String,
}

/// Builds the action's request for the ticket, as a lane would send it now
/// (the ticket's lane is the lane it enters). With `send`, it also sends it,
/// with the header `X-Prompt-Factory-Test: true`. The action can be one that
/// is not saved yet; `secret` is a header value that is typed but not saved.
pub async fn test_webhook(sh: &S, a: &CustomAction, key: &str, send: bool, secret: Option<String>) -> Result<WebhookTest> {
    let b = sh.board(&sh.board_of(key));
    let mv = Moving::by_hand(sh, &b, key);
    let ctx = context(sh, key, &mv).await.map_err(|e| anyhow!("Could not read {key}: {e}"))?;
    let mut t = WebhookTest { url: a.url.trim().to_string(), ..Default::default() };
    let mut problems = Vec::new();
    if let Err(e) = webhook_url(a) {
        problems.push(e);
    }
    let body = match webhook_body(a, &ctx) {
        Ok(v) => {
            t.body = serde_json::to_string_pretty(&v).unwrap_or_default();
            Some(v)
        }
        Err((e, text)) => {
            t.body = text;
            problems.push(e);
            None
        }
    };
    t.headers = vec![("Content-Type".into(), "application/json".into()), ("User-Agent".into(), "prompt-factory/0.1".into())];
    let secret = match webhook_secret(a, secret.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            problems.push(e);
            None
        }
    };
    if let Some((name, _)) = &secret {
        t.headers.push((name.clone(), "•••••• (hidden)".into()));
    }
    t.error = problems.join("\n");
    if send && t.error.is_empty() {
        t.headers.push(("X-Prompt-Factory-Test".into(), "true".into()));
        match webhook_send(&t.url, body.as_ref().unwrap_or(&Value::Null), secret.as_ref(), true).await {
            Ok((code, text)) => {
                t.status = code;
                t.response = text;
            }
            Err(e) => t.error = e,
        }
    }
    Ok(t)
}

/// What the agent must know besides the user's prompt.
fn agent_message(a: &CustomAction, ctx: &Context) -> String {
    let mut s = prompts::render(&a.prompt, &ctx.vars);
    if !prompts::uses(&a.prompt, "ticket") && !prompts::uses(&a.prompt, "key") {
        s.push_str(&format!("\n\nJira ticket: {} — {} ({})\n", ctx.get("key"), ctx.get("summary"), ctx.get("url")));
    }
    if ctx.run.is_some() {
        s.push_str("\n## Where the ticket's work is\n");
        for (label, k) in [
            ("Branch", "branch"),
            ("Base branch", "base_branch"),
            ("Repository", "repository"),
            ("Worktree", "worktree"),
            ("Merge request", "mr_url"),
        ] {
            let v = ctx.get(k);
            if !v.is_empty() {
                s.push_str(&format!("- {label}: {v}\n"));
            }
        }
        s.push_str("Work in that worktree (or on that branch) when the task is about the code.\n");
    }
    s.push_str(&prompts::answers_block(&ctx.answers));
    if a.readiness {
        s.push_str(prompts::READINESS);
    }
    s.push_str("\n## Report\nWhen you finish, return what you did and the result in `summary`.\n");
    s
}

async fn agent(sh: &S, log_id: &str, a: &CustomAction, ctx: &Context) -> (&'static str, String, String) {
    if a.prompt.trim().is_empty() {
        return ("failed", "The action has no prompt. Add one in Settings → Actions.".into(), String::new());
    }
    let cfg = sh.config();
    let key = ctx.get("key").to_string();
    let title = format!("{key} · {}", a.name);
    let message = agent_message(a, ctx);
    let project_id = match sh.t3.no_project_id() {
        Ok(id) => id,
        Err(e) => return ("failed", e.to_string(), String::new()),
    };
    let harness = if a.harness.provider.is_empty() { cfg.agents.implement.clone() } else { a.harness.clone() };
    let reuse = if a.new_thread { None } else { reuse_thread(sh, log_id, &key, None, &a.id, &harness).await };
    let (target, message) = match reuse {
        Some(thread_id) => (TurnTarget::Send { thread_id }, format!("{AGAIN}{message}")),
        None => (TurnTarget::scratch(project_id.clone(), title, harness), message),
    };
    let schema = prompts::action_schema(a.readiness);
    let res = match logged_turn(sh, log_id, &target, project_id, &message, &schema).await {
        Ok(r) => r,
        Err(e) => return ("failed", e.to_string(), String::new()),
    };
    let out = res.output.clone().unwrap_or(Value::Null);
    let link = sh.t3.thread_link(&res.thread_id).await;
    if a.readiness
        && res.exit_code == 0
        && let Some(ready) = out["ready"].as_bool()
    {
        let missing = json_list(&out["missing"])
            .filter_map(|m| m.as_str().map(|m| m.trim().to_string()))
            .filter(|m| !m.is_empty())
            .collect();
        let already_done = out["already_done"].as_bool().unwrap_or(false);
        set_verdict(sh, log_id, ready, already_done, missing);
    }
    let (state, detail) = turn_state(res, &out);
    (state, detail, link)
}

/// Runs the agent turn. While the agent works, the log shows the link of its
/// new thread. Then the log keeps the thread's id.
pub(crate) async fn logged_turn(sh: &S, log_id: &str, target: &TurnTarget, project_id: String, message: &str, schema: &Value) -> Result<TurnResult> {
    let finder = matches!(target, TurnTarget::Start { .. }).then(|| {
        let (sh2, id2, title) = (sh.clone(), log_id.to_string(), target.title());
        tauri::async_runtime::spawn(async move {
            if let Some(t) = sh2.t3.find_new_thread(&project_id, &title, 40, || false).await {
                set_thread(&sh2, &id2, &t.id, &t.link);
            }
        })
    });
    let res = crate::threads::stoppable(&crate::threads::log_handle(log_id), sh.t3.run_turn(target, message, schema)).await;
    if let Some(f) = finder {
        f.abort();
    }
    if let Ok(r) = &res {
        set_thread(sh, log_id, &r.thread_id, "");
    }
    res
}

/// The log state for the turn's exit code ("ok", "input" or "failed") and its text.
pub(crate) fn turn_state(res: TurnResult, out: &Value) -> (&'static str, String) {
    let summary = out["summary"].as_str().map(str::to_string).unwrap_or_else(|| res.reply.trim().to_string());
    match res.exit_code {
        0 => ("ok", summary),
        2 => ("input", if summary.is_empty() { "The agent waits for your answer.".into() } else { summary }),
        _ => ("failed", if res.error.is_empty() { summary } else { res.error }),
    }
}

/// True when the action (or stage) runs now for the ticket.
pub(crate) fn is_running(sh: &S, key: &str, action: &str) -> bool {
    sh.action_runs.lock().unwrap().iter().any(|r| r.key == key && r.action == action && r.state == "running")
}

/// Runs a custom action by hand from the ticket panel, in the background.
pub fn run_by_hand(sh: &S, key: &str, action_id: &str) -> Result<()> {
    let cfg = sh.config();
    let action = cfg
        .action(action_id)
        .cloned()
        .ok_or_else(|| anyhow!("The action is gone. It may have been deleted in Settings → Actions."))?;
    if is_running(sh, key, &action.id) {
        bail!("{} is still running for {key}.", action.name);
    }
    let mv = Moving::by_hand(sh, &sh.board(&sh.board_of(key)), key);
    let (sh, key) = (sh.clone(), key.to_string());
    tauri::async_runtime::spawn(async move {
        run(&sh, &key, &action, &mv).await;
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webhook_body_is_json_or_says_why_not() {
        let ctx = Context {
            ticket: Ticket { key: "PF-1".into(), summary: "Say \"hi\"".into(), ..Default::default() },
            run: None,
            mr: None,
            vars: vec![("key", "PF-1".into()), ("summary", "Say \"hi\"".into())],
            answers: vec![],
        };
        let a = |body: &str| CustomAction { id: "hook".into(), kind: ActionKind::Webhook, body: body.into(), ..Default::default() };
        // Quotes in a value stay inside the JSON string.
        let v = webhook_body(&a(r#"{"text": "{{key}}: {{summary}}"}"#), &ctx).unwrap();
        assert_eq!(v["text"], "PF-1: Say \"hi\"");
        // No body: Prompt Factory's own JSON.
        assert_eq!(webhook_body(&a(""), &ctx).unwrap()["ticket"]["key"], "PF-1");
        // Not JSON: the reason and the text after the placeholders.
        let (why, text) = webhook_body(&a(r#"{"text": {{key}}}"#), &ctx).unwrap_err();
        assert!(why.starts_with("The body is not valid JSON"), "{why}");
        assert_eq!(text.trim_end(), r#"{"text": PF-1}"#);
        assert!(webhook_url(&CustomAction { url: "hooks.example.com".into(), ..a("") }).is_err());
        assert!(webhook_url(&CustomAction { url: " https://hooks.example.com/x ".into(), ..a("") }).is_ok());
        // A typed value wins over the keyring, which is not read then.
        let h = CustomAction { secret_header: "Authorization".into(), ..a("") };
        assert_eq!(webhook_secret(&h, Some(" Bearer x ")).unwrap(), Some(("Authorization".into(), "Bearer x".into())));
        assert_eq!(webhook_secret(&a(""), Some("x")).unwrap(), None);
    }

    #[test]
    fn json_values_are_escaped() {
        assert_eq!(json_inner("a \"b\"\nc"), "a \\\"b\\\"\\nc");
        let vars = vec![("summary", json_inner("Fix \"login\""))];
        let body = prompts::render(r#"{"text": "{{summary}}"}"#, &vars);
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["text"], "Fix \"login\"");
    }

    #[test]
    fn tail_keeps_the_end() {
        assert_eq!(tail("short", 10), "short");
        assert_eq!(tail("0123456789abc", 3), "…abc");
        assert_eq!(tail("ééééé", 3), "…é");
    }
}
