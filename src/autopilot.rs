//! Autopilot: the steps Prompt Factory does without the user.
//!
//! - It starts the next ticket of a lane when an agent slot is free.
//! - It tries a run again when T3 Code or its CLI failed (not the agent).
//! - It moves a card to a lane when QA failed the last round.
//! - It sends a failed pipeline or merge conflicts of the run's merge request
//!   to the developer agent.
//! - A stand-in agent answers an agent's question when it is sure.
//! - The "Merge when approved" lane step (not a switch here): a card in a
//!   lane with that step merges when the reviewers approved its merge request
//!   and the pipeline passed (see `merges`). The pause stops it too. Nothing
//!   here ever approves.
//!
//! Each board has its own Autopilot: its lane, rules, switches and limits.
//! Limits: agents at the same time, a daily budget and working hours stop new
//! starts and tries. The agents and the cost of all boards count against each
//! board's limits. A pause in the top bar stops everything on that board. Each
//! step goes on the card's timeline and in the Autopilot log (`autopilot-log.json`).

use crate::config::{step, ApRule, Autopilot, Board, BoardFilter, Config};
use crate::engine::{self, BoardTicket, DispatchRequest, Phase, Run, S};
use crate::gitlab::MergeRequest;
use anyhow::Result;
use chrono::{Datelike, Local, NaiveTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

// ---------------------------------------------------------------- status

/// What the top bar shows.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// off | on | paused | hours | t3 | budget | agents
    pub state: String,
    pub preset: String,
    pub working: u32,
    pub max_agents: u32,
    /// USD today, when the budget is on and Prompt Factory counted it.
    pub spent: Option<f64>,
    pub budget: f64,
    /// "Until 19:00" or "Starts 09:00" (or "Starts Monday 09:00"). Empty
    /// without working hours.
    pub hours_note: String,
    /// The tickets Autopilot starts next, in order (at most 5).
    pub next: Vec<QueueItem>,
    /// Tickets in the lane that Autopilot does not take, and why (at most 5).
    pub skipped: Vec<QueueItem>,
    /// Tickets in the lane that the board filters hide. Autopilot does not
    /// take them, and they are not in `skipped`.
    pub hidden: u32,
    /// By ticket key: the tickets of the board in Autopilot's line, and the
    /// tickets that the user marked "Ready for Autopilot". For the ticket
    /// panel and the Ready tag on the cards.
    pub tickets: BTreeMap<String, ApTicket>,
    /// The last steps, newest first (at most 6).
    pub log: Vec<LogEntry>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub key: String,
    pub summary: String,
    pub priority: String,
    /// Why Autopilot does not take it. Empty in `next`.
    pub reason: String,
    /// The user marked it "Ready for Autopilot".
    pub marked: bool,
    /// Only the "Only tickets with" rules stop it: a mark lets Autopilot take it.
    pub markable: bool,
}

/// A ticket of the board for Autopilot.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApTicket {
    /// Its place in Autopilot's line, from 1. 0: not in the line.
    pub place: u32,
    pub marked: bool,
    pub markable: bool,
    /// Why it is not in the line. Empty when it is.
    pub reason: String,
}

/// Agents at work: a run whose agent works, or that a CLI process waits for.
pub fn working(runs: &BTreeMap<String, Run>) -> u32 {
    runs.values().filter(|r| r.live || matches!(r.phase, Phase::Implementing | Phase::Qa)).count() as u32
}

/// The Autopilot status of a board. `tickets` and `runs`: all boards'.
pub fn status(_cfg: &Config, b: &Board, tickets: &[BoardTicket], runs: &BTreeMap<String, Run>, mrs: &MrInfo, t3_online: bool) -> Status {
    let ap = &b.autopilot;
    let working = working(runs);
    let lane = from_lane(b);
    let hidden = tickets.iter().filter(|t| t.board == b.id && t.column == lane && !shown(&t.ticket, &b.filter, mrs)).count() as u32;
    let (next, skipped) = queue(b, tickets, runs, mrs);
    let ap_tickets = ap_tickets(b, tickets, runs, mrs, &next, &skipped);
    let spent = spent_today();
    let gate = gate(ap, t3_online, working, spent, Local::now().naive_local());
    let state = if !ap.any_on() {
        "off"
    } else if ap.paused {
        "paused"
    } else {
        match gate {
            Gate::Open => "on",
            Gate::Hours => "hours",
            Gate::T3 => "t3",
            Gate::Budget => "budget",
            Gate::Agents if ap.pick_up => "agents",
            Gate::Agents => "on",
        }
    };
    Status {
        state: state.into(),
        preset: ap.preset.clone(),
        working,
        max_agents: ap.max_agents,
        spent: if ap.daily_budget > 0.0 { spent } else { None },
        budget: ap.daily_budget,
        hours_note: hours_note(&ap.hours, Local::now().naive_local()),
        next: next.into_iter().take(5).collect(),
        skipped: skipped.into_iter().take(5).collect(),
        hidden,
        tickets: ap_tickets,
        log: read_log().into_iter().rev().filter(|e| on_board(e, b, runs)).take(6).collect(),
    }
}

/// True when the log entry is about the board: it names the board, or the
/// run of its ticket is on the board.
pub fn on_board(e: &LogEntry, b: &Board, runs: &BTreeMap<String, Run>) -> bool {
    if e.board.is_empty() {
        runs.get(&e.key).is_some_and(|r| r.board == b.id)
    } else {
        e.board == b.id
    }
}

// ---------------------------------------------------------------- limits

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Open,
    Hours,
    /// T3 Code does not run: a start or a try would fail.
    T3,
    Budget,
    /// All agent slots are full. Tries still run: they use the run's slot.
    Agents,
}

/// The first limit that stops a new start, in the order the user reads them.
pub fn gate(ap: &Autopilot, t3_online: bool, working: u32, spent: Option<f64>, at: chrono::NaiveDateTime) -> Gate {
    if !in_hours(&ap.hours, at) {
        return Gate::Hours;
    }
    if !t3_online {
        return Gate::T3;
    }
    if ap.daily_budget > 0.0 && spent.is_some_and(|s| s >= ap.daily_budget) {
        return Gate::Budget;
    }
    if working >= ap.max_agents.max(1) {
        return Gate::Agents;
    }
    Gate::Open
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

fn day_ok(days: &str, wd: chrono::Weekday) -> bool {
    days != "weekdays" || wd.number_from_monday() <= 5
}

/// True inside the working hours, or when they are off. An end before the
/// start goes over midnight (22:00–06:00).
pub fn in_hours(h: &crate::config::WorkHours, at: chrono::NaiveDateTime) -> bool {
    if !h.on {
        return true;
    }
    let (Some(start), Some(end)) = (parse_time(&h.start), parse_time(&h.end)) else { return true };
    let t = at.time();
    if start <= end {
        day_ok(&h.days, at.weekday()) && t >= start && t < end
    } else if t >= start {
        day_ok(&h.days, at.weekday())
    } else if t < end {
        // After midnight: the shift started the day before.
        day_ok(&h.days, at.weekday().pred())
    } else {
        false
    }
}

fn hours_note(h: &crate::config::WorkHours, at: chrono::NaiveDateTime) -> String {
    if !h.on {
        return String::new();
    }
    if in_hours(h, at) {
        return format!("Until {}", h.end.trim());
    }
    // The next start: today, or the first day the days allow.
    let Some(start) = parse_time(&h.start) else { return String::new() };
    for d in 0..8 {
        let day = at.date() + chrono::Duration::days(d);
        let when = day.and_time(start);
        if when > at && day_ok(&h.days, day.weekday()) {
            return if d == 0 {
                format!("Starts {}", h.start.trim())
            } else if d == 1 {
                format!("Starts tomorrow {}", h.start.trim())
            } else {
                format!("Starts {} {}", day.format("%A"), h.start.trim())
            };
        }
    }
    String::new()
}

// ---------------------------------------------------------------- the queue

fn field_values(t: &crate::jira::Ticket, field: &str) -> Vec<String> {
    match field {
        "label" => t.labels.clone(),
        "type" => vec![t.issue_type.clone()],
        "priority" => vec![t.priority.clone()],
        "component" => t.components.clone(),
        "project" => vec![t.project_key.clone()],
        _ => vec![],
    }
}

fn rule_hits(t: &crate::jira::Ticket, r: &ApRule) -> bool {
    field_values(t, &r.field).iter().any(|v| v.eq_ignore_ascii_case(r.value.trim()))
}

/// The "Never tickets with" rule that the ticket matches. A mark does not
/// change it.
fn never_block(t: &crate::jira::Ticket, ap: &Autopilot) -> Option<String> {
    ap.never.iter().find(|r| !r.value.trim().is_empty() && rule_hits(t, r)).map(|r| format!("{}: {}", field_name(&r.field), r.value.trim()))
}

/// The "Only tickets with" rules that the ticket does not match. The rules of
/// one field are alternatives; rules of different fields must all match. A
/// ticket that the user marked "Ready for Autopilot" passes them.
fn only_block(t: &crate::jira::Ticket, ap: &Autopilot) -> Option<String> {
    let mut fields: Vec<&str> = ap.only.iter().filter(|r| !r.value.trim().is_empty()).map(|r| r.field.as_str()).collect();
    fields.dedup();
    for f in fields {
        if !ap.only.iter().filter(|r| r.field == f).any(|r| rule_hits(t, r)) {
            let want: Vec<&str> = ap.only.iter().filter(|r| r.field == f).map(|r| r.value.trim()).collect();
            return Some(format!("No {} {}", field_name(f).to_lowercase(), want.join(" or ")));
        }
    }
    None
}

fn field_name(f: &str) -> &'static str {
    match f {
        "label" => "Label",
        "type" => "Type",
        "priority" => "Priority",
        "component" => "Component",
        "project" => "Project",
        _ => "Field",
    }
}

fn priority_rank(p: &str) -> u8 {
    match p.to_ascii_lowercase().as_str() {
        "highest" | "blocker" => 0,
        "high" | "critical" => 1,
        "medium" | "major" | "" => 2,
        "low" | "minor" => 3,
        "lowest" | "trivial" => 4,
        _ => 2,
    }
}

/// The lane Autopilot takes tickets from.
pub fn from_lane(b: &Board) -> String {
    let id = b.autopilot.from_lane.trim();
    if !id.is_empty() && b.lane(id).is_some() {
        return id.to_string();
    }
    b.first_lane()
}

/// Tickets that Prompt Factory could not start, with the reason. A ticket
/// stays here until it leaves the lane or the app starts again. By (board, key):
/// each board cleans only its own entries.
static NOT_STARTED: Mutex<Option<HashMap<(String, String), String>>> = Mutex::new(None);

fn not_started(board: &str, key: &str) -> Option<String> {
    NOT_STARTED.lock().unwrap().as_ref().and_then(|m| m.get(&(board.to_string(), key.to_string())).cloned())
}

fn note_not_started(board: &str, key: &str, why: String) {
    NOT_STARTED.lock().unwrap().get_or_insert_with(HashMap::new).insert((board.to_string(), key.to_string()), why);
}

/// What the queue needs besides the tickets and runs: the merge requests of
/// the snapshot by ticket key, the keys not searched yet (`Snapshot::mrs`,
/// `Snapshot::mr_unknown`), and the "Ready for Autopilot" marks (`ready_marks`).
pub struct MrInfo<'a> {
    pub mrs: &'a BTreeMap<String, MergeRequest>,
    pub unknown: &'a [String],
    pub ready: &'a BTreeSet<String>,
}

// ---------------------------------------------------------------- ready marks

/// The tickets that the user marked "Ready for Autopilot" in the app, as
/// `board:key` (`engine::hold_key`). A mark lets a ticket pass the board's
/// "Only tickets with" rules; a "Never tickets with" rule still stops it.
/// Jira does not change. The mark goes when the ticket gets a run.
static READY: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

fn ready_path() -> std::path::PathBuf {
    crate::config::app_data_dir().join("autopilot-ready.json")
}

/// All marks.
pub fn ready_marks() -> BTreeSet<String> {
    READY.lock().unwrap().get_or_insert_with(|| crate::store::load_json(&ready_path())).clone()
}

fn save_ready(marks: BTreeSet<String>) {
    crate::store::save_json(&ready_path(), &marks);
    *READY.lock().unwrap() = Some(marks);
}

/// "Ready for Autopilot" and "Not ready" in the ticket panel and the
/// Autopilot panel.
pub fn set_ready(sh: &S, board: &str, key: &str, ready: bool) -> Result<()> {
    if !sh.config().boards.iter().any(|b| b.id == board) {
        anyhow::bail!("There is no board \"{board}\".");
    }
    let mut marks = ready_marks();
    let changed = if ready { marks.insert(engine::hold_key(board, key)) } else { marks.remove(&engine::hold_key(board, key)) };
    if !changed {
        return Ok(());
    }
    save_ready(marks);
    log_on(board, "mark", key, if ready { format!("{key} is ready for Autopilot") } else { format!("{key} is not ready for Autopilot") }, "You changed it in the app.");
    sh.emit();
    Ok(())
}

/// Removes the marks of tickets that have a run: Autopilot or the user started them.
fn drop_used_marks(with_runs: &BTreeSet<String>) {
    let marks = ready_marks();
    let keep: BTreeSet<String> = marks.iter().filter(|m| !with_runs.contains(m.split_once(':').map_or(m.as_str(), |(_, k)| k))).cloned().collect();
    if keep.len() != marks.len() {
        save_ready(keep);
    }
}

/// A Jira or GitLab time. Jira writes `2026-01-02T10:00:00.000+0000`.
fn parse_time_any(s: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(s).ok().or_else(|| chrono::DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f%z").ok())
}

/// The values of a ticket for a list filter of the board. The same as the
/// `values` of `FILTERS` in ui/app.js.
fn filter_values(t: &crate::jira::Ticket, filter: &str, m: &MrInfo) -> Vec<String> {
    let mr = m.mrs.get(&t.key);
    // A GitLab card: its key is `group/app!12`.
    let mr_card = !t.source.is_empty() && t.key.contains('!');
    match filter {
        "statuses" => vec![t.status.clone()],
        "types" => vec![t.issue_type.clone()],
        "priorities" => vec![t.priority.clone()],
        "labels" => t.labels.clone(),
        "components" => t.components.clone(),
        "mrs" => match mr {
            None if m.unknown.contains(&t.key) => vec!["unknown".into()],
            None => vec!["none".into()],
            Some(mr) if mr.state == "merged" && t.status_category == "done" => vec!["merged".into()],
            Some(mr) if mr.state == "merged" => vec!["merged".into(), "mergedNotDone".into()],
            Some(mr) if mr.state == "closed" => vec!["closed".into()],
            Some(mr) => vec![if mr.draft { "draft" } else { "open" }.into()],
        },
        "repos" => vec![mr.map(|m| m.project_path.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| if mr_card { t.project_name.clone() } else { String::new() })],
        "authors" => vec![mr.map(|m| m.author.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| if mr_card { t.reporter.clone() } else { String::new() })],
        "pipelines" => vec![match mr.map(|m| m.pipeline_status.as_str()) {
            None => String::new(),
            Some("") => "No pipeline".into(),
            Some("success") => "Passed".into(),
            Some("failed") => "Failed".into(),
            Some("running" | "pending" | "created" | "preparing" | "waiting_for_resource" | "scheduled") => "Running".into(),
            Some(s) => {
                let s = s.replace('_', " ");
                let mut c = s.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        }],
        _ => vec![],
    }
}

/// True when the board's saved filters show the ticket: the same test as
/// `passesFilter` in ui/app.js. The search box and the project list are not
/// saved: they do not hide a ticket from Autopilot.
pub fn shown(t: &crate::jira::Ticket, f: &BoardFilter, m: &MrInfo) -> bool {
    let old = |at: chrono::DateTime<chrono::FixedOffset>| at < chrono::Utc::now() - chrono::Duration::days(f.created_days as i64);
    if f.created_days > 0 && parse_time_any(&t.created).is_some_and(old) {
        return false;
    }
    let lists: [(&str, &Vec<String>); 9] = [
        ("statuses", &f.statuses),
        ("types", &f.types),
        ("priorities", &f.priorities),
        ("labels", &f.labels),
        ("components", &f.components),
        ("mrs", &f.mrs),
        ("repos", &f.repos),
        ("authors", &f.authors),
        ("pipelines", &f.pipelines),
    ];
    lists.iter().all(|(k, want)| want.is_empty() || filter_values(t, k, m).iter().any(|v| want.contains(v)))
}

/// The tickets of the board to start, in order, and the ones in the lane it
/// skips. A ticket that the board filters hide is in neither list: Autopilot
/// starts only the tickets that the user sees.
pub fn queue(b: &Board, tickets: &[BoardTicket], runs: &BTreeMap<String, Run>, mrs: &MrInfo) -> (Vec<QueueItem>, Vec<QueueItem>) {
    let ap = &b.autopilot;
    let lane = from_lane(b);
    let board = b.id.as_str();
    let mut take: Vec<&BoardTicket> = Vec::new();
    let mut skip = Vec::new();
    let item = |b: &BoardTicket, reason: String, markable: bool| QueueItem {
        key: b.ticket.key.clone(),
        summary: b.ticket.summary.clone(),
        priority: b.ticket.priority.clone(),
        reason,
        marked: mrs.ready.contains(&engine::hold_key(board, &b.ticket.key)),
        markable,
    };
    let filter = &b.filter;
    for b in tickets.iter().filter(|t| t.board == board && t.column == lane && shown(&t.ticket, filter, mrs)) {
        let marked = mrs.ready.contains(&engine::hold_key(board, &b.ticket.key));
        let mut markable = false;
        let reason = if runs.contains_key(&b.ticket.key) {
            Some("It had an agent run".to_string())
        } else if let Some(r) = never_block(&b.ticket, ap) {
            Some(r)
        } else if let Some(r) = only_block(&b.ticket, ap).filter(|_| !marked) {
            markable = true;
            Some(r)
        } else {
            not_started(board, &b.ticket.key).map(|e| format!("Could not start: {e}"))
        };
        match reason {
            Some(r) => skip.push(item(b, r, markable)),
            None => take.push(b),
        }
    }
    take.sort_by(|a, b| {
        let by_age = a.ticket.created.cmp(&b.ticket.created);
        if ap.order == "oldest" {
            by_age
        } else {
            priority_rank(&a.ticket.priority).cmp(&priority_rank(&b.ticket.priority)).then(by_age)
        }
    });
    (take.into_iter().map(|b| item(b, String::new(), false)).collect(), skip)
}

/// The tickets of the board in Autopilot's line, the marked tickets, and the
/// skipped tickets of the lane that a mark lets in.
fn ap_tickets(b: &Board, tickets: &[BoardTicket], runs: &BTreeMap<String, Run>, mrs: &MrInfo, next: &[QueueItem], skipped: &[QueueItem]) -> BTreeMap<String, ApTicket> {
    let mut out: BTreeMap<String, ApTicket> = next
        .iter()
        .enumerate()
        .map(|(i, q)| (q.key.clone(), ApTicket { place: i as u32 + 1, marked: q.marked, ..Default::default() }))
        .collect();
    for q in skipped.iter().filter(|q| q.marked || q.markable) {
        out.insert(q.key.clone(), ApTicket { place: 0, marked: q.marked, markable: q.markable, reason: q.reason.clone() });
    }
    // Marked tickets that are not in the lane, or that the filters hide.
    let lane = from_lane(b);
    for t in tickets.iter().filter(|t| t.board == b.id && !runs.contains_key(&t.ticket.key)) {
        if out.contains_key(&t.ticket.key) || !mrs.ready.contains(&engine::hold_key(&b.id, &t.ticket.key)) {
            continue;
        }
        let reason = if let Some(r) = never_block(&t.ticket, &b.autopilot) {
            r
        } else if t.column != lane {
            format!("Starts when it is in {}", b.lane(&lane).map(|l| l.name.as_str()).unwrap_or("the Autopilot lane"))
        } else {
            "Hidden by the filters".to_string()
        };
        out.insert(t.ticket.key.clone(), ApTicket { place: 0, marked: true, markable: false, reason });
    }
    out
}

// ---------------------------------------------------------------- budget

/// (when it was counted, USD today)
static SPENT: Mutex<Option<(std::time::Instant, String, f64)>> = Mutex::new(None);

fn spent_today() -> Option<f64> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    SPENT.lock().unwrap().as_ref().filter(|(_, d, _)| *d == today).map(|(_, _, v)| *v)
}

/// Counts today's cost again when it is older than 5 minutes. Only with a budget.
async fn count_spent(sh: &S) {
    if !sh.config().boards.iter().any(|b| b.autopilot.daily_budget > 0.0) {
        return;
    }
    let today = Local::now().format("%Y-%m-%d").to_string();
    let fresh = SPENT
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(at, d, _)| *d == today && at.elapsed() < std::time::Duration::from_secs(300));
    if fresh {
        return;
    }
    let sh2 = sh.clone();
    let Ok(v) = tokio::task::spawn_blocking(move || crate::stats::cost_on_day(&sh2, Local::now().date_naive())).await else {
        return;
    };
    *SPENT.lock().unwrap() = Some((std::time::Instant::now(), today, v));
}

// ---------------------------------------------------------------- log

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LogEntry {
    pub at: String,
    /// start | retry | move | fix | stop | answer | ask | merge | error | pause | mark
    pub kind: String,
    /// The board id. Empty: the board of the ticket's run.
    pub board: String,
    pub key: String,
    pub text: String,
    pub detail: String,
}

fn log_path() -> std::path::PathBuf {
    crate::config::app_data_dir().join("autopilot-log.json")
}

static LOG: Mutex<Option<Vec<LogEntry>>> = Mutex::new(None);

/// All entries, oldest first.
pub fn read_log() -> Vec<LogEntry> {
    let mut g = LOG.lock().unwrap();
    g.get_or_insert_with(|| {
        crate::store::load_json(&log_path())
    })
    .clone()
}

pub fn log(kind: &str, key: &str, text: impl Into<String>, detail: impl Into<String>) {
    log_on("", kind, key, text, detail)
}

/// A log entry about a board, for a step with no run (or before the run).
pub fn log_on(board: &str, kind: &str, key: &str, text: impl Into<String>, detail: impl Into<String>) {
    let e = LogEntry {
        at: chrono::Utc::now().to_rfc3339(),
        kind: kind.into(),
        board: board.into(),
        key: key.into(),
        text: text.into(),
        detail: detail.into(),
    };
    crate::debug::log("autopilot", &format!("{} {}: {}", e.kind, e.key, e.text));
    let all = {
        let mut list = read_log();
        list.push(e);
        let n = list.len();
        if n > 300 {
            list.drain(..n - 300);
        }
        *LOG.lock().unwrap() = Some(list.clone());
        list
    };
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&all) {
        let _ = std::fs::write(path, text);
    }
}

// ---------------------------------------------------------------- actions

/// One Autopilot pass over each board whose Autopilot is on: tries failed
/// runs again, then starts tickets. The engine calls it every 30 seconds.
/// True while a tick runs. The 30 s loop and a save of the settings can both
/// start one; a second tick at the same time could start a ticket twice.
static TICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A tick was asked for while one ran: the running tick does one more pass,
/// with the settings of then (for example, a save that turned Autopilot on).
static AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub async fn tick(sh: &S) {
    use std::sync::atomic::Ordering;
    AGAIN.store(true, Ordering::Release);
    loop {
        if TICKING.swap(true, Ordering::AcqRel) {
            // The tick that runs sees AGAIN.
            return;
        }
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                TICKING.store(false, Ordering::Release);
            }
        }
        {
            let _done = Done;
            while AGAIN.swap(false, Ordering::AcqRel) {
                pass(sh).await;
            }
        }
        // Asked again after the last check, before TICKING went false.
        if !AGAIN.load(Ordering::Acquire) {
            return;
        }
    }
}

async fn pass(sh: &S) {
    let cfg = sh.config();
    // Also while Autopilot is off or paused: a ticket that the user started
    // keeps no mark, so "Forget this run" does not put it back in the line.
    let with_runs: BTreeSet<String> = sh.runs.lock().unwrap().keys().cloned().collect();
    drop_used_marks(&with_runs);
    merges(sh, &cfg).await;
    if !cfg.boards.iter().any(|b| b.autopilot.active()) {
        return;
    }
    count_spent(sh).await;
    let snap = sh.snapshot();
    // The agents of all boards share the slots of each board's limit.
    let mut working = working(&snap.runs);
    for b in cfg.boards.iter().filter(|b| b.autopilot.active()) {
        tick_board(sh, &cfg, b, &snap, &mut working).await;
    }
}

async fn tick_board(sh: &S, cfg: &Config, b: &Board, snap: &engine::Snapshot, working: &mut u32) {
    let ap = b.autopilot.clone();
    let now = Local::now().naive_local();
    let t3 = snap.t3_online;
    let runs: Vec<&Run> = snap.runs.values().filter(|r| r.board == b.id).collect();

    // Tries: the run keeps its slot, so the number of agents does not stop them.
    if ap.retries > 0 && matches!(gate(&ap, t3, 0, spent_today(), now), Gate::Open | Gate::Agents) {
        for r in runs.iter().filter(|r| r.phase == Phase::Failed && r.retryable && !r.live) {
            if r.auto_tries >= ap.retries || minutes_since(&r.phase_since) < ap.retry_wait_min as i64 {
                continue;
            }
            try_again(sh, r).await;
        }
    }

    // Questions: a stand-in answers. Like a try, the run keeps its slot.
    if ap.questions == "standin" && matches!(gate(&ap, t3, 0, spent_today(), now), Gate::Open | Gate::Agents) {
        for r in runs.iter().filter(|r| wants_standin(r)) {
            if let Some(claim) = engine::Claim::take(&STANDIN_BUSY, r.key.clone()) {
                let (sh2, key) = (sh.clone(), r.key.clone());
                tauri::async_runtime::spawn(async move {
                    standin(&sh2, &key).await;
                    drop(claim);
                });
            }
        }
    }

    // Merge request fixes: before new starts, so that work ends first.
    if ap.fix_pipeline || ap.fix_conflicts {
        for r in runs.iter() {
            let fix = mr_fix(&ap, r);
            if fix == MrFix::None {
                continue;
            }
            let gives_up = matches!(fix, MrFix::StopPipeline | MrFix::StopConflicts);
            if !gives_up && gate(&ap, t3, *working, spent_today(), now) != Gate::Open {
                continue;
            }
            if fix_mr(sh, &ap, r, fix).await {
                *working += 1;
            }
        }
    }

    // Starts: one free slot each.
    if !ap.pick_up {
        return;
    }
    let ready = ready_marks();
    let (next, _) = queue(b, &snap.tickets, &snap.runs, &MrInfo { mrs: &snap.mrs, unknown: &snap.mr_unknown, ready: &ready });
    for q in next {
        if gate(&ap, t3, *working, spent_today(), now) != Gate::Open {
            break;
        }
        match start(sh, cfg, b, &q.key, false).await {
            Ok(()) => *working += 1,
            Err(e) => {
                let msg = first_line(&e.to_string());
                note_not_started(&b.id, &q.key, msg.clone());
                log_on(&b.id, "error", &q.key, format!("Could not start {}", q.key), msg);
                sh.emit();
            }
        }
    }
    // A ticket that left this board's lane can be tried again when it comes
    // back. The entries of the tickets on other boards stay: their boards
    // clean them on their own ticks.
    let lane = from_lane(b);
    if let Some(m) = NOT_STARTED.lock().unwrap().as_mut() {
        m.retain(|(board, k), _| board != &b.id || snap.tickets.iter().any(|t| &t.ticket.key == k && t.board == b.id && t.column == lane));
    }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or_default().to_string()
}

fn minutes_since(ts: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|d| chrono::Utc::now().signed_duration_since(d).num_minutes())
        .unwrap_or(i64::MAX)
}

/// Why Autopilot takes this ticket, for the log and the timeline.
fn why(b: &Board) -> String {
    let rules: Vec<String> = b
        .autopilot
        .only
        .iter()
        .filter(|r| !r.value.trim().is_empty())
        .map(|r| format!("{} {}", field_name(&r.field).to_lowercase(), r.value.trim()))
        .collect();
    let lane = engine::lane_name(b, &from_lane(b));
    if rules.is_empty() {
        format!("Next in {lane} · a slot was free")
    } else {
        crate::t3::capitalize(&format!("{} · next in {lane} · a slot was free", rules.join(", ")))
    }
}

/// Starts the agent like the start dialog does, with the settings of
/// Settings → Agents, and lets the agent find the repository. `again`: a try
/// after a failure, which has its own event and log entry.
async fn start(sh: &S, cfg: &Config, b: &Board, key: &str, again: bool) -> Result<()> {
    let d = engine::draft(sh, &b.id, key).await?;
    // The start dialog remembers the user's last choices: keep them.
    let keep = (cfg.last_project_id.clone(), cfg.last_environment_id.clone(), cfg.last_mr_early);
    let res = engine::dispatch(
        sh,
        DispatchRequest {
            key: key.to_string(),
            project_id: None,
            base_branch: String::new(),
            branch: d.branch,
            implement: cfg.agents.implement.clone(),
            qa: cfg.agents.qa.clone(),
            qa_enabled: true,
            mr_early: cfg.last_mr_early,
            prompt: d.prompt,
            environment_id: None,
            lane: None,
            board: Some(b.id.clone()),
        },
    )
    .await;
    {
        let mut c = sh.config.lock().unwrap();
        (c.last_project_id, c.last_environment_id, c.last_mr_early) = keep;
        let _ = c.save();
    }
    res?;
    if again {
        sh.update(key, |r| r.autopilot = true);
        return Ok(());
    }
    let reason = why(b);
    sh.update(key, |r| {
        r.autopilot = true;
        r.event("autopilot", "Autopilot started the agent").detail = reason.clone();
    });
    log("start", key, format!("Started {key}"), reason);
    Ok(())
}

/// Tries a failed run again. A run with no thread starts again from the start.
async fn try_again(sh: &S, r: &Run) {
    let n = r.auto_tries + 1;
    let b = sh.board(&r.board);
    let of = b.autopilot.retries;
    let cause = r.events.iter().rev().find(|e| e.kind == "error").map(|e| e.text.clone()).unwrap_or_default();
    let has_thread = r.impl_thread.as_ref().is_some_and(|t| !t.id.is_empty());
    sh.update(&r.key, |x| {
        x.auto_tries = n;
        x.event("autopilot", format!("Autopilot tries again ({n} of {of})")).detail = cause.clone();
    });
    log("retry", &r.key, format!("Tried {} again ({n} of {of})", r.key), cause);
    let res = if has_thread {
        engine::retry(sh, &r.key).await
    } else if r.autopilot {
        // The agent never started: start the ticket again. The new run keeps
        // the old timeline.
        let cfg = sh.config();
        let old = sh.get_run(&r.key).map(|x| x.events).unwrap_or_default();
        sh.remove_run(&r.key);
        start(sh, &cfg, &b, &r.key, true).await.inspect(|_| {
            sh.update(&r.key, |x| {
                x.auto_tries = n;
                let new = std::mem::take(&mut x.events);
                x.events = old.clone();
                x.events.extend(new);
            });
        })
    } else {
        Err(anyhow::anyhow!("The agent did not start. Start it again from the card."))
    };
    if let Err(e) = res {
        let msg = e.to_string();
        if sh.get_run(&r.key).is_none() {
            // The run is gone, so the queue must not take the ticket again.
            note_not_started(&b.id, &r.key, first_line(&msg));
        }
        sh.update(&r.key, |x| {
            x.retryable = false;
            x.event("error", "Autopilot could not try again").detail = msg.clone();
        });
        log("error", &r.key, format!("Could not try {} again", r.key), msg);
    }
}

/// Conflict fixes for one run, at most.
pub const CONFLICT_TRIES: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MrFix {
    None,
    Pipeline,
    Conflicts,
    /// The tries are used: say so once.
    StopPipeline,
    StopConflicts,
}

/// What Autopilot does now with the merge request of a run whose work is
/// complete. Conflicts come first: the rebase starts a new pipeline.
pub fn mr_fix(ap: &Autopilot, r: &Run) -> MrFix {
    if r.live || !r.fixing.is_empty() || !matches!(r.phase, Phase::Passed | Phase::ImplDone) {
        return MrFix::None;
    }
    if !r.impl_thread.as_ref().is_some_and(|t| !t.id.is_empty()) {
        return MrFix::None;
    }
    let Some(mr) = r.mr.as_ref().filter(|m| m.state == "opened") else { return MrFix::None };
    if ap.fix_conflicts && mr.has_conflicts && !mr.sha.is_empty() && mr.sha != r.auto_conflict_sha {
        return if r.auto_conflict_fixes < CONFLICT_TRIES { MrFix::Conflicts } else { MrFix::StopConflicts };
    }
    if ap.fix_pipeline && mr.pipeline_status == "failed" && mr.pipeline_id != 0 && mr.pipeline_id != r.auto_pipeline_id {
        return if r.auto_pipeline_fixes < ap.pipeline_tries { MrFix::Pipeline } else { MrFix::StopPipeline };
    }
    MrFix::None
}

/// Does `fix` for the run. True when an agent turn started.
async fn fix_mr(sh: &S, ap: &Autopilot, r: &Run, fix: MrFix) -> bool {
    let Some(mr) = r.mr.clone() else { return false };
    let key = r.key.clone();
    let n = mr.iid;
    match fix {
        MrFix::StopPipeline | MrFix::StopConflicts => {
            let (what, tries) = if fix == MrFix::StopPipeline {
                ("pipeline", ap.pipeline_tries)
            } else {
                ("merge conflicts", CONFLICT_TRIES)
            };
            let text = format!("Autopilot stopped fixing the {what} of !{n}");
            let detail = format!(
                "It sent {tries} fix{} already. Fix it on the Merge request tab.",
                if tries == 1 { "" } else { "es" }
            );
            sh.update(&key, |x| {
                if fix == MrFix::StopPipeline {
                    x.auto_pipeline_id = mr.pipeline_id;
                } else {
                    x.auto_conflict_sha = mr.sha.clone();
                }
                x.event("autopilot", text.clone()).detail = detail.clone();
            });
            log("stop", &key, format!("Stopped fixing the {what} of {key}"), detail);
            false
        }
        MrFix::Pipeline | MrFix::Conflicts => {
            let pipeline = fix == MrFix::Pipeline;
            let (i, of) = if pipeline {
                (r.auto_pipeline_fixes + 1, ap.pipeline_tries)
            } else {
                (r.auto_conflict_fixes + 1, CONFLICT_TRIES)
            };
            let what = if pipeline { "pipeline" } else { "conflict" };
            sh.update(&key, |x| {
                if pipeline {
                    x.auto_pipeline_fixes = i;
                    x.auto_pipeline_id = mr.pipeline_id;
                } else {
                    x.auto_conflict_fixes = i;
                    x.auto_conflict_sha = mr.sha.clone();
                }
                x.event("autopilot", format!("Autopilot sent the {what} fix ({i} of {of})")).detail =
                    if pipeline { mr.pipeline_url.clone() } else { mr.web_url.clone() };
            });
            match engine::fix_mr(sh, &key, if pipeline { "pipeline" } else { "conflicts" }).await {
                Ok(()) => {
                    let detail = if pipeline {
                        // fix_mr put the failed jobs on its event.
                        let jobs = sh
                            .get_run(&key)
                            .and_then(|x| x.events.iter().rev().find(|e| e.kind == "start").map(|e| e.items.clone()))
                            .unwrap_or_default();
                        if jobs.is_empty() {
                            format!("The pipeline of !{n} failed")
                        } else {
                            format!("Failed jobs: {}", jobs.join(", "))
                        }
                    } else {
                        format!("!{n} has conflicts with {}", mr.target_branch)
                    };
                    log("fix", &key, format!("Sent the {what} fix to {key} ({i} of {of})"), detail);
                    true
                }
                Err(e) => {
                    let msg = e.to_string();
                    sh.event_detail(&key, "error", format!("Autopilot could not send the {what} fix"), msg.clone());
                    log("error", &key, format!("Could not send the {what} fix to {key}"), msg);
                    false
                }
            }
        }
        MrFix::None => false,
    }
}

/// Stand-in answers for one run, at most. Then the questions wait for the user.
pub const STANDIN_MAX: u32 = 3;

/// The runs whose question a stand-in works on now.
static STANDIN_BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// An agent waits for an answer that the stand-in did not take yet.
pub fn wants_standin(r: &Run) -> bool {
    r.phase == Phase::NeedsInput
        && !r.live
        && r.pending_requests == 0
        && !r.question.trim().is_empty()
        && r.question != r.standin_question
        && r.standin_answers < STANDIN_MAX
        && r.thread(r.waiting_on).is_some_and(|t| !t.id.is_empty())
}

/// A short agent turn in "No project" with the ticket, the question and the
/// agent's checkout. It answers only when it is sure; else the question waits.
async fn standin(sh: &S, key: &str) {
    let Some(r) = sh.get_run(key).filter(wants_standin) else { return };
    let cfg = sh.config();
    let question = r.question.clone();
    // Taken: whatever happens, the stand-in does not take this question again.
    sh.update(key, |x| x.standin_question = question.clone());
    let fail = |why: String| {
        sh.event_detail(key, "error", "The stand-in could not answer, so the question waits for you", why.clone());
        log("error", key, format!("The stand-in could not answer {key}"), why);
    };
    let ticket = match sh.ticket(key) {
        Some(t) => t,
        None => match sh.jira() {
            Ok(j) => match j.issue(key).await {
                Ok(t) => t,
                Err(e) => return fail(e.to_string()),
            },
            Err(e) => return fail(e.to_string()),
        },
    };
    let project_id = match sh.t3.no_project_id() {
        Ok(id) => id,
        Err(e) => return fail(e.to_string()),
    };
    let asker = if r.waiting_on == engine::Agent::Qa { "QA agent" } else { "developer agent" };
    let thread = r.impl_thread.clone().unwrap_or_default();
    let worktree = thread.worktree_path.clone();
    let branch = r.work_branch();
    let msg = crate::prompts::standin_message(&ticket, asker, &question, &worktree, &branch, &r.impl_summary);
    let target = crate::t3::TurnTarget::scratch(project_id, format!("{key} · stand-in answer"), cfg.agents.qa.clone());
    let label = sh.t3.harness_label(&cfg.agents.qa, "");
    sh.event(key, "autopilot", format!("A stand-in reads the question · {label}"));
    let res = match sh.t3.run_turn(&target, &msg, &crate::prompts::standin_schema()).await {
        Ok(res) => res,
        Err(e) => return fail(e.to_string()),
    };
    let Some(out) = res.output else {
        return fail(res.why("No answer"));
    };
    let sure = out["sure"].as_bool().unwrap_or(false);
    let answer = out["answer"].as_str().unwrap_or_default().trim().to_string();
    let reason = out["reason"].as_str().unwrap_or_default().trim().to_string();
    // The user may have answered in the meantime.
    if !sh.get_run(key).is_some_and(|x| x.phase == Phase::NeedsInput && x.question == question) {
        return;
    }
    if !sure || answer.is_empty() {
        sh.event_detail(key, "autopilot", "The stand-in was not sure, so the question waits for you", reason.clone());
        log("ask", key, format!("Left the question of {key} to you"), reason);
        return;
    }
    let detail = format!("Question: {}\n\nAnswer: {answer}\n\nWhy: {reason}", question.trim());
    sh.update(key, |x| x.standin_answers += 1);
    match engine::send_answer(sh, key, &answer, "The stand-in answered for you", &detail).await {
        Ok(()) => log("answer", key, format!("Answered the question of {key}"), clip(&answer, 160)),
        Err(e) => fail(e.to_string()),
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>().trim_end())
    }
}

/// The "Merge when approved" step: each card in a lane with that step whose
/// merge request can merge. Not on a paused board. It starts no agent, so the
/// working hours and the budget do not stop it.
async fn merges(sh: &S, cfg: &Config) {
    let boards: Vec<(&Board, Vec<&str>)> = cfg
        .boards
        .iter()
        .filter(|b| !b.autopilot.paused)
        .map(|b| (b, b.lanes.iter().filter(|l| l.has(step::MERGE)).map(|l| l.id.as_str()).collect::<Vec<_>>()))
        .filter(|(_, lanes)| !lanes.is_empty())
        .collect();
    if boards.is_empty() {
        return;
    }
    let runs = sh.snapshot().runs;
    // Two tickets can share one merge request: merge it once.
    let mut done = std::collections::HashSet::new();
    for (b, lanes) in boards {
        for r in runs.values().filter(|r| r.board == b.id && can_merge(r)) {
            if !lanes.contains(&engine::ticket_lane(sh, &b.id, &r.key).as_str()) {
                continue;
            }
            let id = r.mr.as_ref().map(|m| (m.project_id, m.project_path.clone(), m.iid));
            if done.insert(id) {
                merge(sh, r).await;
            }
        }
    }
}

/// The merge request can merge: the agent finished (and QA passed, when it
/// ran), at least one reviewer approved (and all that GitLab requires), the
/// pipeline passed, and GitLab says it is mergeable. Nothing here approves.
pub fn can_merge(r: &Run) -> bool {
    let Some(m) = r.mr.as_ref() else { return false };
    matches!(r.phase, Phase::Passed | Phase::ImplDone)
        && !r.live
        && r.fixing.is_empty()
        && m.state == "opened"
        && !m.draft
        && !m.has_conflicts
        && m.can_merge
        && !m.auto_merge
        && m.train_status.is_empty()
        && m.pipeline_status == "success"
        && m.approved_by >= m.approvals_required.max(1)
        && m.merge_status == "mergeable"
        && !m.sha.is_empty()
        && m.sha != r.auto_merge_sha
        && qa_saw(&r.qa_commit, &m.sha)
}

/// QA reviewed this head commit. QA gives its commit, full or short; a run
/// with no QA commit (no QA, or an old run) counts as checked.
fn qa_saw(qa: &str, head: &str) -> bool {
    let qa = qa.trim();
    qa.is_empty() || (qa.len() >= 7 && head.starts_with(qa)) || qa == head
}

async fn merge(sh: &S, r: &Run) {
    let Some(m) = r.mr.clone() else { return };
    let key = r.key.clone();
    let n = m.iid;
    let train = m.merge_trains;
    let why = format!(
        "{} approval{} · the pipeline passed",
        m.approved_by,
        if m.approved_by == 1 { "" } else { "s" }
    );
    sh.update(&key, |x| {
        x.auto_merge_sha = m.sha.clone();
        let text = if train { format!("The merge step adds !{n} to the merge train") } else { format!("The merge step merges !{n}") };
        x.event("autopilot", text).detail = why.clone();
    });
    match engine::mr_action_at(sh, &key, if train { "train" } else { "merge" }, "Prompt Factory", &m.sha).await {
        Ok(()) => {
            let text = if train { format!("Added {key} to the merge train (!{n})") } else { format!("Merged {key} (!{n})") };
            log("merge", &key, text, why);
        }
        Err(e) => {
            let msg = e.to_string();
            sh.event_detail(&key, "error", format!("Could not merge !{n}"), msg.clone());
            log("error", &key, format!("Could not merge {key} (!{n})"), msg);
        }
    }
}

/// QA failed its last round. With "Move to a lane", the card goes to that
/// lane, and the run waits there for the user.
pub async fn after_qa_stop(sh: &S, key: &str, rounds: u32) {
    let b = sh.board(&sh.board_of(key));
    let ap = &b.autopilot;
    if ap.paused || ap.qa_fail != "lane" {
        return;
    }
    let Some(lane) = b.lane(&ap.qa_fail_lane).cloned() else { return };
    if engine::ticket_lane(sh, &b.id, key) == lane.id {
        return;
    }
    let text = format!("QA failed {rounds} round{}", if rounds == 1 { "" } else { "s" });
    sh.update(key, |r| {
        r.event("autopilot", format!("Autopilot moved the card to {}", lane.name)).detail = text.clone();
        r.question = format!("{} Autopilot moved the card to {}.", r.question.trim_end(), lane.name);
    });
    log("move", key, format!("Moved {key} to {}", lane.name), text);
    engine::move_by_autopilot(sh, key, &lane.id).await;
}

/// The top-bar switch of a board.
pub fn set_paused(sh: &S, board: &str, paused: bool) -> Result<()> {
    let name = {
        let mut cfg = sh.config.lock().unwrap();
        let b = cfg.board_mut(board).ok_or_else(|| anyhow::anyhow!("There is no board \"{board}\"."))?;
        if b.autopilot.paused == paused {
            return Ok(());
        }
        b.autopilot.paused = paused;
        let name = b.name.clone();
        cfg.save()?;
        name
    };
    log_on(board, "pause", "", if paused { format!("Paused on {name}") } else { format!("Started again on {name}") }, "");
    sh.emit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WorkHours;
    use crate::jira::Ticket;

    fn t(key: &str, prio: &str, created: &str, labels: &[&str]) -> BoardTicket {
        BoardTicket {
            ticket: Ticket {
                key: key.into(),
                summary: key.into(),
                priority: prio.into(),
                created: created.into(),
                issue_type: "Task".into(),
                labels: labels.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
            board: crate::config::FIRST_BOARD.into(),
            column: "todo".into(),
            hold: None,
        }
    }

    fn cfg() -> Board {
        let mut c = Board::default();
        c.autopilot.pick_up = true;
        c
    }

    #[test]
    fn rules_pick_and_skip() {
        let c = cfg();
        let tickets = vec![
            t("A-1", "Low", "2026-01-01", &["agent-ok"]),
            t("A-2", "High", "2026-01-03", &["agent-ok"]),
            t("A-3", "High", "2026-01-02", &["agent-ok"]),
            t("A-4", "Highest", "2026-01-01", &[]),
            t("A-5", "Highest", "2026-01-01", &["agent-ok", "no-agent"]),
        ];
        let (next, skip) = queue(&c, &tickets, &BTreeMap::new(), &no_mrs());
        let keys: Vec<&str> = next.iter().map(|q| q.key.as_str()).collect();
        assert_eq!(keys, ["A-3", "A-2", "A-1"]);
        assert_eq!(skip.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["A-4", "A-5"]);
        assert_eq!(skip[0].reason, "No label agent-ok");
        assert_eq!(skip[1].reason, "Label: no-agent");

        let mut c2 = cfg();
        c2.autopilot.order = "oldest".into();
        let (next, _) = queue(&c2, &tickets, &BTreeMap::new(), &no_mrs());
        assert_eq!(next[0].key, "A-1");
    }

    /// Why a ticket does not pass the rules, with no mark. None: it passes.
    fn rule_block(t: &Ticket, ap: &Autopilot) -> Option<String> {
        never_block(t, ap).or_else(|| only_block(t, ap))
    }

    fn no_mrs() -> MrInfo<'static> {
        static NONE: BTreeMap<String, MergeRequest> = BTreeMap::new();
        static NO_MARKS: BTreeSet<String> = BTreeSet::new();
        MrInfo { mrs: &NONE, unknown: &[], ready: &NO_MARKS }
    }

    #[test]
    fn a_marked_ticket_passes_the_only_rules() {
        let c = cfg();
        let mut never = t("A-3", "Low", "2026-01-01", &["no-agent"]);
        never.column = "todo".into();
        let mut elsewhere = t("A-4", "Low", "2026-01-01", &[]);
        elsewhere.column = "inProgress".into();
        let tickets = vec![t("A-1", "Low", "2026-01-01", &["agent-ok"]), t("A-2", "High", "2026-01-02", &[]), never, elsewhere];
        // No marks: A-2 has no label agent-ok, and a mark would let it in.
        let (next, skip) = queue(&c, &tickets, &BTreeMap::new(), &no_mrs());
        assert_eq!(next.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["A-1"]);
        assert!(skip.iter().find(|q| q.key == "A-2").unwrap().markable);
        assert!(!skip.iter().find(|q| q.key == "A-3").unwrap().markable, "a Never rule: a mark does not help");

        let board = crate::config::FIRST_BOARD;
        let marks: BTreeSet<String> = ["A-2", "A-3", "A-4"].iter().map(|k| engine::hold_key(board, k)).collect();
        let m = MrInfo { ready: &marks, ..no_mrs() };
        let (next, skip) = queue(&c, &tickets, &BTreeMap::new(), &m);
        assert_eq!(next.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["A-2", "A-1"]);
        assert!(next[0].marked);
        assert_eq!(skip.iter().find(|q| q.key == "A-3").unwrap().reason, "Label: no-agent");

        let all = ap_tickets(&c, &tickets, &BTreeMap::new(), &m, &next, &skip);
        assert_eq!(all["A-2"].place, 1);
        assert_eq!(all["A-1"].place, 2);
        assert!(all["A-3"].marked && all["A-3"].reason == "Label: no-agent");
        assert!(all["A-4"].reason.starts_with("Starts when it is in "), "{}", all["A-4"].reason);

        // A mark on another board does not count here.
        let other: BTreeSet<String> = [engine::hold_key("other", "A-2")].into();
        let (next, _) = queue(&c, &tickets, &BTreeMap::new(), &MrInfo { ready: &other, ..no_mrs() });
        assert_eq!(next.len(), 1);
    }

    #[test]
    fn a_ticket_the_filters_hide_is_not_taken() {
        let mut c = cfg();
        let mut bug = t("A-2", "Highest", "2026-01-01", &["agent-ok"]);
        bug.ticket.issue_type = "Bug".into();
        let tickets = vec![t("A-1", "Low", "2026-01-01", &["agent-ok"]), bug];
        c.filter.types = vec!["Task".into()];
        let (next, skip) = queue(&c, &tickets, &BTreeMap::new(), &no_mrs());
        assert_eq!(next.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["A-1"]);
        assert!(skip.is_empty(), "a hidden ticket is not in the skipped list");

        // The merge request filter: a ticket with no merge request (searched) is "none".
        c.filter.types.clear();
        c.filter.mrs = vec!["open".into()];
        assert!(queue(&c, &tickets, &BTreeMap::new(), &no_mrs()).0.is_empty());
        c.filter.mrs = vec!["none".into()];
        assert_eq!(queue(&c, &tickets, &BTreeMap::new(), &no_mrs()).0.len(), 2);
        let unknown = vec!["A-1".to_string()];
        let m = MrInfo { unknown: &unknown, ..no_mrs() };
        assert_eq!(queue(&c, &tickets, &BTreeMap::new(), &m).0.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["A-2"]);

        // Created: a Jira time, older than the filter's days.
        c.filter.mrs.clear();
        c.filter.created_days = 7;
        let mut new = t("A-3", "Low", "", &["agent-ok"]);
        new.ticket.created = (chrono::Utc::now() - chrono::Duration::days(1)).format("%Y-%m-%dT%H:%M:%S%.3f%z").to_string();
        let mut old = t("A-4", "Low", "", &["agent-ok"]);
        old.ticket.created = "2025-01-02T10:00:00.000+0000".into();
        let (next, _) = queue(&c, &[new, old], &BTreeMap::new(), &no_mrs());
        assert_eq!(next.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["A-3"]);
    }

    #[test]
    fn a_ticket_with_a_run_is_not_taken() {
        let c = cfg();
        let tickets = vec![t("A-1", "High", "2026-01-01", &["agent-ok"])];
        let mut runs = BTreeMap::new();
        runs.insert("A-1".to_string(), Run { key: "A-1".into(), phase: Phase::Passed, ..Default::default() });
        let (next, skip) = queue(&c, &tickets, &runs, &no_mrs());
        assert!(next.is_empty());
        assert_eq!(skip[0].reason, "It had an agent run");
    }

    #[test]
    fn rules_of_one_field_are_alternatives() {
        let ap = Autopilot {
            only: vec![
                ApRule { field: "type".into(), value: "Bug".into() },
                ApRule { field: "type".into(), value: "Task".into() },
                ApRule { field: "priority".into(), value: "High".into() },
            ],
            never: vec![],
            ..Default::default()
        };
        let mut x = t("A-1", "High", "", &[]).ticket;
        assert_eq!(rule_block(&x, &ap), None);
        x.priority = "Low".into();
        assert_eq!(rule_block(&x, &ap).as_deref(), Some("No priority High"));
        x.priority = "High".into();
        x.issue_type = "Story".into();
        assert_eq!(rule_block(&x, &ap).as_deref(), Some("No type Bug or Task"));
    }

    #[test]
    fn merge_request_fixes() {
        use crate::gitlab::MergeRequest;
        let ap = Autopilot { fix_pipeline: true, fix_conflicts: true, pipeline_tries: 2, ..Default::default() };
        let mut r = Run {
            key: "A-1".into(),
            phase: Phase::Passed,
            impl_thread: Some(engine::ThreadRef { id: "t1".into(), ..Default::default() }),
            mr: Some(MergeRequest {
                iid: 7,
                state: "opened".into(),
                pipeline_status: "failed".into(),
                pipeline_id: 100,
                sha: "abc".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(mr_fix(&ap, &r), MrFix::Pipeline);
        // The same pipeline is sent once.
        r.auto_pipeline_id = 100;
        r.auto_pipeline_fixes = 1;
        assert_eq!(mr_fix(&ap, &r), MrFix::None);
        // A new pipeline failed: the second fix, then Autopilot stops.
        r.mr.as_mut().unwrap().pipeline_id = 101;
        assert_eq!(mr_fix(&ap, &r), MrFix::Pipeline);
        r.auto_pipeline_fixes = 2;
        assert_eq!(mr_fix(&ap, &r), MrFix::StopPipeline);
        // Conflicts come first.
        r.mr.as_mut().unwrap().has_conflicts = true;
        assert_eq!(mr_fix(&ap, &r), MrFix::Conflicts);
        r.auto_conflict_sha = "abc".into();
        assert_eq!(mr_fix(&ap, &r), MrFix::StopPipeline);
        // Not while the work goes on, and not when it is off.
        r.phase = Phase::Qa;
        assert_eq!(mr_fix(&ap, &r), MrFix::None);
        r.phase = Phase::Passed;
        let off = Autopilot::default();
        assert_eq!(mr_fix(&off, &r), MrFix::None);
    }

    #[test]
    fn merge_needs_an_approval_and_a_green_pipeline() {
        use crate::gitlab::MergeRequest;
        let mut r = Run {
            key: "A-1".into(),
            phase: Phase::Passed,
            mr: Some(MergeRequest {
                iid: 7,
                state: "opened".into(),
                pipeline_status: "success".into(),
                merge_status: "mergeable".into(),
                approved_by: 1,
                can_merge: true,
                sha: "abc".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(can_merge(&r));
        let mr = r.mr.as_mut().unwrap();
        mr.approved_by = 0; // No approval rules and no approval: no merge.
        assert!(!can_merge(&r));
        let mr = r.mr.as_mut().unwrap();
        mr.approved_by = 1;
        mr.approvals_required = 2;
        assert!(!can_merge(&r));
        let mr = r.mr.as_mut().unwrap();
        mr.approved_by = 2;
        mr.pipeline_status = "running".into();
        assert!(!can_merge(&r));
        r.mr.as_mut().unwrap().pipeline_status = "success".into();
        assert!(can_merge(&r));
        // One try for each head commit.
        r.auto_merge_sha = "abc".into();
        assert!(!can_merge(&r));
        r.auto_merge_sha.clear();
        // Only the commit that QA checked.
        r.mr.as_mut().unwrap().sha = "abcdef1234567890".into();
        r.qa_commit = "abcdef1".into();
        assert!(can_merge(&r));
        r.qa_commit = "9999999".into();
        assert!(!can_merge(&r), "a push after QA");
        r.qa_commit.clear();
        r.phase = Phase::NeedsYou;
        assert!(!can_merge(&r));
        // A board with no QA step: the finished agent's work merges too.
        r.phase = Phase::ImplDone;
        assert!(can_merge(&r));
        r.phase = Phase::Implementing;
        assert!(!can_merge(&r));
    }

    #[test]
    fn standin_takes_each_question_once() {
        let mut r = Run {
            key: "A-1".into(),
            phase: Phase::NeedsInput,
            question: "Per key or per account?".into(),
            impl_thread: Some(engine::ThreadRef { id: "t1".into(), ..Default::default() }),
            ..Default::default()
        };
        assert!(wants_standin(&r));
        r.standin_question = r.question.clone();
        assert!(!wants_standin(&r));
        r.question = "Another question".into();
        assert!(wants_standin(&r));
        r.standin_answers = STANDIN_MAX;
        assert!(!wants_standin(&r));
    }

    fn at(s: &str) -> chrono::NaiveDateTime {
        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn working_hours() {
        let h = WorkHours { on: true, days: "weekdays".into(), start: "09:00".into(), end: "19:00".into() };
        // 2026-12-07 is a Monday.
        assert!(in_hours(&h, at("2026-12-07 09:00")));
        assert!(!in_hours(&h, at("2026-12-07 19:00")));
        assert!(!in_hours(&h, at("2026-12-06 12:00"))); // Sunday
        assert_eq!(hours_note(&h, at("2026-12-07 10:00")), "Until 19:00");
        assert_eq!(hours_note(&h, at("2026-12-07 07:00")), "Starts 09:00");
        assert_eq!(hours_note(&h, at("2026-12-07 20:00")), "Starts tomorrow 09:00");
        assert_eq!(hours_note(&h, at("2026-12-05 20:00")), "Starts Monday 09:00");
        let night = WorkHours { on: true, days: "weekdays".into(), start: "22:00".into(), end: "06:00".into() };
        assert!(in_hours(&night, at("2026-12-07 23:00")));
        assert!(in_hours(&night, at("2026-12-08 03:00")));
        assert!(in_hours(&night, at("2026-12-12 03:00"))); // Saturday morning: Friday's shift
        assert!(!in_hours(&night, at("2026-12-07 12:00")));
        assert!(in_hours(&WorkHours::default(), at("2026-12-06 03:00")));
    }

    #[test]
    fn limits_in_order() {
        let mut ap = Autopilot { max_agents: 2, daily_budget: 10.0, ..Default::default() };
        let now = at("2026-12-07 10:00");
        assert_eq!(gate(&ap, true, 1, Some(3.0), now), Gate::Open);
        assert_eq!(gate(&ap, true, 2, Some(3.0), now), Gate::Agents);
        assert_eq!(gate(&ap, true, 2, Some(10.0), now), Gate::Budget);
        assert_eq!(gate(&ap, false, 2, Some(10.0), now), Gate::T3);
        assert_eq!(gate(&ap, true, 0, None, now), Gate::Open);
        ap.hours.on = true;
        assert_eq!(gate(&ap, false, 0, Some(20.0), at("2026-12-07 20:00")), Gate::Hours);
    }
}
