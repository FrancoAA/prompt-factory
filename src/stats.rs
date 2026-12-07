//! Stats and Optimize: real numbers from the runs, from T3 Code and from the
//! agents' own logs.
//!
//! - Tasks: the runs (runs.json), the runs that were forgotten or started again
//!   (stats-history.json), and the lane actions (action-runs.json).
//! - Agent steps: every T3 thread on this machine whose title starts with
//!   "<KEY> · " (Prompt Factory names its threads so). One step per turn.
//! - Tokens: T3 Code's `turnTokenUsage` of each turn, read-only from its state
//!   database. It is the sum of the requests of the turn, the same numbers as
//!   the agent's log.
//! - Steps on a linked machine: only their coordinator thread is here. T3 Code
//!   gives no token numbers of the other machine's threads.
//! - Digest (Optimize): the agent's log (Claude Code `~/.claude/projects`,
//!   Codex `~/.codex/sessions`): the context size of each request, the tool
//!   results, the files read again, the compactions.

use crate::config::{Config, Harness, app_data_dir, write_atomic};
use crate::engine::{Phase, Run, S};
use crate::t3::TurnTarget;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// ---------------------------------------------------------------- model

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsData {
    pub tasks: Vec<Task>,
    /// USD per million tokens, by model (from T3 Code's price list).
    pub rates: BTreeMap<String, Rate>,
    pub generated_at: String,
    /// Why some numbers are missing (no T3 database, and so on).
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    pub input: f64,
    pub cache_write: f64,
    pub cache_read: f64,
    pub output: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub key: String,
    pub summary: String,
    /// done | qa | work | wait | failed | none (lane actions only)
    pub state: String,
    pub started: String,
    pub done_at: Option<String>,
    pub mr: Option<MrInfo>,
    pub rounds: u32,
    /// The linked machine where the agents worked. Empty: this machine.
    pub environment: String,
    /// The run was forgotten or started again; its numbers come from the history.
    pub archived: bool,
    pub steps: Vec<Step>,
    /// The board of the run. Empty: a run from before boards (the first board).
    #[serde(skip)]
    pub board: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MrInfo {
    pub iid: u64,
    pub state: String,
    pub url: String,
    /// When Prompt Factory first saw the merge request.
    pub at: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// implement | qa | review | action
    pub kind: String,
    /// The action's name for `action`.
    pub name: String,
    pub round: u32,
    /// The turn in its thread, from 1.
    pub turn: u32,
    pub thread_id: String,
    pub link: String,
    pub model: String,
    /// Claude | Codex | …
    pub harness: String,
    pub started: String,
    pub finished: String,
    pub minutes: f64,
    /// Input tokens that the cache did not cover.
    pub input: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub output: u64,
    /// This thread only drives an agent on a linked machine.
    pub coordinator: bool,
    /// T3 Code had the numbers of this turn.
    pub counted: bool,
}

// ---------------------------------------------------------------- history

fn history_path() -> PathBuf {
    app_data_dir().join("stats-history.json")
}

fn load_history() -> Vec<Run> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Keeps a short copy of a run that goes away (forgotten, or started again),
/// so the stats keep its numbers. The tokens stay in T3 Code.
pub fn archive(run: &Run) {
    let mut r = run.clone();
    for e in &mut r.events {
        e.text = head_chars(&e.text, 300);
        e.detail = head_chars(&e.detail, 300);
        e.items.truncate(3);
        for i in &mut e.items {
            *i = head_chars(i, 300);
        }
    }
    r.finding_info.clear();
    r.notes.clear();
    r.findings.clear();
    r.question.clear();
    r.impl_summary = head_chars(&r.impl_summary, 300);
    r.qa_summary = head_chars(&r.qa_summary, 300);
    let mut list = load_history();
    list.retain(|h| !(h.key == r.key && h.created_at == r.created_at));
    list.push(r);
    if let Ok(text) = serde_json::to_vec(&list) {
        let _ = write_atomic(&history_path(), &text);
    }
}

fn head_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n).collect();
    out.push('…');
    out
}

// ---------------------------------------------------------------- T3 database

/// One thread of a task, with its turns.
#[derive(Debug, Clone)]
struct Thread {
    id: String,
    title: String,
    created_at: String,
    turns: Vec<Turn>,
}

#[derive(Debug, Clone)]
struct Turn {
    ordinal: u32,
    started: String,
    finished: String,
    model: String,
    usage: Option<Value>,
}

fn open_db(sh: &S) -> Result<rusqlite::Connection> {
    let db = sh.t3.userdata().join("statev2.sqlite");
    let conn = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("Cannot open T3 Code's database {}", db.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(3))?;
    Ok(conn)
}

/// The threads whose title starts with "<KEY> · ", for each key in `keys`.
fn threads_by_key(conn: &rusqlite::Connection, keys: &HashSet<String>) -> Result<HashMap<String, Vec<Thread>>> {
    let mut stmt = conn.prepare(
        "SELECT thread_id, title, created_at FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND title LIKE '% · %'",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let mut out: HashMap<String, Vec<Thread>> = HashMap::new();
    for row in rows {
        let (id, title, created_at) = row?;
        let Some((key, _)) = title.split_once(" · ") else { continue };
        if !keys.contains(key) {
            continue;
        }
        out.entry(key.to_string()).or_default().push(Thread {
            id,
            title,
            created_at,
            turns: vec![],
        });
    }
    let mut turns = conn.prepare(
        "SELECT ordinal, started_at, completed_at, payload_json FROM orchestration_v2_projection_provider_turns
         WHERE thread_id = ?1 ORDER BY ordinal",
    )?;
    for list in out.values_mut() {
        for t in list.iter_mut() {
            let rows = turns.query_map([&t.id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (ordinal, started, finished, payload) = row?;
                let v: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
                t.turns.push(Turn {
                    ordinal: ordinal.max(0) as u32,
                    started: started.unwrap_or_default(),
                    finished: finished.unwrap_or_default(),
                    model: v["model"].as_str().unwrap_or_default().to_string(),
                    usage: v.get("turnTokenUsage").filter(|u| u.is_object()).cloned(),
                });
            }
        }
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    }
    Ok(out)
}

/// What a thread title says about its step.
struct Kind {
    kind: &'static str,
    name: String,
    round: u32,
    coordinator: bool,
}

fn kind_of(title: &str, key: &str, actions: &[String]) -> Kind {
    let rest = title.strip_prefix(&format!("{key} · ")).unwrap_or(title);
    let coordinator = rest.contains(" · via ") || rest.ends_with("(coordinator)");
    let round_after = |s: &str, word: &str| -> u32 {
        s.split(word)
            .nth(1)
            .and_then(|t| t.trim().split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(1)
    };
    if rest.starts_with("QA round ") {
        return Kind { kind: "qa", name: String::new(), round: round_after(rest, "QA round"), coordinator };
    }
    if rest.starts_with("check QA findings") {
        return Kind { kind: "review", name: String::new(), round: round_after(rest, "round"), coordinator };
    }
    let bare = rest.trim_end_matches(" (coordinator)");
    if let Some(a) = actions.iter().find(|a| a.as_str() == bare) {
        return Kind { kind: "action", name: a.clone(), round: 0, coordinator };
    }
    Kind { kind: "implement", name: String::new(), round: 1, coordinator }
}

fn harness_name(model: &str) -> String {
    let m = model.to_ascii_lowercase();
    if m.starts_with("claude") {
        "Claude".into()
    } else if m.starts_with("gpt") || m.contains("codex") || m.starts_with("o3") || m.starts_with("o4") {
        "Codex".into()
    } else if m.starts_with("gemini") {
        "Gemini".into()
    } else if m.is_empty() {
        String::new()
    } else {
        "Agent".into()
    }
}

fn minutes_between(a: &str, b: &str) -> f64 {
    match (chrono::DateTime::parse_from_rfc3339(a), chrono::DateTime::parse_from_rfc3339(b)) {
        (Ok(a), Ok(b)) => ((b - a).num_seconds().max(0) as f64) / 60.0,
        _ => 0.0,
    }
}

fn u(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}

// ---------------------------------------------------------------- collect

fn phase_state(p: Phase) -> &'static str {
    match p {
        Phase::Passed => "done",
        Phase::Qa => "qa",
        Phase::Implementing | Phase::ImplDone => "work",
        Phase::NeedsInput | Phase::NeedsYou => "wait",
        Phase::Failed => "failed",
    }
}

/// All tasks with their agent steps and tokens.
pub fn collect(sh: &S) -> StatsData {
    let mut data = StatsData { generated_at: chrono::Utc::now().to_rfc3339(), ..Default::default() };
    let current: Vec<Run> = sh.runs.lock().unwrap().values().cloned().collect();
    let mut runs: Vec<(Run, bool)> = current.iter().cloned().map(|r| (r, false)).collect();
    for h in load_history() {
        if !current.iter().any(|r| r.key == h.key && r.created_at == h.created_at) {
            runs.push((h, true));
        }
    }
    let action_runs = sh.action_runs.lock().unwrap().clone();
    let cfg = sh.config();
    let mut keys: HashSet<String> = runs.iter().map(|(r, _)| r.key.clone()).collect();
    keys.extend(action_runs.iter().filter(|a| a.kind == "agent").map(|a| a.key.clone()));

    let env_id = std::fs::read_to_string(sh.t3.userdata().join("environment-id")).unwrap_or_default().trim().to_string();
    let threads = match open_db(sh).and_then(|c| threads_by_key(&c, &keys)) {
        Ok(t) => t,
        Err(e) => {
            data.warnings.push(format!("No token numbers: {e}"));
            HashMap::new()
        }
    };

    // Runs of a key, oldest first: a thread belongs to the last run that started before it.
    let mut by_key: BTreeMap<String, Vec<(Run, bool)>> = BTreeMap::new();
    for (r, archived) in runs {
        by_key.entry(r.key.clone()).or_default().push((r, archived));
    }
    for list in by_key.values_mut() {
        list.sort_by(|a, b| a.0.created_at.cmp(&b.0.created_at));
    }
    let action_names = |key: &str| -> Vec<String> {
        let mut v: Vec<String> = action_runs.iter().filter(|a| a.key == key).map(|a| a.name.clone()).collect();
        v.sort();
        v.dedup();
        v
    };

    for key in &keys {
        let names = action_names(key);
        let list = by_key.get(key).cloned().unwrap_or_default();
        let mut tasks: Vec<Task> = list.iter().map(|(r, archived)| task_of(r, *archived, cfg.board(&r.board).qa_lane().is_empty())).collect();
        if tasks.is_empty() {
            // Lane actions only: one task for the ticket.
            let first = action_runs.iter().filter(|a| &a.key == key).map(|a| a.started.clone()).min().unwrap_or_default();
            tasks.push(Task { key: key.clone(), state: "none".into(), started: first, ..Default::default() });
        }
        for t in threads.get(key).into_iter().flatten() {
            // Two minutes of slack: the run record and its first thread start at about the same time.
            let at = chrono::DateTime::parse_from_rfc3339(&t.created_at).ok();
            let idx = list
                .iter()
                .rposition(|(r, _)| match (chrono::DateTime::parse_from_rfc3339(&r.created_at), at) {
                    (Ok(c), Some(at)) => c - chrono::Duration::minutes(2) <= at,
                    _ => true,
                })
                .unwrap_or(0);
            let k = kind_of(&t.title, key, &names);
            let fails: Vec<String> = list
                .get(idx)
                .map(|(r, _)| r.events.iter().filter(|e| e.kind == "fail").map(|e| e.at.clone()).collect())
                .unwrap_or_default();
            let link = crate::engine::thread_url("", &env_id, &t.id);
            for turn in &t.turns {
                // The round counts the QA failures before the turn. A QA title can
                // name an old round when QA starts again, so the events win.
                let round = if k.kind == "implement" || (k.kind == "qa" && !fails.is_empty()) {
                    1 + fails.iter().filter(|f| f.as_str() < turn.started.as_str()).count() as u32
                } else {
                    k.round
                };
                let usage = turn.usage.clone().unwrap_or(Value::Null);
                let total_in = u(&usage, "inputTokens");
                let cache_read = u(&usage, "cachedInputTokens");
                let cache_write = u(&usage, "cacheCreationTokens");
                let model = if turn.model.is_empty() {
                    usage["models"][0].as_str().unwrap_or_default().to_string()
                } else {
                    turn.model.clone()
                };
                let step = Step {
                    kind: k.kind.into(),
                    name: k.name.clone(),
                    round,
                    turn: turn.ordinal,
                    thread_id: t.id.clone(),
                    link: link.clone(),
                    harness: harness_name(&model),
                    model,
                    started: turn.started.clone(),
                    finished: turn.finished.clone(),
                    minutes: minutes_between(&turn.started, &turn.finished),
                    input: total_in.saturating_sub(cache_read + cache_write),
                    cache_write,
                    cache_read,
                    output: u(&usage, "outputTokens"),
                    coordinator: k.coordinator,
                    counted: turn.usage.is_some(),
                };
                if let Some(task) = tasks.get_mut(idx) {
                    task.steps.push(step);
                }
            }
        }
        for t in &mut tasks {
            t.steps.sort_by(|a, b| a.started.cmp(&b.started));
            if t.summary.is_empty() {
                t.summary = action_runs.iter().find(|a| &a.key == key).map(|a| a.name.clone()).unwrap_or_default();
            }
        }
        data.tasks.extend(tasks);
    }
    data.tasks.sort_by(|a, b| b.started.cmp(&a.started));

    let models: HashSet<String> = data.tasks.iter().flat_map(|t| t.steps.iter().map(|s| s.model.clone())).collect();
    data.rates = rates(sh, &models);
    data
}

/// The estimated cost in USD of the agent turns that started on this local
/// day, with the prices of T3 Code's usage settings (Autopilot's budget).
pub fn cost_on_day(sh: &S, day: chrono::NaiveDate) -> f64 {
    let data = collect(sh);
    let on_day = |ts: &str| {
        chrono::DateTime::parse_from_rfc3339(ts)
            .map(|d| d.with_timezone(&chrono::Local).date_naive() == day)
            .unwrap_or(false)
    };
    data.tasks
        .iter()
        .flat_map(|t| t.steps.iter())
        .filter(|s| on_day(&s.started))
        .map(|s| {
            data.rates.get(&s.model).map_or(0.0, |p| {
                (s.input as f64 * p.input + s.cache_write as f64 * p.cache_write + s.cache_read as f64 * p.cache_read + s.output as f64 * p.output) / 1e6
            })
        })
        .sum()
}

/// `no_qa`: the run's board has no QA step, so the agent's result is the end of the agent work.
fn task_of(r: &Run, archived: bool, no_qa: bool) -> Task {
    let state = if no_qa && r.phase == Phase::ImplDone { "done" } else { phase_state(r.phase) };
    let pass_at = r.events.iter().rev().find(|e| e.kind == "pass").map(|e| e.at.clone());
    let mr = r.mr.as_ref().map(|m| MrInfo {
        iid: m.iid,
        state: if m.draft && m.state == "opened" { "draft".into() } else { m.state.clone() },
        url: m.web_url.clone(),
        at: r
            .events
            .iter()
            .find(|e| e.kind == "pr")
            .map(|e| e.at.clone())
            .unwrap_or_else(|| r.phase_since.clone()),
    });
    Task {
        key: r.key.clone(),
        summary: r.summary.clone(),
        state: if archived && state != "done" { "failed".into() } else { state.into() },
        started: r.created_at.clone(),
        done_at: if state == "done" { pass_at.or_else(|| Some(r.phase_since.clone())) } else { None },
        mr,
        rounds: r.round,
        environment: r.environment_label.clone(),
        archived,
        steps: vec![],
        board: r.board.clone(),
    }
}

/// Prices from T3 Code's price list (`usage-model-rates.json`), USD per million tokens.
fn rates(sh: &S, models: &HashSet<String>) -> BTreeMap<String, Rate> {
    let doc: Value = std::fs::read_to_string(sh.t3.userdata().join("usage-model-rates.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let doc = &doc["document"];
    let mut out = BTreeMap::new();
    for m in models.iter().filter(|m| !m.is_empty()) {
        let e = [m.clone(), format!("anthropic/{m}"), format!("openai/{m}")]
            .iter()
            .map(|k| &doc[k])
            .find(|v| v.is_object())
            .cloned();
        let Some(e) = e else { continue };
        let f = |k: &str| e[k].as_f64().map(|x| x * 1e6);
        let Some(input) = f("input_cost_per_token") else { continue };
        out.insert(
            m.clone(),
            Rate {
                input,
                cache_write: f("cache_creation_input_token_cost").unwrap_or(input * 1.25),
                cache_read: f("cache_read_input_token_cost").unwrap_or(input * 0.1),
                output: f("output_cost_per_token").unwrap_or(input * 5.0),
            },
        );
    }
    out
}

// ---------------------------------------------------------------- digest

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Digest {
    pub key: String,
    pub summary: String,
    /// One per thread: what was read, and from where.
    pub logs: Vec<LogInfo>,
    /// Each request: context size (all input tokens) and output tokens.
    pub requests: Vec<Req>,
    /// Where each step (thread turn) starts in `requests`.
    pub marks: Vec<Mark>,
    /// Requests where the context was compacted.
    pub compactions: Vec<usize>,
    /// Tool results by tool, in characters (about 4 per token).
    pub tools: Vec<ToolUse>,
    /// What fills the context, in characters.
    pub sources: Vec<(String, u64)>,
    pub largest: Vec<ToolResult>,
    /// Files read and commands run more than once in one thread.
    pub repeats: Vec<ToolResult>,
    pub qa: Vec<QaRound>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogInfo {
    pub step: String,
    pub path: String,
    pub driver: String,
    pub requests: usize,
    /// Why the log was not read. Empty: read.
    pub missing: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Req {
    /// Context: input + cache writes + cache reads.
    pub c: u64,
    pub o: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub at: usize,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUse {
    pub tool: String,
    pub calls: u64,
    pub chars: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub tool: String,
    pub what: String,
    pub chars: u64,
    pub count: u64,
    /// Request numbers (from 1, in `requests`) after which the result came.
    pub at: Vec<usize>,
    pub step: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QaRound {
    pub round: u32,
    pub passed: bool,
    pub findings: usize,
    pub text: String,
}

/// What one log gives, before it is split into turns.
#[derive(Debug, Clone, Default)]
struct Parsed {
    /// Time, context, output.
    reqs: Vec<(String, u64, u64)>,
    compactions: Vec<String>,
    /// Time, tool, what, characters.
    results: Vec<(String, String, String, u64)>,
    prompt_chars: u64,
    output_chars: u64,
}

/// Parsed logs by path, with the size and time they had.
type LogCache = HashMap<PathBuf, (u64, std::time::SystemTime, Parsed)>;
static LOG_CACHE: Mutex<Option<LogCache>> = Mutex::new(None);

fn parse_cached(path: &Path, driver: &str) -> Result<Parsed> {
    let meta = std::fs::metadata(path)?;
    let (len, mtime) = (meta.len(), meta.modified()?);
    if let Some((l, m, p)) = LOG_CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(path)
        && *l == len
        && *m == mtime
    {
        return Ok(p.clone());
    }
    let text = std::fs::read_to_string(path)?;
    let p = if driver == "codex" { parse_codex(&text) } else { parse_claude(&text) };
    LOG_CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(path.to_path_buf(), (len, mtime, p.clone()));
    Ok(p)
}

/// A short text for a tool call: the command, the file, the pattern.
fn what_of(tool: &str, input: &Value) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    let w = match tool {
        "Bash" => s("command"),
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => s("file_path"),
        "Grep" | "Glob" => s("pattern"),
        "Task" | "Agent" => s("description"),
        "WebFetch" => s("url"),
        "WebSearch" => s("query"),
        _ => String::new(),
    };
    let first = w.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_string();
    head_chars(&first, 140)
}

fn text_len(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.len() as u64,
        Value::Array(a) => a.iter().map(|x| x["text"].as_str().map(|t| t.len() as u64).unwrap_or(0)).sum(),
        _ => 0,
    }
}

fn parse_claude(text: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut seen = HashSet::new();
    let mut calls: HashMap<String, (String, String)> = HashMap::new();
    for line in text.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let at = e["timestamp"].as_str().unwrap_or_default().to_string();
        match e["type"].as_str().unwrap_or_default() {
            "assistant" => {
                let m = &e["message"];
                for b in m["content"].as_array().into_iter().flatten() {
                    if b["type"] == "tool_use" {
                        let tool = b["name"].as_str().unwrap_or_default().to_string();
                        let what = what_of(&tool, &b["input"]);
                        calls.insert(b["id"].as_str().unwrap_or_default().to_string(), (tool, what));
                    } else if b["type"] == "text" {
                        p.output_chars += b["text"].as_str().map(|t| t.len() as u64).unwrap_or(0);
                    }
                }
                let id = m["id"].as_str().unwrap_or_default().to_string();
                if id.is_empty() || !seen.insert(id) {
                    continue;
                }
                let us = &m["usage"];
                let ctx = u(us, "input_tokens") + u(us, "cache_creation_input_tokens") + u(us, "cache_read_input_tokens");
                p.reqs.push((at, ctx, u(us, "output_tokens")));
            }
            "user" => {
                let c = &e["message"]["content"];
                if let Some(s) = c.as_str() {
                    p.prompt_chars += s.len() as u64;
                }
                for b in c.as_array().into_iter().flatten() {
                    if b["type"] == "tool_result" {
                        let id = b["tool_use_id"].as_str().unwrap_or_default();
                        let (tool, what) = calls.get(id).cloned().unwrap_or_else(|| ("Tool".into(), String::new()));
                        p.results.push((at.clone(), tool, what, text_len(&b["content"])));
                    } else if b["type"] == "text" && e["isMeta"] != true {
                        p.prompt_chars += b["text"].as_str().map(|t| t.len() as u64).unwrap_or(0);
                    }
                }
            }
            "system" if e["subtype"] == "compact_boundary" => p.compactions.push(at),
            _ => {}
        }
    }
    p
}

fn parse_codex(text: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut calls: HashMap<String, (String, String)> = HashMap::new();
    let mut last_total = 0u64;
    for line in text.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let at = e["timestamp"].as_str().unwrap_or_default().to_string();
        let pl = &e["payload"];
        match (e["type"].as_str().unwrap_or_default(), pl["type"].as_str().unwrap_or_default()) {
            ("event_msg", "token_count") => {
                let last = &pl["info"]["last_token_usage"];
                let total = u(&pl["info"]["total_token_usage"], "total_tokens");
                // The same count comes again when nothing changed.
                if last.is_object() && total != last_total {
                    last_total = total;
                    p.reqs.push((at, u(last, "input_tokens"), u(last, "output_tokens")));
                }
            }
            ("event_msg", "context_compacted") | ("compacted", _) => p.compactions.push(at),
            ("response_item", "function_call") | ("response_item", "custom_tool_call") => {
                let tool = pl["name"].as_str().unwrap_or("tool").to_string();
                let args: Value = pl["arguments"]
                    .as_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or_else(|| pl["input"].clone());
                let what = match &args["command"] {
                    Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "),
                    Value::String(s) => s.clone(),
                    _ => args.as_str().unwrap_or_default().to_string(),
                };
                let tool = if tool == "shell" || tool == "exec_command" { "Bash".into() } else { tool };
                calls.insert(pl["call_id"].as_str().unwrap_or_default().to_string(), (tool, head_chars(what.lines().next().unwrap_or_default(), 140)));
            }
            ("response_item", "function_call_output") | ("response_item", "custom_tool_call_output") => {
                let id = pl["call_id"].as_str().unwrap_or_default();
                let (tool, what) = calls.get(id).cloned().unwrap_or_else(|| ("Tool".into(), String::new()));
                let out = &pl["output"];
                let len = out.as_str().map(|s| s.len() as u64).unwrap_or_else(|| text_len(&out["content"]));
                p.results.push((at, tool, what, len));
            }
            ("response_item", "message") => {
                let len: u64 = pl["content"].as_array().into_iter().flatten().map(|c| c["text"].as_str().map(|t| t.len() as u64).unwrap_or(0)).sum();
                if pl["role"] == "user" {
                    p.prompt_chars += len;
                } else {
                    p.output_chars += len;
                }
            }
            _ => {}
        }
    }
    p
}

/// The agent's log file of a T3 thread on this machine.
fn log_of(conn: &rusqlite::Connection, thread_id: &str) -> Result<(PathBuf, String)> {
    let (driver, native): (String, String) = conn
        .query_row(
            "SELECT json_extract(payload_json, '$.nativeThreadRef.driver'), json_extract(payload_json, '$.nativeThreadRef.nativeId')
             FROM orchestration_v2_projection_provider_threads WHERE thread_id = ?1 ORDER BY updated_at DESC LIMIT 1",
            [thread_id],
            |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default())),
        )
        .map_err(|_| anyhow!("T3 Code has no agent session for this thread"))?;
    if native.is_empty() || native.contains('/') {
        bail!("T3 Code has no agent session for this thread");
    }
    let home = dirs::home_dir().unwrap_or_default();
    if driver == "codex" {
        let root = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex")).join("sessions");
        return find_file(&root, &native, 4).map(|p| (p, "codex".into())).ok_or_else(|| anyhow!("No Codex log for session {native}"));
    }
    let root = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home.join(".claude")).join("projects");
    let name = format!("{native}.jsonl");
    for dir in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let p = dir.path().join(&name);
        if p.exists() {
            return Ok((p, "claude".into()));
        }
    }
    bail!("No Claude Code log for session {native}")
}

/// A file under `root` whose name contains `part`, at most `depth` folders down.
fn find_file(root: &Path, part: &str, depth: u32) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    dirs.reverse();
    for p in dirs {
        if p.is_dir() {
            if depth > 0
                && let Some(f) = find_file(&p, part, depth - 1)
            {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n.to_string_lossy().contains(part)) {
            return Some(p);
        }
    }
    None
}

fn step_label(s: &Step) -> String {
    let base = match s.kind.as_str() {
        "implement" => "Developer".to_string(),
        "qa" => format!("QA {}", s.round),
        "review" => format!("Finding review {}", s.round),
        _ => s.name.clone(),
    };
    let base = if s.kind == "implement" && s.round > 1 { format!("{base} {}", s.round) } else { base };
    if s.coordinator { format!("{base} (coordinator)") } else { base }
}

/// The digest of one task: from its threads' logs on this machine.
pub fn digest(sh: &S, key: &str, started: &str) -> Result<Digest> {
    let data = collect(sh);
    let task = data
        .tasks
        .iter()
        .find(|t| t.key == key && (started.is_empty() || t.started == started))
        .ok_or_else(|| anyhow!("No stats for {key}"))?;
    let conn = open_db(sh)?;
    digest_of(sh, &conn, task)
}

fn digest_of(sh: &S, conn: &rusqlite::Connection, task: &Task) -> Result<Digest> {
    let key = task.key.as_str();
    let mut d = Digest { key: key.into(), summary: task.summary.clone(), ..Default::default() };
    let mut tools: BTreeMap<String, ToolUse> = BTreeMap::new();
    let mut counts: HashMap<(String, String, String), ToolResult> = HashMap::new();
    let (mut prompt_chars, mut output_chars) = (0u64, 0u64);
    let mut done_threads = HashSet::new();
    for s in &task.steps {
        if !done_threads.insert(s.thread_id.clone()) {
            continue;
        }
        let turns: Vec<&Step> = task.steps.iter().filter(|x| x.thread_id == s.thread_id).collect();
        let label = step_label(s);
        let (path, driver) = match log_of(conn, &s.thread_id) {
            Ok(x) => x,
            Err(e) => {
                d.logs.push(LogInfo { step: label, missing: e.to_string(), ..Default::default() });
                continue;
            }
        };
        let p = match parse_cached(&path, &driver) {
            Ok(p) => p,
            Err(e) => {
                d.logs.push(LogInfo { step: label, path: path.display().to_string(), driver, missing: e.to_string(), ..Default::default() });
                continue;
            }
        };
        // Only this task's turns: a thread can hold turns of other work, but here each thread is one task.
        let from = turns.first().map(|t| t.started.clone()).unwrap_or_default();
        let base = d.requests.len();
        let mut turn_i = 0usize;
        for (at, c, o) in &p.reqs {
            if !from.is_empty() && at.as_str() < from.as_str() {
                continue;
            }
            while turn_i < turns.len() && turns[turn_i].started.as_str() <= at.as_str() {
                let t = turns[turn_i];
                let name = if turns.len() > 1 { format!("{} · turn {}", step_label(t), t.turn) } else { step_label(t) };
                d.marks.push(Mark { at: d.requests.len(), name });
                turn_i += 1;
            }
            if d.marks.last().is_none_or(|m| m.at < base) {
                d.marks.push(Mark { at: d.requests.len(), name: label.clone() });
            }
            d.requests.push(Req { c: *c, o: *o });
        }
        let index_at = |at: &str| -> usize {
            base + p.reqs.iter().filter(|(t, _, _)| t.as_str() <= at && (from.is_empty() || t.as_str() >= from.as_str())).count()
        };
        for at in &p.compactions {
            if from.is_empty() || at.as_str() >= from.as_str() {
                d.compactions.push(index_at(at));
            }
        }
        for (at, tool, what, chars) in &p.results {
            if !from.is_empty() && at.as_str() < from.as_str() {
                continue;
            }
            let e = tools.entry(tool.clone()).or_insert_with(|| ToolUse { tool: tool.clone(), ..Default::default() });
            e.calls += 1;
            e.chars += chars;
            let r = counts.entry((label.clone(), tool.clone(), what.clone())).or_insert_with(|| ToolResult {
                tool: tool.clone(),
                what: what.clone(),
                step: label.clone(),
                ..Default::default()
            });
            r.count += 1;
            r.chars = r.chars.max(*chars);
            if r.at.len() < 6 {
                r.at.push(index_at(at));
            }
        }
        prompt_chars += p.prompt_chars;
        output_chars += p.output_chars;
        d.logs.push(LogInfo { step: label, path: path.display().to_string(), driver, requests: d.requests.len() - base, missing: String::new() });
    }
    d.tools = tools.into_values().collect();
    d.tools.sort_by_key(|a| std::cmp::Reverse(a.chars));
    let mut all: Vec<ToolResult> = counts.into_values().collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.chars * a.count));
    d.largest = all.iter().filter(|r| r.chars > 0).take(8).cloned().collect();
    d.repeats = all
        .iter()
        .filter(|r| r.count >= 3 && !r.what.is_empty() && matches!(r.tool.as_str(), "Read" | "Bash" | "Grep" | "Glob"))
        .take(8)
        .cloned()
        .collect();
    let mut sources: BTreeMap<String, u64> = BTreeMap::new();
    for t in &d.tools {
        let label = match t.tool.as_str() {
            "Bash" => "Command output",
            "Read" => "File reads",
            "Grep" | "Glob" => "Search results",
            "Edit" | "Write" | "MultiEdit" => "Edits",
            s if s.starts_with("mcp__") => "MCP tools",
            "Task" | "Agent" => "Subagents",
            _ => "Other tools",
        };
        *sources.entry(label.into()).or_default() += t.chars;
    }
    sources.insert("Prompts and messages".into(), prompt_chars);
    sources.insert("Model output".into(), output_chars);
    d.sources = sources.into_iter().filter(|(_, v)| *v > 0).collect();
    d.sources.sort_by_key(|a| std::cmp::Reverse(a.1));
    d.qa = qa_rounds(sh, key, &task.started);
    Ok(d)
}

fn qa_rounds(sh: &S, key: &str, started: &str) -> Vec<QaRound> {
    let run = sh
        .runs
        .lock()
        .unwrap()
        .get(key)
        .filter(|r| r.created_at == started)
        .cloned()
        .or_else(|| load_history().into_iter().find(|r| r.key == key && r.created_at == started));
    let Some(r) = run else { return vec![] };
    let mut out = vec![];
    let mut round = 0;
    for e in &r.events {
        match e.kind.as_str() {
            "qa" => round += 1,
            "fail" | "pass" if round > 0 => out.push(QaRound {
                round,
                passed: e.kind == "pass",
                findings: e.items.len(),
                text: head_chars(e.items.first().map(String::as_str).unwrap_or(&e.text), 220),
            }),
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------- period digest

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodDigest {
    pub days: u32,
    pub tasks: usize,
    pub requests: usize,
    pub median_peak: u64,
    pub compactions: usize,
    pub sources: Vec<(String, u64)>,
    pub patterns: Vec<Pattern>,
    /// Tasks whose logs were read.
    pub read: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pattern {
    pub text: String,
    pub keys: Vec<String>,
}

pub fn period_digest(sh: &S, days: u32) -> Result<PeriodDigest> {
    let data = collect(sh);
    let from = (chrono::Utc::now() - chrono::Duration::days(days as i64)).to_rfc3339();
    let tasks: Vec<&Task> = data
        .tasks
        .iter()
        .filter(|t| t.steps.iter().any(|s| s.started >= from))
        .collect();
    let conn = open_db(sh)?;
    let mut p = PeriodDigest { days, tasks: tasks.len(), ..Default::default() };
    let mut sources: BTreeMap<String, u64> = BTreeMap::new();
    let mut peaks = vec![];
    let mut pat: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for t in &tasks {
        let Ok(d) = digest_of(sh, &conn, t) else { continue };
        if d.requests.is_empty() {
            continue;
        }
        p.read += 1;
        p.requests += d.requests.len();
        p.compactions += d.compactions.len();
        peaks.push(d.requests.iter().map(|r| r.c).max().unwrap_or(0));
        for (k, v) in &d.sources {
            *sources.entry(k.clone()).or_default() += v;
        }
        let mut add = |name: &'static str| pat.entry(name).or_default().push(t.key.clone());
        if d.repeats.iter().any(|r| r.tool == "Read") {
            add("The same file read 3 times or more in one step");
        }
        if d.repeats.iter().any(|r| r.tool == "Bash") {
            add("The same command run 3 times or more in one step");
        }
        if d.requests.iter().any(|r| r.c > 150_000) {
            add("A context over 150K tokens");
        }
        if !d.compactions.is_empty() {
            add("A compaction");
        }
        if t.rounds > 1 {
            add("More than one QA round");
        }
        let coord: u64 = t.steps.iter().filter(|s| s.coordinator).map(|s| s.input + s.cache_write + s.cache_read + s.output).sum();
        let all: u64 = t.steps.iter().map(|s| s.input + s.cache_write + s.cache_read + s.output).sum();
        if all > 0 && coord * 2 > all {
            add("Coordinator threads use most of the counted tokens");
        }
    }
    peaks.sort();
    p.median_peak = peaks.get(peaks.len() / 2).copied().unwrap_or(0);
    p.sources = sources.into_iter().filter(|(_, v)| *v > 0).collect();
    p.sources.sort_by_key(|a| std::cmp::Reverse(a.1));
    p.patterns = pat.into_iter().map(|(k, v)| Pattern { text: k.into(), keys: v }).collect();
    p.patterns.sort_by_key(|a| std::cmp::Reverse(a.keys.len()));
    Ok(p)
}

// ---------------------------------------------------------------- optimize

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OptStore {
    /// By scope id: "task:<KEY>@<started>" or "period:<days>".
    pub results: BTreeMap<String, OptResult>,
    /// Approved changes, newest last.
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OptResult {
    pub scope: String,
    /// running | done | failed
    pub state: String,
    pub started: String,
    pub finished: String,
    pub agent: String,
    pub link: String,
    pub error: String,
    pub summary: String,
    pub findings: Vec<Finding>,
    pub suggestions: Vec<Suggestion>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Finding {
    pub title: String,
    pub cost: String,
    pub text: String,
    pub evidence: Vec<String>,
    pub fixes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Suggestion {
    pub id: String,
    /// prompt | model | rounds | review | advice
    pub kind: String,
    /// implement | qa | coordinator | reviewer (prompt: implement | qa)
    pub target: String,
    pub title: String,
    pub effect: String,
    /// prompt: the full new template.
    pub text: String,
    /// model: the new model id.
    pub model: String,
    /// rounds: the new number.
    pub value: u32,
    /// review: on or off.
    pub on: bool,
    /// The value now, for the screen: the template, the model, the number.
    pub current: String,
    /// "" | approved | dismissed
    pub status: String,
    /// rounds and review: the board whose pipeline they change, the board of
    /// the runs that the agent looked at. Empty: the first board.
    pub board: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Change {
    pub id: String,
    pub scope: String,
    pub kind: String,
    pub target: String,
    pub title: String,
    pub at: String,
    pub before: Value,
    pub after: Value,
    /// rounds and review: the board that the change was made on.
    pub board: String,
}

fn opt_path() -> PathBuf {
    app_data_dir().join("optimize.json")
}

static OPT_LOCK: Mutex<()> = Mutex::new(());

pub fn opt_load() -> OptStore {
    std::fs::read_to_string(opt_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn opt_save(s: &OptStore) {
    if let Ok(text) = serde_json::to_vec_pretty(s) {
        let _ = write_atomic(&opt_path(), &text);
    }
}

fn opt_update(f: impl FnOnce(&mut OptStore)) -> OptStore {
    let _g = OPT_LOCK.lock().unwrap();
    let mut s = opt_load();
    f(&mut s);
    opt_save(&s);
    s
}

/// The store, with each suggestion's current value filled in, and with
/// "running" results of an earlier app session marked as stopped.
pub fn opt_state(sh: &S) -> OptStore {
    let cfg = sh.config();
    let mut s = opt_load();
    for r in s.results.values_mut() {
        if r.state == "running" && !RUNNING.lock().unwrap().contains(&r.scope) {
            r.state = "failed".into();
            r.error = "Prompt Factory stopped while the agent worked. Run it again.".into();
        }
        for g in &mut r.suggestions {
            // An approved change shows the value from before it, not the value now.
            let id = format!("{}#{}", r.scope, g.id);
            let before = s.changes.iter().find(|c| c.id == id && g.status == "approved").map(|c| c.before.clone());
            g.current = match before {
                Some(v) if !v.is_null() => value_text(&cfg, g, &v),
                _ => current_value(&cfg, g),
            };
        }
    }
    s
}

/// A saved setting value as text, the same as `current_value` gives it.
fn value_text(cfg: &Config, g: &Suggestion, v: &Value) -> String {
    match v {
        Value::String(t) if g.kind == "prompt" && t.trim().is_empty() => {
            let mut c = cfg.clone();
            match g.target.as_str() {
                "qa" => c.prompts.qa = String::new(),
                _ => c.prompts.implement = String::new(),
            }
            template_of(&c, &g.target)
        }
        Value::String(t) => t.clone(),
        Value::Bool(b) => if *b { "on" } else { "off" }.into(),
        other => other.to_string(),
    }
}

static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn harness_of<'a>(cfg: &'a Config, target: &str) -> Option<&'a Harness> {
    match target {
        "implement" => Some(&cfg.agents.implement),
        "qa" => Some(&cfg.agents.qa),
        "coordinator" => Some(&cfg.agents.coordinator),
        "reviewer" => Some(&cfg.agents.reviewer),
        _ => None,
    }
}

fn template_of(cfg: &Config, target: &str) -> String {
    let (mine, default) = match target {
        "qa" => (&cfg.prompts.qa, crate::prompts::DEFAULT_QA),
        _ => (&cfg.prompts.implement, crate::prompts::DEFAULT_IMPLEMENT),
    };
    if mine.trim().is_empty() { default.to_string() } else { mine.clone() }
}

fn current_value(cfg: &Config, g: &Suggestion) -> String {
    match g.kind.as_str() {
        "prompt" => template_of(cfg, &g.target),
        "model" => harness_of(cfg, &g.target).map(|h| h.model.clone()).unwrap_or_default(),
        "rounds" => pipeline(cfg, &g.board).automation.max_rounds.to_string(),
        "review" => if pipeline(cfg, &g.board).automation.review_findings { "on" } else { "off" }.into(),
        _ => String::new(),
    }
}

/// Starts the Optimize agent for a task ("task:<KEY>@<started>") or a period ("period:<days>").
pub fn opt_start(sh: &S, scope: String) -> Result<OptStore> {
    {
        let mut running = RUNNING.lock().unwrap();
        if running.contains(&scope) {
            bail!("The Optimize agent already works on this.");
        }
        running.push(scope.clone());
    }
    let cfg = sh.config();
    let harness = cfg.agents.implement.clone();
    let agent = if harness.model.is_empty() { "the default model".to_string() } else { harness.model.clone() };
    let store = opt_update(|s| {
        s.results.insert(
            scope.clone(),
            OptResult {
                scope: scope.clone(),
                state: "running".into(),
                started: chrono::Utc::now().to_rfc3339(),
                agent: agent.clone(),
                ..Default::default()
            },
        );
    });
    let sh2 = sh.clone();
    tauri::async_runtime::spawn(async move {
        let res = opt_run(&sh2, &scope, harness).await;
        let board = scope_board(&sh2, &scope);
        RUNNING.lock().unwrap().retain(|s| s != &scope);
        opt_update(|s| {
            let r = s.results.entry(scope.clone()).or_default();
            r.finished = chrono::Utc::now().to_rfc3339();
            match res {
                Ok((summary, findings, mut suggestions, link)) => {
                    for g in &mut suggestions {
                        g.board = board.clone();
                    }
                    r.state = "done".into();
                    r.summary = summary;
                    r.findings = findings;
                    r.suggestions = suggestions;
                    r.link = link;
                }
                Err(e) => {
                    r.state = "failed".into();
                    r.error = e.to_string();
                }
            }
        });
        crate::debug::log("optimize", &format!("{scope}: finished"));
    });
    Ok(store)
}

type OptOut = (String, Vec<Finding>, Vec<Suggestion>, String);

async fn opt_run(sh: &S, scope: &str, harness: Harness) -> Result<OptOut> {
    let sh2 = sh.clone();
    let scope2 = scope.to_string();
    let (message, title) = tokio::task::spawn_blocking(move || opt_message(&sh2, &scope2))
        .await
        .map_err(|e| anyhow!("{e}"))??;
    let project_id = sh.t3.no_project_id()?;
    let target = TurnTarget::Start {
        project_id,
        title,
        harness,
        worktree_base: String::new(),
        branch: String::new(),
    };
    let res = sh.t3.run_turn(&target, &message, &opt_schema()).await?;
    if res.exit_code != 0 {
        let why = if res.error.trim().is_empty() { res.reply.trim().to_string() } else { res.error.trim().to_string() };
        bail!("The Optimize agent did not finish: {}", head_chars(&why, 400));
    }
    let out = res.output.ok_or_else(|| anyhow!("The Optimize agent gave no result."))?;
    let link = if res.thread_id.is_empty() {
        String::new()
    } else {
        sh.t3.thread_show(&res.thread_id).await.map(|t| t.link).unwrap_or_default()
    };
    let findings: Vec<Finding> = serde_json::from_value(out["findings"].clone()).unwrap_or_default();
    let mut suggestions: Vec<Suggestion> = serde_json::from_value(out["suggestions"].clone()).unwrap_or_default();
    for (i, g) in suggestions.iter_mut().enumerate() {
        if g.id.trim().is_empty() {
            g.id = format!("s{}", i + 1);
        }
        g.status.clear();
        if !matches!(g.kind.as_str(), "prompt" | "model" | "rounds" | "review" | "advice") {
            g.kind = "advice".into();
        }
    }
    Ok((out["summary"].as_str().unwrap_or_default().to_string(), findings, suggestions, link))
}

fn opt_schema() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["summary", "findings", "suggestions"],
        "properties": {
            "summary": s("Two or three sentences: where the tokens went, and the most important fix."),
            "findings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title", "cost", "text", "evidence", "fixes"],
                    "properties": {
                        "title": s("One short sentence: the cause."),
                        "cost": s("What it cost, short: \"≈ 4.8M cache reads\", \"1 QA round\"."),
                        "text": s("What happened and why it costs tokens. 1 to 3 sentences."),
                        "evidence": { "type": "array", "items": s("A fact from the digest or the log, with request numbers or file paths.") },
                        "fixes": { "type": "array", "items": s("The id of a suggestion that fixes it.") }
                    }
                }
            },
            "suggestions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "kind", "target", "title", "effect", "text", "model", "value", "on"],
                    "properties": {
                        "id": s("A short id: s1, s2, …"),
                        "kind": { "type": "string", "enum": ["prompt", "model", "rounds", "review", "advice"] },
                        "target": { "type": "string", "enum": ["implement", "qa", "coordinator", "reviewer", ""] },
                        "title": s("What to change, one short sentence."),
                        "effect": s("The expected effect, short."),
                        "text": s("kind prompt: the FULL new template, with all its placeholders. kind advice: what the user must do. Else empty."),
                        "model": s("kind model: the new model id. Else empty."),
                        "value": { "type": "integer", "description": "kind rounds: the new number of QA rounds. Else 0." },
                        "on": { "type": "boolean", "description": "kind review: turn the finding review on or off. Else false." }
                    }
                }
            }
        }
    })
}

/// The message for the Optimize agent: the digest, the settings, and the log paths.
fn opt_message(sh: &S, scope: &str) -> Result<(String, String)> {
    let cfg = sh.config();
    let board = cfg.board(&scope_board(sh, scope)).clone();
    let data = collect(sh);
    let fmt_h = |h: &Harness| {
        let opts: Vec<String> = h.options.iter().map(|o| format!("{}={}", o.id, o.value)).collect();
        format!("{} {} {}", h.provider, h.model, opts.join(" ")).trim().to_string()
    };
    let settings = format!(
        "- Developer agent: {}\n- QA agent: {}\n- Coordinator (drives agents on a linked machine): {}\n- Finding reviewer: {}\n- QA rounds before Prompt Factory asks the user (board {}): {}\n- Finding review (board {}): {}",
        fmt_h(&cfg.agents.implement),
        fmt_h(&cfg.agents.qa),
        fmt_h(&cfg.agents.coordinator),
        fmt_h(&cfg.agents.reviewer),
        board.name,
        board.automation.max_rounds,
        board.name,
        if board.automation.review_findings { "on" } else { "off" },
    );
    let task_line = |t: &Task| {
        let tok = |s: &Step| s.input + s.cache_write + s.cache_read + s.output;
        let steps: Vec<String> = t
            .steps
            .iter()
            .map(|s| format!("  - {} turn {}: {} · {} min · {} tokens (output {}, cache reads {})", step_label(s), s.turn, s.model, s.minutes.round(), tok(s), s.output, s.cache_read))
            .collect();
        format!(
            "{} · {} · state {} · QA rounds {}{}\n{}",
            t.key,
            t.summary,
            t.state,
            t.rounds,
            if t.environment.is_empty() { String::new() } else { format!(" · agents on the linked machine {} (only the coordinator threads are counted)", t.environment) },
            steps.join("\n")
        )
    };
    let (title, body) = if let Some(rest) = scope.strip_prefix("task:") {
        let (key, started) = rest.split_once('@').unwrap_or((rest, ""));
        let task = data
            .tasks
            .iter()
            .find(|t| t.key == key && (started.is_empty() || t.started == started))
            .ok_or_else(|| anyhow!("No stats for {key}"))?;
        let d = digest_of(sh, &open_db(sh)?, task)?;
        let mut dj = serde_json::to_value(&d)?;
        // The agent gets the context curve as text, not thousands of numbers.
        dj["requests"] = json!(curve(&d));
        (
            format!("Prompt Factory · optimize {key}"),
            format!(
                "## The task\n{}\n\n## Digest of the logs (made by Prompt Factory)\nSizes of tool results are in characters (about 4 per token). `requests` is the context size every 10% of the requests.\n```json\n{}\n```",
                task_line(task),
                serde_json::to_string_pretty(&dj)?
            ),
        )
    } else {
        let days: u32 = scope.strip_prefix("period:").and_then(|d| d.parse().ok()).unwrap_or(30);
        let from = (chrono::Utc::now() - chrono::Duration::days(days as i64)).to_rfc3339();
        let p = period_digest(sh, days)?;
        let tasks: Vec<String> = data
            .tasks
            .iter()
            .filter(|t| t.steps.iter().any(|s| s.started >= from))
            .take(40)
            .map(task_line)
            .collect();
        let mut logs = vec![];
        if let Ok(conn) = open_db(sh) {
            for t in data.tasks.iter().filter(|t| t.steps.iter().any(|s| s.started >= from)).take(40) {
                let mut seen = HashSet::new();
                for s in &t.steps {
                    if seen.insert(s.thread_id.clone())
                        && let Ok((path, _)) = log_of(&conn, &s.thread_id)
                    {
                        logs.push(format!("- {} {}: {}", t.key, step_label(s), path.display()));
                    }
                }
            }
        }
        (
            format!("Prompt Factory · optimize the last {days} days"),
            format!(
                "## The tasks of the last {days} days\n{}\n\n## Digest of all their logs\n```json\n{}\n```\n\n## Log files\n{}",
                tasks.join("\n"),
                serde_json::to_string_pretty(&p)?,
                logs.join("\n")
            ),
        )
    };
    let msg = format!(
        "You are the Optimize agent of Prompt Factory. Prompt Factory takes Jira tickets and gives them to agents in T3 Code: a developer agent implements the ticket. On a board with a QA step, a QA agent checks it, and failed QA findings go back to the developer for a new round. A finding reviewer can check QA blockers first. When the agents work on a linked machine, a coordinator thread on this machine drives them.

Find why the agents used so many tokens, and suggest changes that use fewer tokens without worse work.

## How to work
- Read the digest first. Open the logs only for proof (the paths are in the digest). Do not read the full logs: they can be very large. Use `grep`, `jq`, `head` and `tail`.
- Do not change any file, setting or thread. Only read.
- Each request reads the full context again, so a large tool result early in a long step costs much: it is read again on each later request.
- Give evidence for each finding: request numbers, commands, file paths, numbers from the digest.
- Suggest only changes of these kinds:
  - `prompt`: a new developer (`implement`) or QA (`qa`) template. Give the FULL template in `text`. Keep every placeholder of the current template ({{{{ticket}}}} and the others) and keep it in the same style. Change only what the finding needs.
  - `model`: another model for one agent (`implement`, `qa`, `coordinator`, `reviewer`). Give only a model id of the same provider.
  - `rounds`: another number of QA rounds before Prompt Factory asks the user.
  - `review`: the finding review on or off.
  - `advice`: anything else (for example a note in the repository's AGENTS.md). The user does it.
- Make no suggestion without a finding. Fewer, better suggestions are better than many. Do not make a suggestion that can make the work worse, for example fewer tests.
- If the numbers are normal, say so and suggest nothing.

## Settings now
{settings}

## Developer template now
```
{}
```

## QA template now
```
{}
```

{body}
",
        template_of(&cfg, "implement"),
        template_of(&cfg, "qa"),
    );
    Ok((msg, title))
}

/// The context size every 10% of the requests, and the largest one.
fn curve(d: &Digest) -> Vec<Value> {
    let n = d.requests.len();
    if n == 0 {
        return vec![];
    }
    let mut out: Vec<Value> = (0..=10)
        .map(|i| {
            let k = ((n - 1) * i) / 10;
            json!({ "request": k + 1, "context": d.requests[k].c })
        })
        .collect();
    if let Some((i, r)) = d.requests.iter().enumerate().max_by_key(|(_, r)| r.c) {
        out.push(json!({ "request": i + 1, "context": r.c, "peak": true }));
    }
    out
}

/// Approve, dismiss or undo a suggestion. Approve changes the setting at once.
pub fn opt_decide(sh: &S, scope: &str, id: &str, decision: &str) -> Result<OptStore> {
    let store = opt_load();
    let g = store
        .results
        .get(scope)
        .and_then(|r| r.suggestions.iter().find(|g| g.id == id))
        .cloned()
        .ok_or_else(|| anyhow!("This suggestion is gone. Run the Optimize agent again."))?;
    let change_id = format!("{scope}#{id}");
    match decision {
        "approve" => {
            let (before, after) = apply(sh, &g)?;
            Ok(opt_update(|s| {
                set_status(s, scope, id, "approved");
                s.changes.retain(|c| c.id != change_id);
                s.changes.push(Change {
                    id: change_id.clone(),
                    scope: scope.into(),
                    kind: g.kind.clone(),
                    target: g.target.clone(),
                    title: g.title.clone(),
                    at: chrono::Utc::now().to_rfc3339(),
                    before,
                    after,
                    board: g.board.clone(),
                });
            }))
        }
        "dismiss" => Ok(opt_update(|s| set_status(s, scope, id, "dismissed"))),
        "undo" => {
            if let Some(c) = store.changes.iter().find(|c| c.id == change_id) {
                restore(sh, c)?;
            }
            Ok(opt_update(|s| {
                set_status(s, scope, id, "");
                s.changes.retain(|c| c.id != change_id);
            }))
        }
        _ => bail!("Unknown decision {decision}"),
    }
}

fn set_status(s: &mut OptStore, scope: &str, id: &str, status: &str) {
    if let Some(g) = s.results.get_mut(scope).and_then(|r| r.suggestions.iter_mut().find(|g| g.id == id)) {
        g.status = status.into();
    }
}

/// Changes the setting of a suggestion. Gives the value before and after.
fn apply(sh: &S, g: &Suggestion) -> Result<(Value, Value)> {
    let mut cfg = sh.config();
    let (before, after) = match g.kind.as_str() {
        "prompt" => {
            if g.text.trim().is_empty() {
                bail!("The suggestion has no template text.");
            }
            let slot = if g.target == "qa" { &mut cfg.prompts.qa } else { &mut cfg.prompts.implement };
            let before = json!(slot.clone());
            *slot = g.text.clone();
            (before, json!(g.text))
        }
        "model" => {
            if g.model.trim().is_empty() {
                bail!("The suggestion has no model.");
            }
            let h = match g.target.as_str() {
                "implement" => &mut cfg.agents.implement,
                "qa" => &mut cfg.agents.qa,
                "coordinator" => &mut cfg.agents.coordinator,
                "reviewer" => &mut cfg.agents.reviewer,
                t => bail!("Unknown agent {t}"),
            };
            let before = json!(h.model.clone());
            h.model = g.model.trim().to_string();
            (before, json!(h.model))
        }
        "rounds" => {
            if g.value == 0 {
                bail!("The suggestion has no number of rounds.");
            }
            let before = json!(pipeline_mut(&mut cfg, &g.board)?.automation.max_rounds);
            pipeline_mut(&mut cfg, &g.board)?.automation.max_rounds = g.value;
            (before, json!(g.value))
        }
        "review" => {
            let before = json!(pipeline_mut(&mut cfg, &g.board)?.automation.review_findings);
            pipeline_mut(&mut cfg, &g.board)?.automation.review_findings = g.on;
            (before, json!(g.on))
        }
        _ => return Ok((Value::Null, Value::Null)),
    };
    save_config(sh, cfg)?;
    Ok((before, after))
}

fn restore(sh: &S, c: &Change) -> Result<()> {
    if c.before.is_null() {
        return Ok(());
    }
    let mut cfg = sh.config();
    let changed_since = || anyhow!("This setting changed after the approval. Change it in Settings.");
    match c.kind.as_str() {
        "prompt" => {
            let slot = if c.target == "qa" { &mut cfg.prompts.qa } else { &mut cfg.prompts.implement };
            if json!(slot.clone()) != c.after {
                return Err(changed_since());
            }
            *slot = c.before.as_str().unwrap_or_default().to_string();
        }
        "model" => {
            let h = match c.target.as_str() {
                "implement" => &mut cfg.agents.implement,
                "qa" => &mut cfg.agents.qa,
                "coordinator" => &mut cfg.agents.coordinator,
                _ => &mut cfg.agents.reviewer,
            };
            if json!(h.model.clone()) != c.after {
                return Err(changed_since());
            }
            h.model = c.before.as_str().unwrap_or_default().to_string();
        }
        "rounds" => {
            if json!(pipeline_mut(&mut cfg, &c.board)?.automation.max_rounds) != c.after {
                return Err(changed_since());
            }
            pipeline_mut(&mut cfg, &c.board)?.automation.max_rounds = c.before.as_u64().unwrap_or(2) as u32;
        }
        "review" => {
            if json!(pipeline_mut(&mut cfg, &c.board)?.automation.review_findings) != c.after {
                return Err(changed_since());
            }
            pipeline_mut(&mut cfg, &c.board)?.automation.review_findings = c.before.as_bool().unwrap_or(true);
        }
        _ => return Ok(()),
    }
    save_config(sh, cfg)
}

/// The board whose agent pipeline a suggestion changes (else the first board).
fn pipeline<'a>(cfg: &'a Config, board: &str) -> &'a crate::config::Board {
    cfg.board(board)
}

/// The board to change. A suggestion for a board that is gone changes nothing.
fn pipeline_mut<'a>(cfg: &'a mut Config, board: &str) -> Result<&'a mut crate::config::Board> {
    let id = if board.is_empty() { cfg.first_board() } else { board.to_string() };
    cfg.boards.iter_mut().find(|b| b.id == id).ok_or_else(|| anyhow!("The board of this suggestion was deleted. Nothing was changed."))
}

/// The board of the runs that an Optimize scope looks at: the board of the
/// task's run (also an archived one), or the board with the most runs in the
/// period. Runs from before boards belong to the first board.
fn scope_board(sh: &S, scope: &str) -> String {
    let cfg = sh.config();
    let data = collect(sh);
    let board_of = |t: &Task| if t.board.is_empty() { cfg.first_board() } else { t.board.clone() };
    if let Some(rest) = scope.strip_prefix("task:") {
        let (key, started) = rest.split_once('@').unwrap_or((rest, ""));
        return data
            .tasks
            .iter()
            .find(|t| t.key == key && (started.is_empty() || t.started == started))
            .map_or_else(|| cfg.first_board(), board_of);
    }
    let days: i64 = scope.strip_prefix("period:").and_then(|d| d.parse().ok()).unwrap_or(30);
    let from = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for t in data.tasks.iter().filter(|t| t.steps.iter().any(|s| s.started >= from)) {
        *count.entry(board_of(t)).or_default() += 1;
    }
    count.into_iter().max_by_key(|(_, n)| *n).map_or_else(|| cfg.first_board(), |(b, _)| b)
}

fn save_config(sh: &S, cfg: Config) -> Result<()> {
    cfg.save()?;
    *sh.config.lock().unwrap() = cfg;
    sh.emit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_titles_give_the_step() {
        let acts = vec!["Generate Recording and Images".to_string()];
        let k = kind_of("AP-1 · QA round 3 · Fix it · via Mac", "AP-1", &acts);
        assert_eq!((k.kind, k.round, k.coordinator), ("qa", 3, true));
        let k = kind_of("AP-1 · check QA findings · round 2", "AP-1", &acts);
        assert_eq!((k.kind, k.round, k.coordinator), ("review", 2, false));
        let k = kind_of("AP-1 · Generate Recording and Images (coordinator)", "AP-1", &acts);
        assert_eq!((k.kind, k.name.as_str(), k.coordinator), ("action", "Generate Recording and Images", true));
        let k = kind_of("AP-1 · Fix the refund rounding", "AP-1", &acts);
        assert_eq!((k.kind, k.coordinator), ("implement", false));
    }

    #[test]
    fn claude_log_gives_requests_tools_and_compactions() {
        let log = [
            r#"{"type":"user","timestamp":"2026-01-01T00:00:00Z","message":{"content":"Implement this"}}"#,
            r#"{"type":"assistant","timestamp":"2026-01-01T00:00:01Z","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"pytest -q\nmore"}}],"usage":{"input_tokens":3,"cache_creation_input_tokens":1000,"cache_read_input_tokens":20000,"output_tokens":50}}}"#,
            r#"{"type":"assistant","timestamp":"2026-01-01T00:00:01Z","message":{"id":"m1","content":[],"usage":{"input_tokens":3,"cache_creation_input_tokens":1000,"cache_read_input_tokens":20000,"output_tokens":50}}}"#,
            r#"{"type":"user","timestamp":"2026-01-01T00:00:02Z","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"12345"}]}}"#,
            r#"{"type":"system","subtype":"compact_boundary","timestamp":"2026-01-01T00:00:03Z"}"#,
        ]
        .join("\n");
        let p = parse_claude(&log);
        assert_eq!(p.reqs.len(), 1, "the same message id counts once");
        assert_eq!(p.reqs[0].1, 21003);
        assert_eq!(p.results, vec![("2026-01-01T00:00:02Z".into(), "Bash".into(), "pytest -q".into(), 5)]);
        assert_eq!(p.compactions.len(), 1);
        assert_eq!(p.prompt_chars, "Implement this".len() as u64);
    }
}
