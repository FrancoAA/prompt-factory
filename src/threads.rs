//! The Thread tab of the ticket panel: the agent thread of the card's lane.
//! Prompt Factory reads the thread, sends the user's messages to it and stops
//! it through T3 Code's MCP endpoint, because the CLI cannot stop a turn.
//!
//! A stop interrupts the turn in T3 Code, then ends Prompt Factory's wait for
//! that turn (`stoppable`), so the run shows "Stopped" at once.

use crate::engine::{self, Agent, Phase, S};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// The items that one read gets: the newest ones.
const ITEMS: u32 = 60;
/// The longest text of one item. A longer message continues in T3 Code.
const ITEM_CHARS: u32 = 3000;
/// The MCP token lasts 5 minutes: a new session after 4.
const SESSION: Duration = Duration::from_secs(240);

// ---------------------------------------------------------------- stop handles

/// The turns that the user can stop now, by handle.
static STOPS: LazyLock<Mutex<HashMap<String, Arc<Notify>>>> = LazyLock::new(Default::default);

/// The handle of a run's implementation or QA turn.
pub fn run_handle(key: &str) -> String {
    format!("run:{key}")
}

/// The handle of a stage or action turn.
pub fn log_handle(id: &str) -> String {
    format!("log:{id}")
}

/// Waits for the turn, or until the user stops it: then the result is an
/// error and the CLI process that waited ends.
pub async fn stoppable<T>(handle: &str, turn: impl Future<Output = Result<T>>) -> Result<T> {
    let stop = Arc::new(Notify::new());
    STOPS.lock().unwrap().insert(handle.to_string(), stop.clone());
    let res = tokio::select! {
        r = turn => r,
        _ = stop.notified() => Err(anyhow!("Stopped by you.")),
    };
    let mut map = STOPS.lock().unwrap();
    // A newer turn with the same handle keeps its own.
    if map.get(handle).is_some_and(|s| Arc::ptr_eq(s, &stop)) {
        map.remove(handle);
    }
    res
}

/// True when Prompt Factory waits for this turn now.
fn waits(handle: &str) -> bool {
    STOPS.lock().unwrap().contains_key(handle)
}

/// Ends the wait for the turn.
fn signal(handle: &str) {
    if let Some(s) = STOPS.lock().unwrap().get(handle) {
        s.notify_one();
    }
}

// ---------------------------------------------------------------- MCP

/// Calls a T3 Code tool. One session serves many calls (the panel reads every
/// few seconds); a call that fails on an old session tries once more on a new one.
async fn tool(sh: &S, name: &str, args: Value) -> Result<Value> {
    let mut slot = sh.mcp.lock().await;
    let mut fresh = false;
    if slot.as_ref().is_none_or(|(_, at)| at.elapsed() > SESSION) {
        if let Some((old, _)) = slot.take() {
            tauri::async_runtime::spawn(old.close());
        }
        *slot = Some((sh.t3.mcp().await.context("Could not open an MCP session with T3 Code")?, Instant::now()));
        fresh = true;
    }
    let first = slot.as_mut().unwrap().0.tool(name, args.clone()).await;
    if first.is_ok() || fresh {
        return first;
    }
    if let Some((old, _)) = slot.take() {
        tauri::async_runtime::spawn(old.close());
    }
    *slot = Some((sh.t3.mcp().await.context("Could not open an MCP session with T3 Code")?, Instant::now()));
    slot.as_mut().unwrap().0.tool(name, args).await
}

// ---------------------------------------------------------------- ownership

/// What a thread is to the card.
#[derive(Debug, PartialEq)]
enum Owner {
    /// The run's implementation or QA agent.
    Agent(Agent),
    /// The run's finding reviewer: the panel reads it only.
    Reviewer,
    /// A stage or action run (its log id).
    Step(String),
}

/// The thread `id` of the card: one of its run's threads, or the thread of one
/// of its stage or action runs (the running one first).
fn owner(sh: &S, key: &str, id: &str) -> Option<Owner> {
    if id.is_empty() {
        return None;
    }
    if let Some(r) = sh.get_run(key) {
        let is = |t: &Option<engine::ThreadRef>| t.as_ref().is_some_and(|t| t.id == id);
        if is(&r.impl_thread) {
            return Some(Owner::Agent(Agent::Implement));
        }
        if is(&r.qa_thread) {
            return Some(Owner::Agent(Agent::Qa));
        }
        if is(&r.review_thread) {
            return Some(Owner::Reviewer);
        }
    }
    let log = sh.action_runs.lock().unwrap();
    let mine: Vec<_> = log.iter().filter(|r| r.key == key && r.thread == id).collect();
    mine.iter().rev().find(|r| r.state == "running").or(mine.last()).map(|r| Owner::Step(r.id.clone()))
}

// ---------------------------------------------------------------- read

/// The thread as the panel shows it.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    pub id: String,
    pub link: String,
    /// A turn runs now.
    pub busy: bool,
    /// When the running turn started.
    pub started: String,
    /// The agent waits for an approval in T3 Code.
    pub approval: bool,
    /// The thread has older items than these.
    pub earlier: bool,
    pub items: Vec<Item>,
}

/// One step of the thread.
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// T3 Code's item id.
    pub id: String,
    /// sent (a message to the agent) | agent (its answer) | tool (one step)
    pub kind: &'static str,
    /// The UI icon of a tool step.
    pub icon: &'static str,
    /// A tool step: what it did ("Ran", "Edited").
    pub verb: String,
    /// A message's text, or a tool step's target (a command, a file).
    pub text: String,
    /// The text continues in T3 Code.
    pub cut: bool,
    pub failed: bool,
    pub at: String,
}

pub async fn read(sh: &S, key: &str, id: &str) -> Result<ThreadView> {
    owner(sh, key, id).ok_or_else(|| anyhow!("This is not a thread of {key}."))?;
    let v = tool(sh, "t3_thread_read", json!({ "threadId": id, "view": "activity", "limit": ITEMS, "maxCharsPerItem": ITEM_CHARS })).await?;
    Ok(view(&v))
}

fn view(v: &Value) -> ThreadView {
    let t = &v["thread"];
    let active = t["activeRunId"].as_str().unwrap_or_default();
    let started = crate::store::json_list(&v["recentRuns"])
        .find(|r| !active.is_empty() && r["runId"].as_str() == Some(active))
        .and_then(|r| r["startedAt"].as_str().or(r["requestedAt"].as_str()))
        .unwrap_or_default();
    let root = t["worktreePath"].as_str().unwrap_or_default();
    ThreadView {
        id: t["threadId"].as_str().unwrap_or_default().into(),
        link: t["link"].as_str().unwrap_or_default().into(),
        busy: !active.is_empty(),
        started: started.into(),
        approval: t["pendingRequestCount"].as_u64().unwrap_or(0) > 0,
        earlier: v["earlierPosition"].is_number() || v["hasMore"].as_bool() == Some(true),
        items: crate::store::json_list(&v["items"]).filter_map(|it| item(it, root)).collect(),
    }
}

/// One item of `t3_thread_read`, for the panel. None: not shown (the agent's thinking).
fn item(it: &Value, root: &str) -> Option<Item> {
    let s = |k: &str| it[k].as_str().unwrap_or_default();
    let text = s("text");
    let failed = matches!(s("status"), "failed" | "error" | "declined");
    let at = s("updatedAt").to_string();
    let msg = |kind| Item { kind, text: text.trim().to_string(), cut: it["textTruncated"].as_bool() == Some(true), failed, at: at.clone(), ..Default::default() };
    let step = |icon, verb: &str, target: &str| Item { kind: "tool", icon, verb: verb.to_string(), text: target_text(target, root), failed, at: at.clone(), ..Default::default() };
    let first = text.lines().next().unwrap_or_default();
    let mut x = match s("type") {
        "user_message" => msg("sent"),
        "assistant_message" => msg("agent"),
        "reasoning" => return None,
        "command_execution" if !s("title").is_empty() => step("terminal", s("title"), ""),
        "command_execution" => step("terminal", "Ran", first.trim_start_matches("$ ")),
        "file_change" => step("pencil", "Changed", first),
        "dynamic_tool" => tool_step(text, root, failed, at)?,
        other => step("zap", if s("title").is_empty() { other } else { s("title") }, first),
    };
    x.id = s("itemId").to_string();
    Some(x)
}

/// A tool call: `{"toolName": …, "input": {…}}`, cut when long.
fn tool_step(text: &str, root: &str, failed: bool, at: String) -> Option<Item> {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let name = v["toolName"].as_str().map(str::to_string).or_else(|| {
        // A cut text is not JSON: find the name in it.
        let i = text.find("\"toolName\"")?;
        let rest = &text[i + 10..];
        let rest = &rest[rest.find('"')? + 1..];
        Some(rest[..rest.find('"')?].to_string())
    })?;
    let input = &v["input"];
    let arg = |k: &str| input[k].as_str().unwrap_or_default();
    let any = || input.as_object().and_then(|o| o.values().find_map(|x| x.as_str())).unwrap_or_default();
    let (icon, verb, target) = match name.as_str() {
        "ToolSearch" | "TodoWrite" => return None,
        "Read" => ("file", "Read", arg("file_path")),
        "Edit" | "MultiEdit" | "NotebookEdit" => ("pencil", "Edited", arg("file_path")),
        "Write" => ("pencil", "Wrote", arg("file_path")),
        "Bash" => ("terminal", "Ran", arg("command")),
        "Grep" | "Glob" => ("search", "Searched", arg("pattern")),
        "WebSearch" => ("globe", "Searched the web", arg("query")),
        "WebFetch" => ("globe", "Read", arg("url")),
        "Agent" | "Task" => ("bot", "Started a subagent", arg("description")),
        n => ("zap", n.rsplit("__").next().unwrap_or(n), any()),
    };
    Some(Item { kind: "tool", icon, verb: verb.to_string(), text: target_text(target, root), failed, at, ..Default::default() })
}

/// One line, with paths in the worktree relative to it, and the home folder as ~.
fn target_text(t: &str, root: &str) -> String {
    let mut t = t.lines().next().unwrap_or_default().trim().to_string();
    if !root.is_empty() {
        t = t.replace(&format!("{}/", root.trim_end_matches('/')), "");
    }
    if let Some(home) = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).filter(|h| h.len() > 1) {
        t = t.replace(&home, "~");
    }
    crate::stats::head_chars(&t, 200)
}

// ---------------------------------------------------------------- send

/// Sends the user's message to the thread. To the run's agent when it does
/// not work: a turn that Prompt Factory waits for (an answer, or "continue").
/// Else the message steers the running turn, or starts a turn in T3 Code.
pub async fn send(sh: &S, key: &str, id: &str, text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Write a message first.");
    }
    let who = owner(sh, key, id).ok_or_else(|| anyhow!("This is not a thread of {key}."))?;
    if let Owner::Agent(agent) = who
        && let Some(run) = sh.get_run(key)
    {
        let talk = if matches!(run.phase, Phase::NeedsInput | Phase::Stopped) { run.waiting_on } else { Agent::Implement };
        if agent == talk && !sh.is_live(key) && !matches!(run.phase, Phase::Implementing | Phase::Qa) {
            return engine::answer(sh, key, text).await;
        }
    }
    tool(sh, "t3_thread_send", json!({ "threadId": id, "message": text, "mode": "auto" })).await.context("Could not send the message to T3 Code")?;
    if matches!(who, Owner::Agent(_)) {
        sh.event_detail(key, "answer", "You sent a message to the agent", text.to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------- stop

/// Stops the agent of the thread: the run's implementation or QA agent, or a
/// stage or action. Its work stays; the card waits for the user.
pub async fn stop(sh: &S, key: &str, id: &str) -> Result<()> {
    match owner(sh, key, id) {
        Some(Owner::Agent(agent)) => stop_agent(sh, key, agent, id).await,
        Some(Owner::Step(log_id)) => stop_step(sh, &log_id, id).await,
        _ => bail!("Prompt Factory cannot stop this thread. Stop it in T3 Code."),
    }
}

async fn stop_agent(sh: &S, key: &str, agent: Agent, id: &str) -> Result<()> {
    let run = sh.run_of(key)?;
    let works = matches!((run.phase, agent), (Phase::Implementing, Agent::Implement) | (Phase::Qa, Agent::Qa));
    if !works {
        bail!("The agent does not work now.");
    }
    let handle = run_handle(key);
    // Live, but not in this turn: a short step (the push, the finding review).
    if sh.is_live(key) && !waits(&handle) {
        bail!("Prompt Factory does a short step now. Try again in a moment.");
    }
    // Stopped first, so the end of the turn changes nothing (see handle_result).
    let before = run.phase;
    sh.update(key, |r| {
        r.waiting_on = agent;
        r.set_phase(Phase::Stopped);
    });
    if let Err(e) = interrupt(sh, id).await {
        sh.update(key, |r| {
            if r.phase == Phase::Stopped {
                r.set_phase(before);
            }
        });
        return Err(e);
    }
    sh.update(key, |r| {
        r.pending = None;
        r.event("stop", if agent == Agent::Qa { "You stopped the QA agent" } else { "You stopped the agent" });
    });
    signal(&handle);
    Ok(())
}

async fn stop_step(sh: &S, log_id: &str, id: &str) -> Result<()> {
    let set = |state: &str, detail: &str, finished: String| {
        if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == log_id) {
            r.state = state.into();
            r.detail = detail.into();
            r.finished = finished;
        }
        crate::actions::save_log(sh);
        sh.emit();
    };
    let running = sh.action_runs.lock().unwrap().iter().any(|r| r.id == log_id && r.state == "running");
    if !running {
        bail!("The step does not work now.");
    }
    set("stopped", "Stopped by you.", crate::actions::now());
    if let Err(e) = interrupt(sh, id).await {
        set("running", "", String::new());
        return Err(e);
    }
    signal(&log_handle(log_id));
    Ok(())
}

async fn interrupt(sh: &S, id: &str) -> Result<()> {
    tool(sh, "t3_thread_interrupt", json!({ "threadId": id, "reason": "Stopped in Prompt Factory" })).await.context("Could not stop the agent in T3 Code")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_shows_messages_and_one_line_steps() {
        let v = json!({
            "thread": { "threadId": "t1", "link": "https://x/t1", "activeRunId": "r2", "worktreePath": "/w/app", "pendingRequestCount": 0 },
            "recentRuns": [{ "runId": "r1", "startedAt": "2026-12-10T10:00:00Z" }, { "runId": "r2", "startedAt": "2026-12-10T11:00:00Z" }],
            "earlierPosition": 4,
            "items": [
                { "type": "user_message", "itemId": "i1", "text": "Fix the bug.", "textTruncated": true, "status": "completed" },
                { "type": "reasoning", "text": "Hmm." },
                { "type": "command_execution", "text": "$ cargo test\nok", "status": "failed" },
                { "type": "command_execution", "title": "Workspace ready", "text": "$ Preparing workspace" },
                { "type": "file_change", "text": "/w/app/src/a.rs\nChanged." },
                { "type": "dynamic_tool", "text": "{\"toolName\":\"Edit\",\"input\":{\"file_path\":\"/w/app/src/b.rs\"}}" },
                { "type": "dynamic_tool", "text": "{\"toolName\":\"ToolSearch\",\"input\":{}}" },
                { "type": "dynamic_tool", "text": "{\"toolName\": \"mcp__t3__t3_thread_read\", \"input\": {\"threadId\": \"abc\", \"x\": " },
                { "type": "assistant_message", "text": " Done. " }
            ]
        });
        let t = view(&v);
        assert!(t.busy && t.earlier && !t.approval);
        assert_eq!(t.started, "2026-12-10T11:00:00Z");
        let lines: Vec<(&str, &str, &str, bool)> = t.items.iter().map(|i| (i.kind, i.verb.as_str(), i.text.as_str(), i.failed)).collect();
        assert_eq!(
            lines,
            [
                ("sent", "", "Fix the bug.", false),
                ("tool", "Ran", "cargo test", true),
                ("tool", "Workspace ready", "", false),
                ("tool", "Changed", "src/a.rs", false),
                ("tool", "Edited", "src/b.rs", false),
                ("tool", "t3_thread_read", "", false),
                ("agent", "", "Done.", false),
            ]
        );
        assert!(t.items[0].cut);
        assert_eq!(t.items[0].id, "i1");
        // An idle thread.
        let idle = view(&json!({ "thread": { "threadId": "t1", "activeRunId": null }, "items": [] }));
        assert!(!idle.busy && !idle.earlier && idle.started.is_empty());
    }

    #[tokio::test]
    async fn a_stop_ends_the_wait() {
        let h = log_handle("test-stop");
        let turn = async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok::<_, anyhow::Error>(1)
        };
        let waiter = tokio::spawn(async move { stoppable(&log_handle("test-stop"), turn).await });
        while !waits(&h) {
            tokio::task::yield_now().await;
        }
        signal(&h);
        let res = tokio::time::timeout(Duration::from_secs(5), waiter).await.unwrap().unwrap();
        assert_eq!(res.unwrap_err().to_string(), "Stopped by you.");
        assert!(!waits(&h));
        // A turn that ends by itself gives its result.
        assert_eq!(stoppable("log:other", async { Ok::<_, anyhow::Error>(7) }).await.unwrap(), 7);
    }
}
