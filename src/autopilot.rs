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

use crate::config::{step, Autopilot, Board, Config};
use crate::engine::{self, BoardTicket, Phase, Run, S};
use anyhow::Result;
use chrono::{Datelike, Local, NaiveTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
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
    /// The keys of all cards in Autopilot's lane, in its order. The board shows
    /// the lane in this order.
    pub order: Vec<String>,
    /// By ticket key: the place of each ticket in Autopilot's line, from 1.
    /// For the cards of the lane and the ticket panel.
    pub places: BTreeMap<String, u32>,
    /// By ticket key: why Autopilot does not take a card of its lane (all of
    /// them, also the ones that `skipped` leaves out). For the cards.
    pub why: BTreeMap<String, String>,
    /// Autopilot picks up tickets, but the board has no lane for it: a
    /// board-only lane ("Up next") that only the user puts cards in.
    pub no_lane: bool,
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
}

/// Agents at work: a run whose agent works, or that a CLI process waits for.
pub fn working(runs: &BTreeMap<String, Run>) -> u32 {
    runs.values().filter(|r| r.live || matches!(r.phase, Phase::Implementing | Phase::Qa)).count() as u32
}

/// The Autopilot status of a board. `tickets` and `runs`: all boards'. `mine`:
/// the user's order of the lane.
pub fn status(mine: &[String], b: &Board, tickets: &[BoardTicket], runs: &BTreeMap<String, Run>, t3_online: bool) -> Status {
    let ap = &b.autopilot;
    let working = working(runs);
    let lane = from_lane(b);
    let (next, skipped) = queue(b, tickets, runs, mine);
    let why: BTreeMap<String, String> = skipped.iter().map(|q| (q.key.clone(), q.reason.clone())).collect();
    let places = next.iter().enumerate().map(|(i, q)| (q.key.clone(), i as u32 + 1)).collect();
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
        order: lane_cards(b, tickets, mine).iter().map(|t| t.ticket.key.clone()).collect(),
        next: next.into_iter().take(5).collect(),
        skipped: skipped.into_iter().take(5).collect(),
        places,
        why,
        no_lane: ap.pick_up && lane.is_empty(),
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

pub(crate) fn priority_rank(p: &str) -> u8 {
    match p.to_ascii_lowercase().as_str() {
        "highest" | "blocker" => 0,
        "high" | "critical" => 1,
        "medium" | "major" | "" => 2,
        "low" | "minor" => 3,
        "lowest" | "trivial" => 4,
        _ => 2,
    }
}

/// The lane Autopilot takes tickets from: its board-only lane ("Up next").
/// Empty when the board has none: Jira never fills Autopilot's lane, so a
/// change in Jira cannot start an agent.
pub fn from_lane(b: &Board) -> String {
    let id = b.autopilot.from_lane.trim();
    if b.board_only(id) {
        return id.to_string();
    }
    String::new()
}

/// Why the queue skips a ticket that had a run before the user put it in the lane.
const HAD_RUN: &str = "It had an agent run. Move it out of the lane and back to start a new run";

/// True when the run's agent is done: no agent works, and none waits for an answer.
fn ended(r: &Run) -> bool {
    !r.live && matches!(r.phase, Phase::ImplDone | Phase::Passed | Phase::NeedsYou | Phase::Failed | Phase::Stopped)
}

/// The user moved a card to `lane` on the board. A move into Autopilot's
/// lane means "start this": an ended run may be followed by a new one, the
/// old start error is forgotten, and Autopilot looks at once (not at its next
/// tick). A move to another lane takes that back. `before`: the place in the
/// user's order (see `put`); with another order, the card's place follows it.
pub fn moved_by_hand(sh: &S, board: &str, key: &str, lane: &str, before: &str) {
    let b = sh.board(board);
    let queue = from_lane(&b);
    let into = !queue.is_empty() && lane == queue;
    if let Some(r) = sh.get_run(key) {
        let again = into && ended(&r) && !sh.is_live(key);
        if r.again != again {
            sh.update(key, |r| r.again = again);
        }
    }
    if !into {
        return;
    }
    if b.autopilot.order == MY_ORDER {
        put(sh, &b, &[key.to_string()], before);
        sh.emit();
    }
    if let Some(m) = NOT_STARTED.lock().unwrap().as_mut() {
        m.remove(&(b.id, key.to_string()));
    }
    let sh = sh.clone();
    tauri::async_runtime::spawn(async move { tick(&sh).await });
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

/// `Autopilot::order`: the user drags the cards of the lane up and down.
const MY_ORDER: &str = "manual";

/// The cards of Autopilot's lane, in its order: the user's own (`mine`; a card
/// that is not in it goes to the end), or by priority or age.
fn lane_cards<'a>(b: &Board, tickets: &'a [BoardTicket], mine: &[String]) -> Vec<&'a BoardTicket> {
    let ap = &b.autopilot;
    let lane = from_lane(b);
    let mut cards: Vec<&BoardTicket> = tickets.iter().filter(|t| !lane.is_empty() && t.board == b.id && t.column == lane).collect();
    cards.sort_by_cached_key(|t| {
        let place = if ap.order == MY_ORDER { mine.iter().position(|k| *k == t.ticket.key).unwrap_or(usize::MAX) } else { 0 };
        let priority = if ap.order == "oldest" { 0 } else { priority_rank(&t.ticket.priority) };
        (place, priority, t.ticket.created.clone())
    });
    cards
}

/// Puts `keys` together before the card `before` (empty, or not in the list: at the end).
fn reorder(list: &mut Vec<String>, keys: &[String], before: &str) {
    // `before` can be one of the cards that move: then the next card that stays.
    let at = list.iter().position(|k| k == before).unwrap_or(list.len());
    let next = list[at..].iter().find(|k| !keys.contains(k)).cloned();
    list.retain(|k| !keys.contains(k));
    let at = next.and_then(|n| list.iter().position(|k| *k == n)).unwrap_or(list.len());
    list.splice(at..at, keys.iter().cloned());
}

/// Saves the lane's order with `keys` before the card `before`. The other
/// cards keep the order that they have now.
fn put(sh: &S, b: &Board, keys: &[String], before: &str) {
    let snap = sh.snapshot();
    let mut all = sh.queue_order.lock().unwrap();
    let mine = all.entry(b.id.clone()).or_default();
    let mut list: Vec<String> = lane_cards(b, &snap.tickets, mine).iter().map(|t| t.ticket.key.clone()).collect();
    reorder(&mut list, keys, before);
    *mine = list;
    all.retain(|id, _| snap.config.boards.iter().any(|b| &b.id == id));
    crate::store::save_json(&order_path(), &*all);
}

pub fn order_path() -> std::path::PathBuf {
    crate::config::app_data_dir().join("queue-order.json")
}

/// The user dragged cards up or down in Autopilot's lane. From the first time,
/// the board uses the user's order.
pub fn order_by_hand(sh: &S, board: &str, keys: &[String], before: &str) -> Result<()> {
    let b = sh.board(board);
    let lane = from_lane(&b);
    let here = |k: &String| engine::ticket_lane(sh, &b.id, k) == lane;
    if lane.is_empty() || !keys.iter().all(here) {
        anyhow::bail!("The card is not in Autopilot's lane now.");
    }
    put(sh, &b, keys, before);
    if b.autopilot.order != MY_ORDER {
        let mut c = sh.config.lock().unwrap();
        if let Some(x) = c.boards.iter_mut().find(|x| x.id == b.id) {
            x.autopilot.order = MY_ORDER.into();
        }
        c.save()?;
    }
    sh.emit();
    Ok(())
}

/// The tickets of the board to start, in order, and the ones in the lane it
/// skips. The search and the project list change only the view: the user put
/// each card of the lane there, so Autopilot looks at all of them.
pub fn queue(b: &Board, tickets: &[BoardTicket], runs: &BTreeMap<String, Run>, mine: &[String]) -> (Vec<QueueItem>, Vec<QueueItem>) {
    let board = b.id.as_str();
    let mut take = Vec::new();
    let mut skip = Vec::new();
    let item = |b: &BoardTicket, reason: String| QueueItem {
        key: b.ticket.key.clone(),
        summary: b.ticket.summary.clone(),
        priority: b.ticket.priority.clone(),
        reason,
    };
    for b in lane_cards(b, tickets, mine) {
        let reason = if runs.get(&b.ticket.key).is_some_and(|r| !r.again) {
            Some(HAD_RUN.to_string())
        } else {
            not_started(board, &b.ticket.key).map(|e| format!("Could not start: {e}"))
        };
        match reason {
            Some(r) => skip.push(item(b, r)),
            None => take.push(item(b, String::new())),
        }
    }
    (take, skip)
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
    /// start | retry | move | fix | stop | answer | ask | merge | error | pause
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
    merges(sh, &cfg).await;
    if !cfg.boards.iter().any(|b| b.autopilot.active()) {
        return;
    }
    count_spent(sh).await;
    let snap = sh.snapshot();
    // The agents of all boards share the slots of each board's limit.
    let mut working = working(&snap.runs);
    for b in cfg.boards.iter().filter(|b| b.autopilot.active()) {
        tick_board(sh, b, &snap, &mut working).await;
    }
}

async fn tick_board(sh: &S, b: &Board, snap: &engine::Snapshot, working: &mut u32) {
    let ap = b.autopilot.clone();
    let now = Local::now().naive_local();
    let t3 = snap.t3_online;
    let runs: Vec<&Run> = snap.runs.values().filter(|r| r.board == b.id).collect();

    // Tries: the run keeps its slot, so the number of agents does not stop them.
    if ap.retries > 0 && matches!(gate(&ap, t3, 0, spent_today(), now), Gate::Open | Gate::Agents) {
        // A run that the user put back in the lane starts again from the queue, not as a try.
        for r in runs.iter().filter(|r| r.phase == Phase::Failed && r.retryable && !r.live && !r.again) {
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
    if ap.fix_pipeline || ap.fix_conflicts || ap.fix_review {
        for r in runs.iter() {
            let ids = snap.reviews.get(&r.key).map(|l| engine::ready(r, l, REVIEW_QUIET_MIN, chrono::Utc::now())).unwrap_or_default();
            let fix = mr_fix(&ap, r, !ids.is_empty());
            if fix == MrFix::None {
                continue;
            }
            let gives_up = matches!(fix, MrFix::StopPipeline | MrFix::StopConflicts | MrFix::StopReview);
            if !gives_up && gate(&ap, t3, *working, spent_today(), now) != Gate::Open {
                continue;
            }
            let sent = match fix {
                MrFix::Review | MrFix::StopReview => send_review(sh, r, &ids, fix == MrFix::Review).await,
                _ => fix_mr(sh, &ap, r, fix).await,
            };
            if sent {
                *working += 1;
            }
        }
    }

    // Starts: one free slot each.
    if !ap.pick_up {
        return;
    }
    let (next, _) = queue(b, &snap.tickets, &snap.runs, &sh.my_order(&b.id));
    for q in next {
        if gate(&ap, t3, *working, spent_today(), now) != Gate::Open {
            break;
        }
        match start(sh, b, &q.key, false).await {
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
    format!("Next in {} · a slot was free", engine::lane_name(b, &from_lane(b)))
}

/// Starts the agent with the settings of Settings → Agents. `again`: a try
/// after a failure, which has its own event and log entry.
async fn start(sh: &S, b: &Board, key: &str, again: bool) -> Result<()> {
    engine::dispatch_default(sh, &b.id, key, None).await?;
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
        let old = sh.get_run(&r.key).map(|x| x.events).unwrap_or_default();
        sh.remove_run(&r.key);
        start(sh, &b, &r.key, true).await.inspect(|_| {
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
/// The times that review comments go to the agent of one run, at most.
pub const REVIEW_TRIES: u32 = 3;
/// The minutes with no new comment before Autopilot sends the review threads.
pub const REVIEW_QUIET_MIN: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MrFix {
    None,
    Pipeline,
    Conflicts,
    Review,
    /// The tries are used: say so once.
    StopPipeline,
    StopConflicts,
    StopReview,
}

/// What Autopilot does now with the merge request of a run whose work is
/// complete. Conflicts come first: the rebase starts a new pipeline.
/// `comments`: review comments are ready to go to the agent.
pub fn mr_fix(ap: &Autopilot, r: &Run, comments: bool) -> MrFix {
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
    // One more than the tries: Autopilot said that it stops.
    if ap.fix_review && comments && r.auto_reviews <= REVIEW_TRIES {
        return if r.auto_reviews < REVIEW_TRIES { MrFix::Review } else { MrFix::StopReview };
    }
    MrFix::None
}

/// Sends the review comments to the run's agent, or says that it does so no
/// more. True when an agent turn started.
async fn send_review(sh: &S, r: &Run, ids: &[String], send: bool) -> bool {
    let key = &r.key;
    let i = r.auto_reviews + 1;
    let newest = sh.reviews.lock().unwrap().get(key).and_then(|l| l.iter().map(|c| c.note).max()).unwrap_or(0);
    let n = r.mr.as_ref().map_or(0, |m| m.iid);
    let (text, detail) = if send {
        (format!("Autopilot sent the review comments ({i} of {REVIEW_TRIES})"), String::new())
    } else {
        (format!("Autopilot stopped sending the review comments of !{n}"), format!("It sent them {REVIEW_TRIES} times already. Send them on the Merge request tab."))
    };
    sh.update(key, |x| {
        x.auto_reviews = i;
        x.auto_review_note = newest;
        x.event("autopilot", text).detail = detail.clone();
    });
    if !send {
        log("stop", key, format!("Stopped sending the review comments of {key}"), detail);
        return false;
    }
    match engine::send_review(sh, key, ids, "").await {
        Ok(()) => {
            let detail = format!("{} comment{} of !{n}", ids.len(), if ids.len() == 1 { "" } else { "s" });
            log("fix", key, format!("Sent the review comments of {key} to its agent ({i} of {REVIEW_TRIES})"), detail);
            true
        }
        Err(e) => {
            let msg = e.to_string();
            sh.event_detail(key, "error", "Autopilot could not send the review comments", msg.clone());
            log("error", key, format!("Could not send the review comments of {key}"), msg);
            false
        }
    }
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
        MrFix::None | MrFix::Review | MrFix::StopReview => false,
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
    let label = sh.t3.harness_label(&cfg.agents.qa);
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
            column: "upNext".into(),
            hold: None,
            added: false,
        }
    }

    /// The Development board with an "Up next" lane that Autopilot picks up from.
    fn cfg() -> Board {
        let mut c = Board::default();
        c.autopilot.pick_up = true;
        c.autopilot.from_lane = c.add_up_next();
        assert_eq!(c.autopilot.from_lane, "upNext");
        c
    }

    #[test]
    fn the_up_next_lane_is_the_queue() {
        let c = cfg();
        let mut todo = t("A-4", "Highest", "2026-01-01", &[]);
        todo.column = "todo".into();
        let tickets = vec![t("A-1", "Low", "2026-01-01", &[]), t("A-2", "High", "2026-01-03", &[]), t("A-3", "High", "2026-01-02", &[]), todo];
        let (next, skip) = queue(&c, &tickets, &BTreeMap::new(), &[]);
        let keys: Vec<&str> = next.iter().map(|q| q.key.as_str()).collect();
        assert_eq!(keys, ["A-3", "A-2", "A-1"], "priority, then oldest; a card in another lane is not taken");
        assert!(skip.is_empty());

        let mut c2 = cfg();
        c2.autopilot.order = "oldest".into();
        let (next, _) = queue(&c2, &tickets, &BTreeMap::new(), &[]);
        assert_eq!(next[0].key, "A-1");
    }

    #[test]
    fn the_user_can_order_the_queue() {
        let mut c = cfg();
        c.autopilot.order = MY_ORDER.into();
        let tickets = vec![t("A-1", "Low", "2026-01-01", &[]), t("A-2", "High", "2026-01-03", &[]), t("A-3", "Low", "2026-01-02", &[]), t("A-4", "High", "2026-01-04", &[])];
        let mine: Vec<String> = ["A-3", "GONE-1", "A-1"].map(String::from).into();
        let keys = |mine: &[String]| lane_cards(&c, &tickets, mine).iter().map(|t| t.ticket.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&mine), ["A-3", "A-1", "A-2", "A-4"], "cards with no place go to the end, by priority");
        assert_eq!(keys(&[]), ["A-2", "A-4", "A-1", "A-3"], "no order yet: as before");
        // A card that Autopilot skips keeps its place, and has no number.
        let runs = BTreeMap::from([("A-3".to_string(), Run::default())]);
        let (next, skip) = queue(&c, &tickets, &runs, &mine);
        assert_eq!((next[0].key.as_str(), skip[0].key.as_str()), ("A-1", "A-3"));
        assert_eq!(status(&mine, &c, &tickets, &runs, true).order, ["A-3", "A-1", "A-2", "A-4"]);
    }

    #[test]
    fn a_drag_puts_the_cards_before_another_card() {
        let go = |keys: &[&str], before: &str| {
            let mut list: Vec<String> = ["a", "b", "c", "d"].map(String::from).into();
            reorder(&mut list, &keys.iter().map(|k| k.to_string()).collect::<Vec<_>>(), before);
            list.join("")
        };
        assert_eq!(go(&["d"], "a"), "dabc");
        assert_eq!(go(&["a"], "c"), "bacd");
        assert_eq!(go(&["a"], ""), "bcda");
        assert_eq!(go(&["d", "a"], "c"), "bdac", "many cards stay together, in the order of the drag");
        assert_eq!(go(&["b", "c"], "c"), "abcd", "before a card that moves too: before the next one");
        assert_eq!(go(&["new"], "b"), "anewbcd", "a card from another lane");
        assert_eq!(go(&["b"], "gone"), "acdb");
    }

    #[test]
    fn a_lane_that_jira_fills_is_never_the_queue() {
        // New Jira tickets go to To Do: a change in Jira could put a ticket there.
        let mut c = Board::default();
        c.autopilot.pick_up = true;
        c.autopilot.from_lane = "todo".into();
        let mut todo = t("A-1", "High", "2026-01-01", &[]);
        todo.column = "todo".into();
        assert_eq!(from_lane(&c), "");
        assert!(queue(&c, &[todo], &BTreeMap::new(), &[]).0.is_empty());
        // No lane at all: nothing either.
        c.autopilot.from_lane.clear();
        assert_eq!(from_lane(&c), "");
    }

    #[test]
    fn old_rules_give_an_up_next_lane() {
        let old = r#"{"id":"dev","name":"Dev","lanes":[{"id":"todo","name":"To Do","statuses":["to do"]},{"id":"inProgress","name":"In Progress","statuses":["in progress"],"actions":[{"action":"startAgent"}]},{"id":"done","name":"Done","statuses":["done"]}],
            "autopilot":{"pickUp":true,"fromLane":"todo","only":[{"field":"label","value":"agent-ok"}],"never":[]}}"#;
        let mut b: Board = serde_json::from_str(old).unwrap();
        b.normalize(&Default::default());
        let ids: Vec<&str> = b.lanes.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["todo", "upNext", "inProgress", "done"], "before the agent's lane");
        assert_eq!(b.autopilot.from_lane, "upNext");
        assert!(b.board_only("upNext"));
        // The first lane has no status either, but new Jira tickets go there.
        assert!(!b.board_only("todo"));
        // Saved again: the old rules are gone, and a second load adds nothing.
        let saved = serde_json::to_string(&b).unwrap();
        assert!(!saved.contains("agent-ok"));
        let mut again: Board = serde_json::from_str(&saved).unwrap();
        again.normalize(&Default::default());
        assert_eq!(again.lanes.len(), 4);

        // A board that did not pick up tickets gets no lane.
        let off = old.replace(r#""pickUp":true"#, r#""pickUp":false"#);
        let mut b: Board = serde_json::from_str(&off).unwrap();
        b.normalize(&Default::default());
        assert_eq!(b.lanes.len(), 3);
    }

    #[test]
    fn a_ticket_with_a_run_is_not_taken() {
        let c = cfg();
        let tickets = vec![t("A-1", "High", "2026-01-01", &["agent-ok"])];
        let mut runs = BTreeMap::new();
        runs.insert("A-1".to_string(), Run { key: "A-1".into(), phase: Phase::Passed, ..Default::default() });
        let (next, skip) = queue(&c, &tickets, &runs, &[]);
        assert!(next.is_empty());
        assert_eq!(skip[0].reason, HAD_RUN);
        // Put in the lane again by the user: taken.
        runs.get_mut("A-1").unwrap().again = true;
        let (next, skip) = queue(&c, &tickets, &runs, &[]);
        assert_eq!(next[0].key, "A-1");
        assert!(skip.is_empty());
    }

    #[test]
    fn only_an_ended_run_can_start_again() {
        let r = |phase| Run { phase, ..Default::default() };
        for p in [Phase::ImplDone, Phase::Passed, Phase::NeedsYou, Phase::Failed, Phase::Stopped] {
            assert!(ended(&r(p)), "{p:?}");
        }
        for p in [Phase::Implementing, Phase::Qa, Phase::NeedsInput] {
            assert!(!ended(&r(p)), "{p:?}");
        }
        assert!(!ended(&Run { live: true, ..r(Phase::Failed) }));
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
        assert_eq!(mr_fix(&ap, &r, false), MrFix::Pipeline);
        // The same pipeline is sent once.
        r.auto_pipeline_id = 100;
        r.auto_pipeline_fixes = 1;
        assert_eq!(mr_fix(&ap, &r, false), MrFix::None);
        // A new pipeline failed: the second fix, then Autopilot stops.
        r.mr.as_mut().unwrap().pipeline_id = 101;
        assert_eq!(mr_fix(&ap, &r, false), MrFix::Pipeline);
        r.auto_pipeline_fixes = 2;
        assert_eq!(mr_fix(&ap, &r, false), MrFix::StopPipeline);
        // Conflicts come first.
        r.mr.as_mut().unwrap().has_conflicts = true;
        assert_eq!(mr_fix(&ap, &r, false), MrFix::Conflicts);
        r.auto_conflict_sha = "abc".into();
        assert_eq!(mr_fix(&ap, &r, false), MrFix::StopPipeline);
        // Not while the work goes on, and not when it is off.
        r.phase = Phase::Qa;
        assert_eq!(mr_fix(&ap, &r, false), MrFix::None);
        r.phase = Phase::Passed;
        // The review comments come after both, three times.
        assert_eq!(mr_fix(&ap, &r, true), MrFix::StopPipeline);
        r.auto_pipeline_id = 101;
        assert_eq!(mr_fix(&ap, &r, true), MrFix::None, "the switch is off");
        let review = Autopilot { fix_review: true, ..Default::default() };
        assert_eq!(mr_fix(&review, &r, false), MrFix::None);
        assert_eq!(mr_fix(&review, &r, true), MrFix::Review);
        r.auto_reviews = REVIEW_TRIES;
        assert_eq!(mr_fix(&review, &r, true), MrFix::StopReview);
        r.auto_reviews += 1;
        assert_eq!(mr_fix(&review, &r, true), MrFix::None, "it says so one time");
        r.auto_reviews = 0;
        let off = Autopilot::default();
        assert_eq!(mr_fix(&off, &r, true), MrFix::None);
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
