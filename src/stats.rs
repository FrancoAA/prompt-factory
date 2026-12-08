//! Stats: real numbers from the runs and from T3 Code.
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

use crate::config::{app_data_dir, write_atomic};
use crate::engine::{Phase, Run, S};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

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
    crate::store::load_json(&history_path())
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

/// The first `n` characters, and "…" when the text is longer.
pub(crate) fn head_chars(s: &str, n: usize) -> String {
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
}
