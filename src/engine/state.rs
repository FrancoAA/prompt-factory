//! The shared state: the runs, the tickets and the cards in memory, and their files.

use super::lanes::{board_lane, lane_for};
use super::model::{BoardTicket, GitLabInfo, Phase, Run, Snapshot};
use super::mrs::pick_mr;
use super::reviews::with_run;
use crate::actions::{ActionRun, now};
use crate::actions;
use crate::config::{Board, Config, app_data_dir};
use crate::gitlab::{GitLab, GlUser, MergeRequest, ReviewComment};
use crate::jira::{Jira, Me, Ticket};
use crate::store::save_json;
use crate::t3::T3;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

pub struct Shared {
    pub app: AppHandle,
    pub t3: T3,
    pub config: Mutex<Config>,
    pub jira: Mutex<Option<Jira>>,
    pub me: Mutex<Option<Me>>,
    /// The Jira tickets of the board. Local tasks are in `tasks`.
    pub tickets: Mutex<Vec<Ticket>>,
    /// Local tasks (tasks.rs).
    pub tasks: Mutex<crate::tasks::Store>,
    pub last_sync: Mutex<Option<String>>,
    pub sync_error: Mutex<Option<String>>,
    pub syncing: Mutex<bool>,
    pub starting: Mutex<bool>,
    pub runs: Mutex<BTreeMap<String, Run>>,
    /// The keys of the Jira tickets that each board's JQL returned, by board id.
    /// `tickets` has the tickets of all boards.
    pub board_keys: Mutex<BTreeMap<String, Vec<String>>>,
    /// `hold_key(board, ticket key)` → where that board holds the card (see `Hold`).
    pub holds: Mutex<BTreeMap<String, Hold>>,
    /// The Jira tickets that the user put on each board (Add from Jira, a
    /// move, a new issue), by board id. Saved: a sync keeps them.
    pub added_keys: Mutex<BTreeMap<String, Vec<String>>>,
    /// `hold_key(board, ticket key)` → when the user added the card. Saved.
    pub added_at: Mutex<BTreeMap<String, String>>,
    /// `hold_key(board, ticket key)` → the bot that added the card. Saved.
    pub added_by: Mutex<BTreeMap<String, AddedBy>>,
    pub live: Mutex<HashSet<String>>,
    /// Runs whose turn ended and whose result Prompt Factory still handles (the
    /// push for a draft merge request, the start of QA). The thread watcher
    /// leaves them alone, so it does not ask the agent for the result again.
    pub settling: Mutex<HashSet<String>>,
    pub gitlab: Mutex<Option<GitLab>>,
    pub gitlab_user: Mutex<Option<GlUser>>,
    pub gitlab_error: Mutex<Option<String>>,
    pub action_runs: Mutex<Vec<ActionRun>>,
    snapshot_seq: std::sync::atomic::AtomicU64,
    /// Merge requests that GitLab search found for tickets with no MR on their run.
    pub found_mrs: Mutex<BTreeMap<String, FoundMr>>,
    /// The open review comments of each ticket's merge request (reviews.rs).
    pub reviews: Mutex<BTreeMap<String, Vec<ReviewComment>>>,
    /// The last read of each board source, by `board|source`.
    pub source_status: Mutex<BTreeMap<String, crate::sources::SourceStatus>>,
    /// The MCP session for the Thread tab (threads.rs), with its start time.
    pub mcp: tokio::sync::Mutex<Option<(crate::t3::Mcp, std::time::Instant)>>,
    /// The user's order of Autopilot's lane, by board id (autopilot.rs, `put`). Saved.
    pub queue_order: Mutex<BTreeMap<String, Vec<String>>>,
    /// The newest release on GitHub.
    pub updates: Mutex<crate::updates::Updates>,
}

/// The bot that added a Jira ticket to a board (mcp.rs). It counts only for
/// the card with this time in `added_at`: a card that the user removes and
/// adds again is the user's, and Undo gives a bot its card back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedBy {
    pub bot: String,
    pub at: String,
}

/// The bot that added the card, when the card is still the one that it added.
pub(super) fn added_by_bot(by: &BTreeMap<String, AddedBy>, times: &BTreeMap<String, String>, hk: &str) -> Option<String> {
    by.get(hk).filter(|a| times.get(hk) == Some(&a.at)).map(|a| a.bot.clone())
}

/// The result of a GitLab search for a ticket's merge request.
#[derive(Clone)]
pub struct FoundMr {
    pub mr: Option<MergeRequest>,
    pub checked: std::time::Instant,
    /// True when the search could find an MR: the run's threads were read or
    /// GitLab was searched. False when nothing could be asked (no GitLab).
    pub searched: bool,
}

pub type S = Arc<Shared>;

/// A card that the board shows in a lane where Jira's status does not put it:
/// the user or the pipeline moved it there, and Jira did not follow (no move
/// from the status, a refusal, or no connection). It lasts while the Jira
/// status is still `status`: a status change in Jira wins, and the card
/// follows Jira again. With `unsynced` the user turned the status sync off for
/// the ticket: the card stays in `lane` whatever Jira says, and a move changes
/// the board only. With `board_only` the move did not ask Jira (the board's
/// moves change the board only): the panel offers the Jira move.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Hold {
    pub lane: String,
    /// The Jira status when the hold started.
    pub status: String,
    /// Why Jira did not follow, in one sentence. Empty for `unsynced`.
    pub reason: String,
    pub unsynced: bool,
    /// Jira's status already fits the lane (see `status_fits`): the board
    /// shows no warning for the card.
    pub fits: bool,
    /// The move changed the board only, by the board's setting. Jira was not asked.
    pub board_only: bool,
}

impl Hold {
    /// True when the hold still puts the card in its lane.
    pub(super) fn applies(&self, t: &Ticket, b: &Board) -> bool {
        b.lane(&self.lane).is_some() && (self.unsynced || self.status.eq_ignore_ascii_case(&t.status))
    }
}

/// The key of a hold: each board holds its own card of the ticket. Board ids
/// and ticket keys have no colon.
pub fn hold_key(board: &str, key: &str) -> String {
    format!("{board}:{key}")
}

/// The board id and the ticket key of a hold key.
pub(super) fn split_hold_key(k: &str) -> (&str, &str) {
    k.split_once(':').unwrap_or(("", k))
}

fn holds_path() -> std::path::PathBuf {
    app_data_dir().join("holds.json")
}

fn added_path() -> std::path::PathBuf {
    app_data_dir().join("added-cards.json")
}

pub(super) fn added_at_path() -> std::path::PathBuf {
    app_data_dir().join("added-times.json")
}

fn added_by_path() -> std::path::PathBuf {
    app_data_dir().join("added-bots.json")
}

/// A card leaves its board when its ticket is done and did not change for 14
/// days, and the user added it 14 or more days ago (`added`: when; None: before
/// Prompt Factory kept the time). So an old done ticket that the user adds stays.
pub(super) fn added_card_is_old(t: &Ticket, added: Option<&str>) -> bool {
    let old = |ts: &str| {
        let at = chrono::DateTime::parse_from_str(ts, "%Y-%m-%dT%H:%M:%S%.f%z").or_else(|_| chrono::DateTime::parse_from_rfc3339(ts));
        at.is_ok_and(|d| chrono::Utc::now().signed_duration_since(d).num_days() >= 14)
    };
    t.status_category == "done" && old(&t.updated) && added.is_none_or(old)
}

pub(crate) fn save_added(added: &BTreeMap<String, Vec<String>>) {
    save_json(&added_path(), added);
}

fn runs_path() -> std::path::PathBuf {
    app_data_dir().join("runs.json")
}

impl Shared {
    /// Puts a Jira ticket in memory, in place of the copy with `key`. Jira gives
    /// another key when the ticket moved to another project.
    pub(crate) fn put_ticket(&self, key: &str, t: Ticket) {
        let mut list = self.tickets.lock().unwrap();
        match list.iter_mut().find(|x| x.key == key) {
            Some(x) => *x = t,
            None => list.push(t),
        }
    }

    pub fn new(app: AppHandle) -> Self {
        let config = Config::load();
        let first = config.first_board();
        let mut runs: BTreeMap<String, Run> = crate::store::load_json(&runs_path());
        let mut holds: BTreeMap<String, Hold> = crate::store::load_json(&holds_path());
        // Holds from before boards: they are the first board's.
        let mut changed = false;
        if holds.keys().any(|k| !k.contains(':')) {
            holds = holds
                .into_iter()
                .map(|(k, h)| if k.contains(':') { (k, h) } else { (hold_key(&first, &k), h) })
                .collect();
            changed = true;
        }
        for r in runs.values_mut() {
            // Runs from before boards, and runs of a board that is gone.
            if !config.boards.iter().any(|b| b.id == r.board) {
                r.board = first.clone();
                changed = true;
            }
        }
        if changed {
            // Both files at once, so the runs and the holds agree after a restart.
            save_json(&holds_path(), &holds);
            save_json(&runs_path(), &runs);
        }
        // A push that was in progress when the app stopped has no waiter now.
        for r in runs.values_mut() {
            if r.mr_step == "pushing" {
                r.mr_step = "error".into();
                r.mr_error = "Prompt Factory stopped before the push finished. Try again.".into();
            }
        }
        let added_at: BTreeMap<String, String> = crate::store::load_json(&added_at_path());
        let mut added_by: BTreeMap<String, AddedBy> = crate::store::load_json(&added_by_path());
        // Cards that left their board: no Undo can bring them back now.
        added_by.retain(|hk, a| added_at.get(hk) == Some(&a.at));
        Self {
            app,
            t3: T3::discover(),
            config: Mutex::new(config),
            jira: Mutex::new(None),
            me: Mutex::new(None),
            tickets: Mutex::new(vec![]),
            tasks: Mutex::new(crate::tasks::load()),
            last_sync: Mutex::new(None),
            sync_error: Mutex::new(None),
            syncing: Mutex::new(false),
            starting: Mutex::new(true),
            runs: Mutex::new(runs),
            board_keys: Mutex::new(BTreeMap::new()),
            holds: Mutex::new(holds),
            added_keys: Mutex::new(crate::store::load_json(&added_path())),
            added_at: Mutex::new(added_at),
            added_by: Mutex::new(added_by),
            live: Mutex::new(HashSet::new()),
            settling: Mutex::new(HashSet::new()),
            gitlab: Mutex::new(None),
            gitlab_user: Mutex::new(None),
            gitlab_error: Mutex::new(None),
            action_runs: Mutex::new(actions::load_log()),
            snapshot_seq: std::sync::atomic::AtomicU64::new(0),
            found_mrs: Mutex::new(BTreeMap::new()),
            reviews: Mutex::new(BTreeMap::new()),
            source_status: Mutex::new(BTreeMap::new()),
            mcp: tokio::sync::Mutex::new(None),
            queue_order: Mutex::new(crate::store::load_json(&crate::autopilot::order_path())),
            updates: Mutex::default(),
        }
    }

    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    pub fn jira(&self) -> Result<Jira> {
        self.jira
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow!("Jira is not connected. Connect it in Settings → Connections → Jira."))
    }

    pub fn snapshot(&self) -> Snapshot {
        // Taken first: the state read below is at least as new as the number.
        let seq = self.snapshot_seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let cfg = self.config();
        let live = self.live.lock().unwrap().clone();
        let mut runs = self.runs.lock().unwrap().clone();
        let holds = self.holds.lock().unwrap().clone();
        let (local, card_mrs): (Vec<(String, Ticket)>, BTreeMap<String, MergeRequest>) = {
            let store = self.tasks.lock().unwrap();
            let local = store.tasks.iter().map(|t| (cfg.board(&t.board).id.clone(), crate::tasks::ticket_of(t, &cfg))).collect();
            // A GitLab card keeps its merge request: the board shows it before the first GitLab sync too.
            let mrs = store.tasks.iter().filter_map(|t| t.mr.clone().map(|m| (t.key.clone(), m))).collect();
            (local, mrs)
        };
        let jira_tickets = self.tickets.lock().unwrap().clone();
        let board_keys = self.board_keys.lock().unwrap().clone();
        let added_keys = self.added_keys.lock().unwrap().clone();
        let mut tickets: Vec<BoardTicket> = Vec::new();
        for b in &cfg.boards {
            let keys = board_keys.get(&b.id).cloned().unwrap_or_default();
            let on_board = keys.iter().filter_map(|k| jira_tickets.iter().find(|t| &t.key == k));
            let tasks = local.iter().filter(|(id, _)| *id == b.id).map(|(_, t)| t);
            for t in on_board.chain(tasks) {
                let hold = holds.get(&hold_key(&b.id, &t.key));
                // "No lane": the board leaves the ticket out, but not work on this board.
                let worked = hold.is_some() || runs.get(&t.key).is_some_and(|r| r.board == b.id);
                let added = !t.local && added_keys.get(&b.id).is_some_and(|l| l.contains(&t.key));
                if !t.local && !worked && !added && b.no_lane.contains(&t.status.to_lowercase()) {
                    continue;
                }
                let column = board_lane(t, hold, b);
                // Shown only when it changes something, or the sync is off.
                let hold = hold.filter(|h| !t.local && h.applies(t, b) && (h.unsynced || lane_for(t, b) != column)).cloned();
                tickets.push(BoardTicket { column, hold, added, board: b.id.clone(), ticket: t.clone() });
            }
        }
        for (k, r) in runs.iter_mut() {
            r.live = live.contains(k);
        }
        let mrs: BTreeMap<String, MergeRequest> = {
            let found = self.found_mrs.lock().unwrap();
            tickets
                .iter()
                .filter_map(|t| {
                    let key = &t.ticket.key;
                    let found = found.get(key).and_then(|f| f.mr.as_ref()).or_else(|| card_mrs.get(key));
                    pick_mr(runs.get(key).and_then(|r| r.mr.as_ref()), found).map(|m| (key.clone(), m.clone()))
                })
                .collect()
        };
        let reviews = {
            let me = self.gitlab_user.lock().unwrap().as_ref().map(|u| u.username.clone()).unwrap_or_default();
            let open = |k: &str| mrs.get(k).is_some_and(|m| m.state == "opened");
            let all = self.reviews.lock().unwrap();
            all.iter().filter(|(k, _)| open(k)).filter_map(|(k, l)| Some((k.clone(), with_run(l, runs.get(k)?, &me)))).collect()
        };
        let jira = self.jira.lock().unwrap().clone();
        let board = jira.is_some() || cfg.tasks.without_jira || !local.is_empty();
        let t3_online = self.t3.server_running();
        let autopilot = cfg.boards.iter().map(|b| (b.id.clone(), crate::autopilot::status(&self.my_order(&b.id), b, &tickets, &runs, t3_online))).collect();
        Snapshot {
            load_problems: crate::store::problems(),
            autopilot,
            seq,
            board,
            mrs,
            reviews,
            connected: jira.is_some(),
            cloud: jira.map(|j| j.is_cloud()).unwrap_or(false),
            me: self.me.lock().unwrap().clone(),
            config: cfg,
            tickets,
            runs,
            t3_online,
            t3_installed: self.t3.cli_installed(),
            last_sync: self.last_sync.lock().unwrap().clone(),
            sync_error: self.sync_error.lock().unwrap().clone(),
            syncing: *self.syncing.lock().unwrap(),
            starting: *self.starting.lock().unwrap(),
            gitlab: {
                let gl = self.gitlab.lock().unwrap().clone();
                gl.map(|g| GitLabInfo {
                    url: g.base().to_string(),
                    user: self.gitlab_user.lock().unwrap().clone(),
                    error: self.gitlab_error.lock().unwrap().clone(),
                })
            },
            action_runs: self.action_runs.lock().unwrap().clone(),
            sources: self.source_status.lock().unwrap().clone(),
            updates: self.updates.lock().unwrap().clone(),
        }
    }

    /// The user's order of Autopilot's lane on the board.
    pub fn my_order(&self, board: &str) -> Vec<String> {
        self.queue_order.lock().unwrap().get(board).cloned().unwrap_or_default()
    }

    pub fn emit(&self) {
        let snap = self.snapshot();
        crate::web::publish(&snap);
        let _ = self.app.emit("snapshot", snap);
        crate::notices::changed();
    }

    /// Where `board` holds the card of the ticket.
    pub fn hold(&self, board: &str, key: &str) -> Option<Hold> {
        self.holds.lock().unwrap().get(&hold_key(board, key)).cloned()
    }

    /// Sets or removes the hold of a ticket on a board and saves all holds.
    pub fn set_hold(&self, board: &str, key: &str, hold: Option<Hold>) {
        let mut holds = self.holds.lock().unwrap();
        let k = hold_key(board, key);
        let changed = match hold {
            Some(h) => holds.insert(k, h.clone()) != Some(h),
            None => holds.remove(&k).is_some(),
        };
        if changed {
            save_json(&holds_path(), &*holds);
        }
    }

    pub fn save_runs(&self) {
        // Write while the lock is held: else a save with an older copy can end last.
        save_json(&runs_path(), &*self.runs.lock().unwrap());
    }

    pub fn get_run(&self, key: &str) -> Option<Run> {
        self.runs.lock().unwrap().get(key).cloned()
    }

    /// The ticket's run. Else the error "No agent run for KEY."
    pub(crate) fn run_of(&self, key: &str) -> Result<Run> {
        self.get_run(key).ok_or_else(|| anyhow!("No agent run for {key}."))
    }

    /// Changes a run, saves all runs, and tells the UI.
    pub fn update<R>(&self, key: &str, f: impl FnOnce(&mut Run) -> R) -> Option<R> {
        let out = {
            let mut runs = self.runs.lock().unwrap();
            runs.get_mut(key).map(|r| {
                let (phase, n) = (r.phase, r.events.len());
                let out = f(r);
                if crate::debug::on() {
                    trace_run(phase, n, r);
                }
                out
            })
        };
        if out.is_some() {
            self.save_runs();
            self.emit();
        }
        out
    }

    /// Adds an event to the run's timeline (see `update`).
    pub fn event(&self, key: &str, kind: &str, text: impl Into<String>) {
        self.update(key, |r| {
            r.event(kind, text);
        });
    }

    /// Adds an event with a detail text to the run's timeline.
    pub fn event_detail(&self, key: &str, kind: &str, text: impl Into<String>, detail: String) {
        self.update(key, |r| r.event(kind, text).detail = detail);
    }

    pub fn insert_run(&self, run: Run) {
        crate::debug::log("run", &format!("{}: new run, {:?}, branch {:?}", run.key, run.phase, run.branch));
        // A new run of the same ticket replaces the old one: the stats keep a copy.
        let created = run.created_at.clone();
        let old = self.runs.lock().unwrap().insert(run.key.clone(), run);
        if let Some(old) = old
            && old.created_at != created
        {
            crate::stats::archive(&old);
        }
        self.save_runs();
        self.emit();
    }

    pub fn remove_run(&self, key: &str) {
        crate::debug::log("run", &format!("{key}: run removed"));
        let gone = self.runs.lock().unwrap().remove(key);
        if let Some(r) = gone {
            crate::stats::archive(&r);
        }
        self.save_runs();
        self.emit();
    }

    pub fn gitlab(&self) -> Result<GitLab> {
        self.gitlab
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow!("GitLab is not connected. Connect it in Settings → Connections → GitLab."))
    }

    /// The board ticket: a Jira ticket, or a local task.
    pub fn ticket(self: &Arc<Self>, key: &str) -> Option<Ticket> {
        // Not one expression: that would hold this lock while it waits for the
        // lock of the tasks, and `tasks::create_by` takes them the other way round.
        let jira = self.tickets.lock().unwrap().iter().find(|t| t.key == key).cloned();
        jira.or_else(|| crate::tasks::ticket(self, key))
    }

    /// True when the board has a Jira ticket with this key.
    pub fn jira_ticket_exists(&self, key: &str) -> bool {
        self.tickets.lock().unwrap().iter().any(|t| t.key == key)
    }

    /// True for a local task.
    pub fn is_local(self: &Arc<Self>, key: &str) -> bool {
        crate::tasks::is_local(self, key)
    }

    /// The board of the agent work on a ticket: its run's board, else the
    /// board of a local task, else the first board that shows the ticket,
    /// else the first board.
    pub fn board_of(self: &Arc<Self>, key: &str) -> String {
        let cfg = self.config();
        if let Some(r) = self.get_run(key) {
            return cfg.board_or_first(&r.board);
        }
        if let Some(b) = crate::tasks::board_of(self, key) {
            return b;
        }
        let keys = self.board_keys.lock().unwrap();
        cfg.boards
            .iter()
            .find(|b| keys.get(&b.id).is_some_and(|k| k.iter().any(|x| x == key)))
            .map_or_else(|| cfg.first_board(), |b| b.id.clone())
    }

    /// The board with this id (else the first board), with the other settings.
    pub fn board(&self, id: &str) -> Board {
        self.config().board(id).clone()
    }

    /// Puts a Jira ticket on a board. It stays there until the user removes
    /// it, or it is done and old (see `sync`).
    pub fn add_to_board(&self, board: &str, key: &str) {
        let mut keys = self.board_keys.lock().unwrap();
        let list = keys.entry(board.to_string()).or_default();
        if list.iter().any(|k| k == key) {
            return;
        }
        list.push(key.to_string());
        // Keep it there after the next sync too.
        let mut added = self.added_keys.lock().unwrap();
        let list = added.entry(board.to_string()).or_default();
        if !list.iter().any(|k| k == key) {
            list.push(key.to_string());
            save_added(&added);
            let mut times = self.added_at.lock().unwrap();
            times.insert(hold_key(board, key), now());
            save_json(&added_at_path(), &*times);
        }
    }

    /// A bot added the card (after `add_to_board`): it can move the card and answer its agent.
    pub(crate) fn set_added_by(&self, board: &str, key: &str, bot: &str) {
        let hk = hold_key(board, key);
        let Some(at) = self.added_at.lock().unwrap().get(&hk).cloned() else { return };
        let mut by = self.added_by.lock().unwrap();
        by.insert(hk, AddedBy { bot: bot.to_string(), at });
        save_json(&added_by_path(), &*by);
    }

    /// The bot that added the Jira ticket to the board. None: the user did.
    pub(crate) fn added_by(&self, board: &str, key: &str) -> Option<String> {
        let times = self.added_at.lock().unwrap();
        added_by_bot(&self.added_by.lock().unwrap(), &times, &hold_key(board, key))
    }

    /// Changes which Jira tickets the user added to the boards, and when, and saves both.
    pub(crate) fn change_added(&self, f: impl FnOnce(&mut BTreeMap<String, Vec<String>>, &mut BTreeMap<String, String>)) {
        let mut added = self.added_keys.lock().unwrap();
        let mut times = self.added_at.lock().unwrap();
        let before = (added.clone(), times.clone());
        f(&mut added, &mut times);
        added.retain(|_, list| !list.is_empty());
        if *added != before.0 {
            save_added(&added);
        }
        if *times != before.1 {
            save_json(&added_at_path(), &*times);
        }
    }

    pub(crate) fn is_live(&self, key: &str) -> bool {
        self.live.lock().unwrap().contains(key)
    }

    pub(crate) fn is_settling(&self, key: &str) -> bool {
        self.settling.lock().unwrap().contains(key)
    }
}

/// Debug log of a run change: the new phase and the new timeline events.
fn trace_run(before: Phase, events_before: usize, r: &Run) {
    if r.phase != before {
        crate::debug::log("run", &format!("{}: {:?} → {:?}", r.key, before, r.phase));
    }
    for e in r.events.iter().skip(events_before) {
        let mut line = format!("{}: [{}] {}", r.key, e.kind, e.text);
        if !e.detail.is_empty() {
            line = format!("{line}\n{}", crate::debug::head(&e.detail, 8));
        }
        if e.kind == "error" || e.kind == "fail" {
            crate::debug::error("run", &line);
        } else {
            crate::debug::log("run", &line);
        }
    }
}
