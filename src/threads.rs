//! The Thread tab of the ticket panel: the agent thread of the card's lane.
//! Prompt Factory reads the thread through T3 Code's MCP endpoint, and sends the
//! user's messages to it with the CLI. It cannot stop an agent: T3 Code refuses
//! that to other programs for a thread with full access, so the user stops it there.

use crate::engine::{self, Agent, Phase, S};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The items that one read gets: the newest ones.
const ITEMS: u32 = 60;
/// The longest text of one item. A longer message continues in T3 Code.
const ITEM_CHARS: u32 = 3000;
/// The MCP token lasts 5 minutes: a new session after 4.
const SESSION: Duration = Duration::from_secs(240);

// ---------------------------------------------------------------- MCP

/// Closes the old session, if there is one, and opens a new one.
async fn reopen(sh: &S, slot: &mut Option<(crate::t3::Mcp, Instant)>) -> Result<()> {
    if let Some((old, _)) = slot.take() {
        tauri::async_runtime::spawn(old.close());
    }
    *slot = Some((sh.t3.mcp().await.context("Could not open an MCP session with T3 Code")?, Instant::now()));
    Ok(())
}

/// Calls a T3 Code tool. One session serves many calls (the panel reads every
/// few seconds); a call that fails on an old session tries once more on a new one.
async fn tool(sh: &S, name: &str, args: Value) -> Result<Value> {
    let mut slot = sh.mcp.lock().await;
    let fresh = slot.as_ref().is_none_or(|(_, at)| at.elapsed() > SESSION);
    if fresh {
        reopen(sh, &mut slot).await?;
    }
    let first = slot.as_mut().unwrap().0.tool(name, args.clone()).await;
    if first.is_ok() || fresh {
        return first;
    }
    reopen(sh, &mut slot).await?;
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
    /// A stage or action run.
    Step,
}

/// The thread `id` of the card: one of its run's threads, or the thread of one
/// of its stage or action runs.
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
    log.iter().any(|r| r.key == key && r.thread == id).then_some(Owner::Step)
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
    /// The messages that the agent did not read yet: its next turns.
    pub waiting: usize,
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
        waiting: crate::store::json_list(&v["recentRuns"]).filter(|r| r["status"].as_str() == Some("queued")).count(),
        earlier: v["earlierPosition"].is_number() || v["hasMore"].as_bool() == Some(true),
        items: crate::store::json_list(&v["items"]).filter_map(|it| item(it, root)).collect(),
    }
}

/// One item of `t3_thread_read`, for the panel. None: not shown (the agent's
/// thinking, and T3 Code's own steps).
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
        "reasoning" | "checkpoint" | "run_interrupt_request" => return None,
        "run_interrupt_result" => step("stop", "Stopped in T3 Code", ""),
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
/// Else the message is the thread's next turn (see `T3::run_turn`).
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
    sh.t3.send_no_wait(id, text).await.context("Could not send the message to T3 Code")?;
    if matches!(who, Owner::Agent(_)) {
        sh.event_detail(key, "answer", "You sent a message to the agent", text.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_shows_messages_and_one_line_steps() {
        let v = json!({
            "thread": { "threadId": "t1", "link": "https://x/t1", "activeRunId": "r2", "worktreePath": "/w/app", "pendingRequestCount": 0 },
            "recentRuns": [{ "runId": "r1", "startedAt": "2026-12-10T10:00:00Z" }, { "runId": "r2", "startedAt": "2026-12-10T11:00:00Z" }, { "runId": "r3", "status": "queued" }],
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
                { "type": "assistant_message", "text": " Done. " },
                { "type": "run_interrupt_request", "title": "Interrupt requested", "text": "Stopped by user" },
                { "type": "run_interrupt_result", "title": "Interrupted", "text": "Stopped by user" },
                { "type": "checkpoint", "text": "[]" }
            ]
        });
        let t = view(&v);
        assert!(t.busy && t.earlier && !t.approval);
        assert_eq!(t.waiting, 1);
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
                ("tool", "Stopped in T3 Code", "", false),
            ]
        );
        assert!(t.items[0].cut);
        assert_eq!(t.items[0].id, "i1");
        // An idle thread.
        let idle = view(&json!({ "thread": { "threadId": "t1", "activeRunId": null }, "items": [] }));
        assert!(!idle.busy && !idle.earlier && idle.started.is_empty());
    }
}
