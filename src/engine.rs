//! The workflow: In Progress -> implementation agent -> QA agent -> Done,
//! or back to the implementation agent with the QA findings.

use crate::actions::{self, ActionRun};
use crate::config::{Board, BoardFilter, Config, Harness, Lane, LaneStep, Vault, app_data_dir, step, write_atomic};
use crate::gitlab::{GitLab, GlUser, MergeRequest};
use crate::jira::{Jira, Me, Ticket, Transition};
use crate::prompts;
use crate::t3::{T3, ThreadState, TurnResult, TurnTarget};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

// ---------------------------------------------------------------- model

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// The implementation agent works.
    Implementing,
    /// An agent waits for an answer from the user.
    NeedsInput,
    /// The implementation agent finished; QA did not start (automation off).
    ImplDone,
    /// The QA agent works.
    Qa,
    /// QA passed.
    Passed,
    /// QA failed too many times. The user must decide.
    NeedsYou,
    /// An agent run or a CLI call failed.
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Agent {
    Implement,
    Qa,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThreadRef {
    pub id: String,
    pub title: String,
    pub link: String,
    pub branch: String,
    pub worktree_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub at: String,
    /// start | jira | warn | question | answer | done | qa | pass | fail | error | info
    pub kind: String,
    pub text: String,
    pub detail: String,
    pub items: Vec<String>,
}

impl Default for Event {
    fn default() -> Self {
        Self {
            at: now(),
            kind: "info".into(),
            text: String::new(),
            detail: String::new(),
            items: vec![],
        }
    }
}

/// A turn that this app started and waits for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub agent: Agent,
    pub title: String,
    pub started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub key: String,
    /// The board where the agent works: its lanes and pipeline move the card.
    /// A run from before boards gets the first board when the app starts.
    pub board: String,
    pub summary: String,
    pub project_id: String,
    pub project_title: String,
    pub project_root: String,
    pub base_branch: String,
    pub branch: String,
    pub implement: Harness,
    pub qa: Harness,
    pub qa_enabled: bool,
    /// The agent finds the repository itself (thread starts in "No project").
    pub auto_repo: bool,
    pub impl_thread: Option<ThreadRef>,
    pub qa_thread: Option<ThreadRef>,
    pub phase: Phase,
    pub phase_since: String,
    /// Which agent the user must answer when phase is NeedsInput.
    pub waiting_on: Agent,
    /// The agent has an approval request open in T3 Code.
    pub pending_requests: u64,
    pub round: u32,
    pub question: String,
    pub impl_summary: String,
    pub qa_summary: String,
    /// The texts of the blockers that wait or went back (the UI shows these).
    pub findings: Vec<String>,
    /// The same blockers with their proof and the developer's replies.
    pub finding_info: Vec<prompts::Finding>,
    /// Findings that do not go back: minor ones, and ones the reviewer kept
    /// as a note or dropped. The user reads them.
    pub notes: Vec<String>,
    /// The commit the last QA round reviewed.
    pub qa_commit: String,
    /// Open a draft merge request when the agent finishes, before QA.
    pub mr_early: bool,
    /// The agent found that the code already does what the ticket asks and
    /// committed nothing. The run waits for the user; no QA and no merge request.
    pub no_change: bool,
    /// The developer agent fixes the merge request: `pipeline` or `conflicts`. Empty: no fix.
    pub fixing: String,
    /// The phase to go back to when the fix is done. QA does not run again.
    pub fix_from: Option<Phase>,
    pub events: Vec<Event>,
    pub pending: Option<Pending>,
    /// T3 `latestRunId` when the app last read a result from the waiting thread.
    pub seen_run_id: String,
    pub created_at: String,
    /// Linked T3 environment where the agents work. Empty = this machine.
    /// The local threads are then coordinators that drive threads there.
    pub environment_id: String,
    pub environment_label: String,
    /// T3 project id in the linked environment.
    pub remote_project_id: String,
    pub remote_impl_thread: Option<ThreadRef>,
    pub remote_qa_thread: Option<ThreadRef>,
    /// The local harness of the coordinator threads. `implement` and `qa`
    /// are then harnesses of the linked environment.
    pub coordinator: Harness,
    /// Coordinator turns in a row that ended without a result.
    pub empty_turns: u32,
    /// The merge request that the app opened in GitLab.
    pub mr: Option<MergeRequest>,
    /// "" | "pushing" | "error"
    pub mr_step: String,
    pub mr_error: String,
    /// The Jira status the ticket had each time the pipeline put it in a
    /// lane, by lane id. A later move to that lane tries this status first.
    pub lane_status: BTreeMap<String, String>,
    /// Old place of the hold (now `Shared::holds`). Read once to move it;
    /// never written.
    #[serde(skip_serializing)]
    pub hold_lane: String,
    #[serde(skip_serializing)]
    pub hold_status: String,
    /// Autopilot started this run.
    pub autopilot: bool,
    /// The run failed because of T3 Code or its CLI, not because of the
    /// agent's work: Autopilot can try it again.
    pub retryable: bool,
    /// The times Autopilot tried this run again.
    pub auto_tries: u32,
    /// Pipeline fixes that Autopilot sent, and the last pipeline it handled.
    pub auto_pipeline_fixes: u32,
    pub auto_pipeline_id: u64,
    /// Conflict fixes that Autopilot sent, and the head commit it sent one for.
    pub auto_conflict_fixes: u32,
    pub auto_conflict_sha: String,
    /// Answers of the stand-in agent, and the last question it took.
    pub standin_answers: u32,
    pub standin_question: String,
    /// The head commit that Autopilot tried to merge.
    pub auto_merge_sha: String,
    /// Set in memory only: a CLI process waits for this run's current turn.
    #[serde(skip_deserializing)]
    pub live: bool,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            key: String::new(),
            board: String::new(),
            summary: String::new(),
            project_id: String::new(),
            project_title: String::new(),
            project_root: String::new(),
            base_branch: String::new(),
            branch: String::new(),
            implement: Harness::default(),
            qa: Harness::default(),
            qa_enabled: true,
            auto_repo: false,
            impl_thread: None,
            qa_thread: None,
            phase: Phase::Implementing,
            phase_since: now(),
            waiting_on: Agent::Implement,
            pending_requests: 0,
            round: 1,
            question: String::new(),
            impl_summary: String::new(),
            qa_summary: String::new(),
            findings: vec![],
            finding_info: vec![],
            notes: vec![],
            qa_commit: String::new(),
            mr_early: false,
            no_change: false,
            fixing: String::new(),
            fix_from: None,
            events: vec![],
            pending: None,
            seen_run_id: String::new(),
            created_at: now(),
            environment_id: String::new(),
            environment_label: String::new(),
            remote_project_id: String::new(),
            remote_impl_thread: None,
            remote_qa_thread: None,
            coordinator: Harness::default(),
            empty_turns: 0,
            mr: None,
            mr_step: String::new(),
            mr_error: String::new(),
            lane_status: BTreeMap::new(),
            hold_lane: String::new(),
            hold_status: String::new(),
            autopilot: false,
            retryable: false,
            auto_tries: 0,
            auto_pipeline_fixes: 0,
            auto_pipeline_id: 0,
            auto_conflict_fixes: 0,
            auto_conflict_sha: String::new(),
            standin_answers: 0,
            standin_question: String::new(),
            auto_merge_sha: String::new(),
            live: false,
        }
    }
}

impl Run {
    fn set_phase(&mut self, p: Phase) {
        if self.phase != p {
            self.phase = p;
            self.phase_since = now();
        }
        if p != Phase::Failed {
            self.retryable = false;
        }
    }
    /// A failure of T3 Code or its CLI: Autopilot can try the run again.
    fn fail_retryable(&mut self) {
        self.set_phase(Phase::Failed);
        self.retryable = true;
    }
    pub(crate) fn event(&mut self, kind: &str, text: impl Into<String>) -> &mut Event {
        self.events.push(Event {
            kind: kind.into(),
            text: text.into(),
            ..Default::default()
        });
        self.events.last_mut().unwrap()
    }
    pub(crate) fn thread(&self, a: Agent) -> Option<&ThreadRef> {
        match a {
            Agent::Implement => self.impl_thread.as_ref(),
            Agent::Qa => self.qa_thread.as_ref(),
        }
    }
    fn is_remote(&self) -> bool {
        !self.environment_id.is_empty()
    }
    fn remote_thread_mut(&mut self, a: Agent) -> &mut Option<ThreadRef> {
        match a {
            Agent::Implement => &mut self.remote_impl_thread,
            Agent::Qa => &mut self.remote_qa_thread,
        }
    }
    fn thread_mut(&mut self, a: Agent) -> &mut Option<ThreadRef> {
        match a {
            Agent::Implement => &mut self.impl_thread,
            Agent::Qa => &mut self.qa_thread,
        }
    }
    /// The agent whose thread is active in the current phase.
    fn active_agent(&self) -> Option<Agent> {
        match self.phase {
            Phase::Implementing => Some(Agent::Implement),
            Phase::Qa => Some(Agent::Qa),
            Phase::NeedsInput => Some(self.waiting_on),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardTicket {
    #[serde(flatten)]
    pub ticket: Ticket,
    /// The board that shows the card. A ticket on two boards has a card on each.
    pub board: String,
    /// The lane id on that board.
    pub column: String,
    /// Set when the board holds the card in `column` and Jira's status puts
    /// it somewhere else, or when the status sync is off for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Grows with each snapshot. The page drops a snapshot older than the one
    /// it shows: a command's answer can arrive after a newer event.
    pub seq: u64,
    /// True when the board shows: Jira is connected, or the user chose to use
    /// Prompt Factory without Jira, or there are local tasks.
    pub board: bool,
    /// True when Jira is connected.
    pub connected: bool,
    pub cloud: bool,
    pub me: Option<Me>,
    pub config: Config,
    pub tickets: Vec<BoardTicket>,
    pub runs: BTreeMap<String, Run>,
    pub t3_online: bool,
    /// The T3 Code CLI is on this computer.
    pub t3_installed: bool,
    pub last_sync: Option<String>,
    pub sync_error: Option<String>,
    pub syncing: bool,
    /// True until the saved Jira session is restored at startup.
    pub starting: bool,
    pub gitlab: Option<GitLabInfo>,
    /// The lane step and custom action log, oldest first.
    pub action_runs: Vec<ActionRun>,
    /// Ticket key → its merge request: the run's, else one that GitLab search found.
    pub mrs: BTreeMap<String, MergeRequest>,
    /// Tickets with no merge request in `mrs` that were not searched yet (or
    /// could not be: no GitLab). "No merge request" is not sure for them.
    pub mr_unknown: Vec<String>,
    /// The Autopilot button in the top bar, by board id.
    pub autopilot: BTreeMap<String, crate::autopilot::Status>,
    /// The last read of each board source, by `board|source`.
    pub sources: BTreeMap<String, crate::sources::SourceStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLabInfo {
    pub url: String,
    pub user: Option<GlUser>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchRequest {
    pub key: String,
    /// Empty or None: the agent finds the repository.
    pub project_id: Option<String>,
    pub base_branch: String,
    pub branch: String,
    pub implement: Harness,
    pub qa: Harness,
    pub qa_enabled: bool,
    /// Open a draft merge request when the agent finishes, before QA.
    #[serde(default)]
    pub mr_early: bool,
    pub prompt: String,
    /// Linked T3 environment. Empty or None: this machine.
    #[serde(default)]
    pub environment_id: Option<String>,
    /// The lane the ticket goes to. Empty or None: the lane where agents work.
    #[serde(default)]
    pub lane: Option<String>,
    /// The board where the agent works. Empty or None: `Shared::board_of`.
    #[serde(default)]
    pub board: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub prompt: String,
    pub branch: String,
}

// ---------------------------------------------------------------- shared state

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
    /// Jira tickets that the user put on a board that its JQL does not return
    /// (a new issue, or a card moved there), by board id. Saved: a sync keeps them.
    pub added_keys: Mutex<BTreeMap<String, Vec<String>>>,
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
    /// The last read of each board source, by `board|source`.
    pub source_status: Mutex<BTreeMap<String, crate::sources::SourceStatus>>,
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
/// the board only.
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
}

impl Hold {
    /// True when the hold still puts the card in its lane.
    fn applies(&self, t: &Ticket, b: &Board) -> bool {
        b.lane(&self.lane).is_some() && (self.unsynced || self.status.eq_ignore_ascii_case(&t.status))
    }
}

/// The key of a hold: each board holds its own card of the ticket. Board ids
/// and ticket keys have no colon.
pub fn hold_key(board: &str, key: &str) -> String {
    format!("{board}:{key}")
}

/// The board id and the ticket key of a hold key.
fn split_hold_key(k: &str) -> (&str, &str) {
    k.split_once(':').unwrap_or(("", k))
}

fn holds_path() -> std::path::PathBuf {
    app_data_dir().join("holds.json")
}

fn added_path() -> std::path::PathBuf {
    app_data_dir().join("added-cards.json")
}

/// A hand-added card leaves its board when its ticket is done and has not
/// changed for the board's "updated" days (14 when the filter has none).
fn added_card_is_old(t: &Ticket, b: &Board) -> bool {
    if t.status_category != "done" {
        return false;
    }
    let days = if b.filter.updated_days > 0 { b.filter.updated_days } else { 14 };
    let updated = chrono::DateTime::parse_from_str(&t.updated, "%Y-%m-%dT%H:%M:%S%.f%z").or_else(|_| chrono::DateTime::parse_from_rfc3339(&t.updated));
    updated.is_ok_and(|d| chrono::Utc::now().signed_duration_since(d).num_days() >= i64::from(days))
}

fn save_added(added: &BTreeMap<String, Vec<String>>) {
    let _ = std::fs::create_dir_all(app_data_dir());
    if let Ok(text) = serde_json::to_string_pretty(added) {
        let _ = write_atomic(&added_path(), text.as_bytes());
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn runs_path() -> std::path::PathBuf {
    app_data_dir().join("runs.json")
}

impl Shared {
    pub fn new(app: AppHandle) -> Self {
        let config = Config::load();
        let first = config.first_board();
        let mut runs: BTreeMap<String, Run> = std::fs::read_to_string(runs_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut holds: BTreeMap<String, Hold> = std::fs::read_to_string(holds_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Holds from before boards: they are the first board's.
        let mut changed = false;
        if holds.keys().any(|k| !k.contains(':')) {
            holds = holds
                .into_iter()
                .map(|(k, h)| if k.contains(':') { (k, h) } else { (hold_key(&first, &k), h) })
                .collect();
            changed = true;
        }
        // Holds from before they had their own file.
        for (k, r) in runs.iter_mut() {
            if !r.hold_lane.is_empty() {
                holds.entry(hold_key(&first, k)).or_insert_with(|| Hold {
                    lane: r.hold_lane.clone(),
                    status: r.hold_status.clone(),
                    ..Default::default()
                });
                r.hold_lane.clear();
                r.hold_status.clear();
                changed = true;
            }
            // Runs from before boards, and runs of a board that is gone.
            if !config.boards.iter().any(|b| b.id == r.board) {
                r.board = first.clone();
                changed = true;
            }
        }
        if changed {
            // Both files at once: the runs drop the old fields, so the holds
            // cannot come back from them after a restart.
            for (path, text) in [(holds_path(), serde_json::to_string_pretty(&holds)), (runs_path(), serde_json::to_string_pretty(&runs))] {
                if let Ok(text) = text {
                    let _ = write_atomic(&path, text.as_bytes());
                }
            }
        }
        // A push that was in progress when the app stopped has no waiter now.
        for r in runs.values_mut() {
            if r.mr_step == "pushing" {
                r.mr_step = "error".into();
                r.mr_error = "Prompt Factory stopped before the push finished. Try again.".into();
            }
            // Runs from before thread links were made openable.
            let env = r.environment_id.clone();
            for t in [&mut r.remote_impl_thread, &mut r.remote_qa_thread].into_iter().flatten() {
                t.link = thread_url(&t.link, &env, &t.id);
            }
        }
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
            added_keys: Mutex::new(std::fs::read_to_string(added_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()),
            live: Mutex::new(HashSet::new()),
            settling: Mutex::new(HashSet::new()),
            gitlab: Mutex::new(None),
            gitlab_user: Mutex::new(None),
            gitlab_error: Mutex::new(None),
            action_runs: Mutex::new(actions::load_log()),
            snapshot_seq: std::sync::atomic::AtomicU64::new(0),
            found_mrs: Mutex::new(BTreeMap::new()),
            source_status: Mutex::new(BTreeMap::new()),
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
            .ok_or_else(|| anyhow!("Jira is not connected. Connect it in Settings → Jira."))
    }

    pub fn snapshot(&self) -> Snapshot {
        // Taken first: the state read below is at least as new as the number.
        let seq = self.snapshot_seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let cfg = self.config();
        let live = self.live.lock().unwrap().clone();
        let mut runs = self.runs.lock().unwrap().clone();
        let holds = self.holds.lock().unwrap().clone();
        let local: Vec<(String, Ticket)> = self
            .tasks
            .lock()
            .unwrap()
            .tasks
            .iter()
            .map(|t| (cfg.board(&t.board).id.clone(), crate::tasks::ticket_of(t, &cfg)))
            .collect();
        let jira_tickets = self.tickets.lock().unwrap().clone();
        let board_keys = self.board_keys.lock().unwrap().clone();
        let mut tickets: Vec<BoardTicket> = Vec::new();
        for b in &cfg.boards {
            let keys = board_keys.get(&b.id).cloned().unwrap_or_default();
            let on_board = keys.iter().filter_map(|k| jira_tickets.iter().find(|t| &t.key == k));
            let tasks = local.iter().filter(|(id, _)| *id == b.id).map(|(_, t)| t);
            for t in on_board.chain(tasks) {
                let hold = holds.get(&hold_key(&b.id, &t.key));
                // "No lane": the board leaves the ticket out, but not work on this board.
                let worked = hold.is_some() || runs.get(&t.key).is_some_and(|r| r.board == b.id);
                if !t.local && !worked && b.no_lane.contains(&t.status.to_lowercase()) {
                    continue;
                }
                let column = board_lane(t, hold, b);
                // Shown only when it changes something, or the sync is off.
                let hold = hold.filter(|h| !t.local && h.applies(t, b) && (h.unsynced || lane_for(t, b) != column)).cloned();
                tickets.push(BoardTicket { column, hold, board: b.id.clone(), ticket: t.clone() });
            }
        }
        for (k, r) in runs.iter_mut() {
            r.live = live.contains(k);
        }
        let (mrs, mr_unknown) = {
            let found = self.found_mrs.lock().unwrap();
            let mrs: BTreeMap<String, MergeRequest> = tickets
                .iter()
                .filter_map(|t| {
                    let key = &t.ticket.key;
                    pick_mr(runs.get(key).and_then(|r| r.mr.as_ref()), found.get(key).and_then(|f| f.mr.as_ref()))
                        .map(|m| (key.clone(), m.clone()))
                })
                .collect();
            let unknown = tickets
                .iter()
                .map(|t| &t.ticket.key)
                .filter(|k| !mrs.contains_key(*k) && !found.get(*k).is_some_and(|f| f.searched))
                .cloned()
                .collect();
            (mrs, unknown)
        };
        let jira = self.jira.lock().unwrap().clone();
        let board = jira.is_some() || cfg.tasks.without_jira || !local.is_empty();
        let t3_online = self.t3.server_running();
        let autopilot = cfg
            .boards
            .iter()
            .map(|b| (b.id.clone(), crate::autopilot::status(&cfg, b, &tickets, &runs, t3_online)))
            .collect();
        Snapshot {
            autopilot,
            seq,
            board,
            mrs,
            mr_unknown,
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
        }
    }

    pub fn emit(&self) {
        let snap = self.snapshot();
        crate::web::publish(&snap);
        let _ = self.app.emit("snapshot", snap);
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
            let _ = std::fs::create_dir_all(app_data_dir());
            if let Ok(text) = serde_json::to_string_pretty(&*holds) {
                let _ = write_atomic(&holds_path(), text.as_bytes());
            }
        }
    }

    pub fn save_runs(&self) {
        // Write while the lock is held: else a save with an older copy can end last.
        let runs = self.runs.lock().unwrap();
        let _ = std::fs::create_dir_all(app_data_dir());
        if let Ok(text) = serde_json::to_string_pretty(&*runs) {
            let _ = write_atomic(&runs_path(), text.as_bytes());
        }
    }

    pub fn get_run(&self, key: &str) -> Option<Run> {
        self.runs.lock().unwrap().get(key).cloned()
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
            .ok_or_else(|| anyhow!("GitLab is not connected. Connect it in Settings → GitLab."))
    }

    /// The board ticket: a Jira ticket, or a local task.
    pub fn ticket(self: &Arc<Self>, key: &str) -> Option<Ticket> {
        self.tickets
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.key == key)
            .cloned()
            .or_else(|| crate::tasks::ticket(self, key))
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

    /// Puts a Jira ticket on a board (the board's JQL may not return it, for
    /// example a new ticket, or one that an agent works on).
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
        }
    }

    fn is_live(&self, key: &str) -> bool {
        self.live.lock().unwrap().contains(key)
    }

    fn is_settling(&self, key: &str) -> bool {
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

// ---------------------------------------------------------------- columns

/// Where a status that no lane lists shows until the user chooses its lane.
/// Only Jira's category counts (no status names: each company names its
/// statuses in its own way): new → the first lane; done → the done lane;
/// the others → the work lane. A move never sets such a status.
pub fn category_lane(category: &str, b: &Board) -> String {
    match category {
        "new" => b.first_lane(),
        "done" => b.done_lane(),
        _ => b.work_lane(),
    }
}

/// True when the user chose a place for the status: a lane lists it, or it is in "no lane".
pub fn status_placed(b: &Board, status: &str) -> bool {
    let s = status.to_lowercase();
    b.no_lane.contains(&s) || b.lanes.iter().any(|l| l.statuses.contains(&s))
}

/// The lane of a Jira status: the lane that lists it, else the automatic rules.
pub fn status_lane(status: &str, category: &str, b: &Board) -> String {
    b.lanes
        .iter()
        .find(|l| l.statuses.iter().any(|s| s.eq_ignore_ascii_case(status)))
        .map_or_else(|| category_lane(category, b), |l| l.id.clone())
}

/// The lane of a ticket. A lane label wins over the status, but not for a
/// ticket that is done in Jira.
pub fn lane_for(t: &Ticket, b: &Board) -> String {
    if t.local {
        return t.lane.clone();
    }
    if t.status_category != "done"
        && let Some(l) = b.lanes.iter().find(|l| {
            !l.label.is_empty() && t.labels.iter().any(|x| x.eq_ignore_ascii_case(&l.label))
        })
    {
        return l.id.clone();
    }
    status_lane(&t.status, &t.status_category, b)
}

pub fn lane_name(b: &Board, id: &str) -> String {
    b.lane(id).map_or_else(|| id.to_string(), |l| l.name.clone())
}

/// The lane where the board shows a ticket: the held lane while the hold
/// applies (see `Hold`), else `lane_for`.
pub fn board_lane(t: &Ticket, hold: Option<&Hold>, b: &Board) -> String {
    match hold {
        Some(h) if !t.local && h.applies(t, b) => h.lane.clone(),
        _ => lane_for(t, b),
    }
}

/// The lane where `board` shows the ticket now. Empty when the ticket is not on the board.
pub fn ticket_lane(sh: &S, board: &str, key: &str) -> String {
    let b = sh.board(board);
    sh.ticket(key)
        .map(|t| board_lane(&t, sh.hold(&b.id, key).as_ref(), &b))
        .unwrap_or_default()
}

/// Removes the holds that end: Jira changed the status (Jira wins), the
/// ticket is gone from the board, or the board is gone. A run on that board
/// gets an event when Jira moved its card.
fn prune_holds(sh: &S) {
    let cfg = sh.config();
    let tickets = sh.tickets.lock().unwrap().clone();
    let holds = sh.holds.lock().unwrap().clone();
    for (hk, h) in holds {
        let (board, key) = split_hold_key(&hk);
        let Some(b) = cfg.boards.iter().find(|b| b.id == board) else {
            sh.set_hold(board, key, None);
            continue;
        };
        match tickets.iter().find(|t| t.key == key) {
            Some(t) if h.applies(t, b) => {}
            Some(t) => {
                sh.set_hold(board, key, None);
                let lane = lane_name(b, &lane_for(t, b));
                if sh.board_of(key) == b.id {
                    sh.update(key, |r| {
                        r.event("jira", format!("Jira status changed to {}: the card follows Jira to {lane}", t.status));
                    });
                }
            }
            // Gone from the board. "Sync off" is the user's choice: it stays,
            // also when Jira did not answer for the ticket this time.
            None if !h.unsynced && !sh.is_local(key) => sh.set_hold(board, key, None),
            None => {}
        }
    }
}

/// True when a ticket with this Jira status may stay in `lane` with no
/// warning: the lane is between the first and the done lane, it names no
/// status and no label, Jira says the work is under way, and the user put
/// the status in no lane of its own. Jira projects often have one In
/// Progress status for all the middle lanes of a board (plan, test, review).
pub fn status_fits(b: &Board, lane: &str, status: &str, category: &str) -> bool {
    b.lane(lane).is_some_and(|l| {
        l.statuses.is_empty() && l.drop_status.is_empty() && l.label.is_empty()
    }) && category == "indeterminate"
        && !status_placed(b, status)
        && lane != b.first_lane()
        && lane != b.done_lane()
}

/// The Jira transition to put a ticket in `lane`, best first:
/// 1. the lane's drop status, unless the lane only shows it;
/// 2. the status the ticket had the last time the pipeline put it in this lane;
/// 3. the other statuses that the lane lists, in their order.
///
/// Only the statuses that the user put in the lane count, never a guess from
/// a status name or category, and never a status that the lane only shows
/// (`view_only`, for example a status that closes the ticket).
fn pick_transition<'a>(transitions: &'a [Transition], lane: &Lane, remembered: &str) -> Option<&'a Transition> {
    let is = |t: &Transition, s: &str| !s.is_empty() && t.to_status.eq_ignore_ascii_case(s);
    let settable = |s: &String| !lane.view_only.iter().any(|v| v.eq_ignore_ascii_case(s));
    let listed = |s: &str| lane.statuses.iter().filter(|x| settable(x)).any(|x| x.eq_ignore_ascii_case(s));
    transitions
        .iter()
        .find(|t| settable(&lane.drop_status) && is(t, &lane.drop_status))
        .or_else(|| transitions.iter().find(|t| listed(remembered) && is(t, remembered)))
        .or_else(|| {
            lane.statuses
                .iter()
                .filter(|s| settable(s))
                .find_map(|s| transitions.iter().find(|t| is(t, s)))
        })
}

/// Why Jira did not move a ticket from `status` to `lane`, with the moves that Jira allows now.
fn no_move_text(transitions: &[Transition], lane: &Lane, status: &str) -> String {
    let settable: Vec<&String> = lane.statuses.iter().filter(|s| !lane.view_only.contains(s)).collect();
    let mut text = if settable.is_empty() && lane.drop_status.is_empty() {
        format!("{} lists no Jira status that a move may set. Choose its statuses in Settings → Lanes.", lane.name)
    } else {
        format!("Jira has no move from {status} to a status of {}.", lane.name)
    };
    if !transitions.is_empty() {
        let allowed: Vec<&str> = transitions.iter().map(|t| t.to_status.as_str()).collect();
        text.push_str(&format!(" From {status}, Jira allows: {}.", allowed.join(", ")));
    }
    text
}

// ---------------------------------------------------------------- Jira sync

pub async fn connect(sh: &S, site: &str, email: &str, token: &str) -> Result<()> {
    let token = token.trim();
    let site_norm = crate::jira::normalize_site(site)?;
    let token = if token.is_empty() {
        crate::config::load_token(&site_norm).ok_or_else(|| anyhow!("Enter the API token."))?
    } else {
        token.to_string()
    };
    let jira = Jira::new(&site_norm, email, &token)?;
    let me = jira.myself().await?;
    crate::config::store_token(&site_norm, &token)?;
    crate::debug::remember_jira_email(email);
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.jira.site = site_norm;
        cfg.jira.email = email.trim().to_string();
        cfg.save()?;
    }
    *sh.jira.lock().unwrap() = Some(jira);
    *sh.me.lock().unwrap() = Some(me);
    sync(sh).await
}

/// Connects with the saved token, if there is one.
pub async fn restore(sh: &S) {
    let cfg = sh.config();
    if cfg.jira.site.is_empty() {
        return;
    }
    let Some(token) = crate::config::load_token(&cfg.jira.site) else {
        return;
    };
    let Ok(jira) = Jira::new(&cfg.jira.site, &cfg.jira.email, &token) else {
        return;
    };
    match jira.myself().await {
        Ok(me) => {
            *sh.jira.lock().unwrap() = Some(jira);
            *sh.me.lock().unwrap() = Some(me);
            let _ = sync(sh).await;
        }
        Err(e) => {
            // Keep the client so the board can retry; show the error.
            *sh.jira.lock().unwrap() = Some(jira);
            *sh.sync_error.lock().unwrap() = Some(e.to_string());
            sh.emit();
        }
    }
}

pub fn disconnect(sh: &S) {
    let site = sh.config().jira.site;
    crate::config::delete_token(&site);
    *sh.jira.lock().unwrap() = None;
    *sh.me.lock().unwrap() = None;
    sh.tickets.lock().unwrap().clear();
    sh.board_keys.lock().unwrap().clear();
    {
        let mut added = sh.added_keys.lock().unwrap();
        added.clear();
        save_added(&added);
    }
    *sh.sync_error.lock().unwrap() = None;
    sh.emit();
}

/// Saves a board's filter. Reloads from Jira when the JQL part changed.
pub async fn set_filter(sh: &S, board: &str, f: BoardFilter) -> Result<()> {
    let reload = {
        let mut cfg = sh.config.lock().unwrap();
        let b = cfg.board_mut(board).ok_or_else(|| anyhow!("There is no board \"{board}\"."))?;
        let reload = b.filter.updated_days != f.updated_days || b.filter.sprint != f.sprint;
        b.filter = f;
        cfg.save()?;
        reload
    };
    sh.emit();
    if reload && sh.jira.lock().unwrap().is_some() {
        sync(sh).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------- GitLab

pub async fn connect_gitlab(sh: &S, url: &str, token: &str) -> Result<()> {
    let base = crate::gitlab::normalize_url(url)?;
    let token = match token.trim() {
        "" => crate::config::load_secret(Vault::GitLab, &base)
            .ok_or_else(|| anyhow!("Enter the access token."))?,
        t => t.to_string(),
    };
    let gl = GitLab::new(&base, &token)?;
    let user = gl.user().await?;
    crate::config::store_secret(Vault::GitLab, &base, &token)?;
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.gitlab.url = base;
        cfg.save()?;
    }
    *sh.gitlab.lock().unwrap() = Some(gl);
    *sh.gitlab_user.lock().unwrap() = Some(user);
    *sh.gitlab_error.lock().unwrap() = None;
    sh.found_mrs.lock().unwrap().clear();
    sh.emit();
    let sh2 = sh.clone();
    tauri::async_runtime::spawn(async move {
        refresh_mrs(&sh2).await;
        discover_mrs(&sh2).await;
    });
    Ok(())
}

async fn restore_gitlab(sh: &S) {
    let url = sh.config().gitlab.url;
    if url.is_empty() {
        return;
    }
    let Some(token) = crate::config::load_secret(Vault::GitLab, &url) else {
        return;
    };
    let Ok(gl) = GitLab::new(&url, &token) else {
        return;
    };
    match gl.user().await {
        Ok(u) => *sh.gitlab_user.lock().unwrap() = Some(u),
        Err(e) => *sh.gitlab_error.lock().unwrap() = Some(e.to_string()),
    }
    *sh.gitlab.lock().unwrap() = Some(gl);
    sh.emit();
}

pub fn disconnect_gitlab(sh: &S) {
    let url = {
        let mut cfg = sh.config.lock().unwrap();
        let url = std::mem::take(&mut cfg.gitlab.url);
        let _ = cfg.save();
        url
    };
    crate::config::delete_secret(Vault::GitLab, &url);
    *sh.gitlab.lock().unwrap() = None;
    *sh.gitlab_user.lock().unwrap() = None;
    *sh.gitlab_error.lock().unwrap() = None;
    sh.found_mrs.lock().unwrap().clear();
    sh.emit();
}

/// Reads each board's JQL from Jira. A board with no JQL has no Jira
/// tickets. When one board's search fails, the other boards still load and
/// the failed board keeps the tickets it had.
pub async fn sync(sh: &S) -> Result<()> {
    let jira = sh.jira()?;
    *sh.syncing.lock().unwrap() = true;
    sh.emit();
    let cfg = sh.config();
    let t0 = std::time::Instant::now();
    if sh.me.lock().unwrap().is_none() {
        match jira.myself().await {
            Ok(me) => *sh.me.lock().unwrap() = Some(me),
            Err(e) => {
                *sh.syncing.lock().unwrap() = false;
                crate::debug::error("sync", &format!("Jira sync failed: {e:#}"));
                *sh.sync_error.lock().unwrap() = Some(e.to_string());
                sh.emit();
                return Err(e);
            }
        }
    }
    let old_tickets = sh.tickets.lock().unwrap().clone();
    let old_keys = sh.board_keys.lock().unwrap().clone();
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut board_keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut errors: Vec<(String, anyhow::Error)> = Vec::new();
    let mut not_searched: Vec<String> = Vec::new();
    for b in cfg.boards.iter().filter(|b| !b.jql.is_empty()) {
        let jql = crate::jira::filtered_jql(&b.jql, b.filter.updated_days, b.filter.sprint);
        crate::debug::log("sync", &format!("Jira sync of board {} started. JQL: {jql}", b.id));
        let found = match jira.search(&jql).await {
            Ok(list) => list,
            Err(e) => {
                crate::debug::error("sync", &format!("Jira sync of board {} failed: {e:#}", b.id));
                // Keep what the board showed before.
                let keep = old_keys.get(&b.id).cloned().unwrap_or_default();
                let list = old_tickets.iter().filter(|t| keep.contains(&t.key)).cloned().collect();
                errors.push((b.name.clone(), e));
                not_searched.push(b.id.clone());
                list
            }
        };
        let keys = board_keys.entry(b.id.clone()).or_default();
        for t in found {
            keys.push(t.key.clone());
            if !tickets.iter().any(|x| x.key == t.key) {
                tickets.push(t);
            }
        }
    }
    // What the JQL searches returned, before the run and hold cards go in.
    let jql_keys = board_keys.clone();
    // A card stays on its board when the JQL no longer returns it: a run's
    // card (the agent works on it there) and a held card (the user put it there).
    let mut wanted: Vec<(String, String)> = sh
        .runs
        .lock()
        .unwrap()
        .values()
        .map(|r| (cfg.board_or_first(&r.board), r.key.clone()))
        .collect();
    wanted.extend(sh.holds.lock().unwrap().keys().map(|k| {
        let (b, key) = split_hold_key(k);
        (b.to_string(), key.to_string())
    }));
    for (b, key) in wanted {
        if sh.is_local(&key) || !cfg.boards.iter().any(|x| x.id == b) {
            continue;
        }
        if !tickets.iter().any(|t| t.key == key) {
            match jira.issue(&key).await {
                Ok(t) => tickets.push(t),
                Err(_) => continue,
            }
        }
        let keys = board_keys.entry(b).or_default();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    // The cards that the user put on a board stay there. Read the list only
    // now: a card added while this sync ran is in it too.
    let added = sh.added_keys.lock().unwrap().clone();
    let mut fetched: Vec<Ticket> = Vec::new();
    for (b, list) in &added {
        if !cfg.boards.iter().any(|x| &x.id == b) {
            continue;
        }
        for key in list {
            if sh.is_local(key) || tickets.iter().chain(&fetched).any(|t| &t.key == key) {
                continue;
            }
            match jira.issue(key).await {
                Ok(t) => fetched.push(t),
                Err(e) => crate::debug::log("sync", &format!("{key} (added to board {b}): {e:#}")),
            }
        }
    }
    tickets.extend(fetched);
    {
        // Under the lock: add_to_board can add a key at any time. The boards
        // of now, not of the start of this sync: a board made while it ran
        // keeps its cards.
        let now_cfg = sh.config();
        let mut added = sh.added_keys.lock().unwrap();
        let mut keep: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (b, list) in added.iter() {
            let Some(board) = now_cfg.boards.iter().find(|x| &x.id == b) else { continue };
            // Searched in this sync, with the JQL of now.
            let searched = cfg.boards.iter().any(|x| &x.id == b && !x.jql.is_empty() && x.jql == board.jql) && !not_searched.contains(b);
            let found = jql_keys.get(b).cloned().unwrap_or_default();
            for key in list {
                if let Some(t) = tickets.iter().find(|t| &t.key == key) {
                    // The JQL returns it now: the board shows it as any other card.
                    if searched && found.contains(key) {
                        continue;
                    }
                    if added_card_is_old(t, board) {
                        continue;
                    }
                }
                // A ticket that Jira did not give now (no answer, or added
                // during this sync) stays in the list: the next sync tries again.
                keep.entry(b.clone()).or_default().push(key.clone());
            }
        }
        if *added != keep {
            *added = keep;
            save_added(&added);
        }
    }
    *sh.syncing.lock().unwrap() = false;
    crate::debug::log("sync", &format!("Jira sync done: {} tickets in {} ms", tickets.len(), crate::debug::ms(t0)));
    // The hand-added cards go on their boards. Here, not before the network
    // calls: a card added while the sync ran (with its ticket) is kept too.
    let added = sh.added_keys.lock().unwrap().clone();
    {
        let mut cur = sh.tickets.lock().unwrap();
        for t in cur.iter() {
            if added.values().any(|l| l.contains(&t.key)) && !tickets.iter().any(|x| x.key == t.key) {
                tickets.push(t.clone());
            }
        }
        *cur = tickets;
    }
    for (b, list) in added {
        let keys = board_keys.entry(b).or_default();
        for key in list {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    *sh.board_keys.lock().unwrap() = board_keys;
    *sh.last_sync.lock().unwrap() = Some(now());
    let error = match errors.len() {
        0 => None,
        1 if cfg.boards.len() == 1 => Some(errors[0].1.to_string()),
        _ => Some(errors.iter().map(|(n, e)| format!("{n}: {e}")).collect::<Vec<_>>().join("\n")),
    };
    *sh.sync_error.lock().unwrap() = error.clone();
    prune_holds(sh);
    sh.emit();
    match error {
        Some(e) if errors.len() == cfg.boards.iter().filter(|b| !b.jql.is_empty()).count() => Err(anyhow!(e)),
        _ => Ok(()),
    }
}

async fn refresh_ticket(sh: &S, key: &str) {
    if sh.is_local(key) {
        sh.emit();
        return;
    }
    let Ok(jira) = sh.jira() else { return };
    if let Ok(t) = jira.issue(key).await {
        let mut list = sh.tickets.lock().unwrap();
        match list.iter_mut().find(|x| x.key == key) {
            Some(x) => *x = t,
            None => list.push(t),
        }
    }
    prune_holds(sh);
    sh.emit();
}

/// What a move did in Jira. `problem` is set when Jira did not follow the
/// card: the board then holds the card in the lane (see `place`).
pub struct Moved {
    pub text: String,
    pub problem: Option<String>,
}

/// Puts the card in the lane and moves the ticket in Jira when Jira can
/// follow. When Jira cannot (no move from the status, a refusal, an error),
/// the board holds the card in the lane and `problem` says why. A ticket with
/// the status sync off moves on the board only. It runs no lane action (see
/// `enter_lane`).
pub async fn place(sh: &S, board: &str, key: &str, target: &str) -> Result<Moved> {
    let b = sh.board(board);
    if b.lane(target).is_none() {
        bail!("The board has no lane \"{target}\".");
    }
    if sh.is_local(key) {
        // A local task has no status: its lane is where it is.
        crate::tasks::set_lane(sh, key, target)?;
        return Ok(Moved { text: String::new(), problem: None });
    }
    sh.add_to_board(&b.id, key);
    if let Some(h) = sh.hold(&b.id, key).filter(|h| h.unsynced) {
        sh.set_hold(&b.id, key, Some(Hold { lane: target.to_string(), ..h }));
        sh.emit();
        return Ok(Moved { text: String::new(), problem: None });
    }
    let moved = match move_jira(sh, &b, key, target).await {
        Ok(m) => m,
        Err(e) => Moved { text: String::new(), problem: Some(e.to_string()) },
    };
    let mine = sh.board_of(key) == b.id;
    match sh.ticket(key) {
        Some(t) if lane_for(&t, &b) == target => {
            sh.set_hold(&b.id, key, None);
            if mine {
                sh.update(key, |r| {
                    r.lane_status.insert(target.to_string(), t.status.clone());
                });
            }
        }
        Some(t) => {
            let fits = moved.problem.is_none() && status_fits(&b, target, &t.status, &t.status_category);
            let reason = match &moved.problem {
                Some(p) => p.clone(),
                None if fits => String::new(),
                None => format!("Jira has no status for {} after the move.", lane_name(&b, target)),
            };
            sh.set_hold(&b.id, key, Some(Hold { lane: target.to_string(), status: t.status.clone(), reason, unsynced: false, fits }));
        }
        None => {}
    }
    sh.emit();
    Ok(moved)
}

/// Moves the ticket in Jira. Jira with no move to the lane or a refused move
/// is a `problem`, not an error: the lane labels are still set, and `place`
/// holds the card in the lane on the board.
async fn move_jira(sh: &S, b: &Board, key: &str, target: &str) -> Result<Moved> {
    let lane = b
        .lane(target)
        .cloned()
        .ok_or_else(|| anyhow!("The board has no lane \"{target}\"."))?;
    let jira = sh.jira()?;
    let ticket = match sh.ticket(key) {
        Some(t) => t,
        None => jira.issue(key).await?,
    };
    let remembered = |lane: &str| {
        sh.get_run(key)
            .filter(|r| r.board == b.id)
            .and_then(|r| r.lane_status.get(lane).cloned())
            .unwrap_or_default()
    };
    let current = status_lane(&ticket.status, &ticket.status_category, b);
    let mut done = Vec::new();
    let mut problem = None;

    if current != target {
        let transitions = jira.transitions(key).await?;
        let pick = pick_transition(&transitions, &lane, &remembered(target)).or_else(|| {
            // QA with no QA status: a ticket before the agent's lane (To Do)
            // reaches the agent's lane first, then the label marks QA. Never
            // from a lane after it: that would move the ticket back in Jira.
            let agent = b.agent_lane();
            let pos = |id: &str| b.lanes.iter().position(|l| l.id == id);
            let before = matches!((pos(&current), pos(&agent)), (Some(c), Some(a)) if c < a);
            if target == b.qa_lane() && !lane.label.is_empty() && before {
                let ip = b.lane(&agent)?;
                pick_transition(&transitions, ip, &remembered(&agent))
            } else {
                None
            }
        });
        match pick {
            Some(t) => match jira.do_transition(key, &t.id).await {
                Ok(()) => done.push(format!("{} → {}", ticket.status, t.to_status)),
                Err(e) => {
                    problem = Some(format!("Jira refused the move from {} to {}: {e}", ticket.status, t.to_status));
                }
            },
            // No status for this lane: the lane label marks it (below).
            None if !lane.label.is_empty() => {}
            // Jira's status already fits the lane: `place` holds the card quietly.
            None if status_fits(b, target, &ticket.status, &ticket.status_category) => {}
            None => problem = Some(no_move_text(&transitions, &lane, &ticket.status)),
        }
    }

    // Lane labels: the target lane's label when Jira has no status for it,
    // and no label of another lane.
    let after = jira.issue(key).await.ok();
    let after_lane = after
        .as_ref()
        .map(|t| status_lane(&t.status, &t.status_category, b))
        .unwrap_or_else(|| target.to_string());
    let labels = after.as_ref().map_or(&ticket.labels, |t| &t.labels);
    for l in b.lanes.iter().filter(|l| !l.label.is_empty()) {
        let has = labels.iter().any(|x| x.eq_ignore_ascii_case(&l.label));
        let want = l.id == target && after_lane != target;
        if want && !has {
            jira.set_label(key, &l.label, true).await?;
            done.push(format!("added label {}", l.label));
        } else if !want && has {
            jira.set_label(key, &l.label, false).await?;
            done.push(format!("removed label {}", l.label));
        }
    }
    refresh_ticket(sh, key).await;
    let text = if done.is_empty() && problem.is_none() {
        format!("already in {}", lane.name)
    } else {
        done.join(", ")
    };
    Ok(Moved { text, problem })
}

/// `place` for the agent pipeline. Records the result as run events and
/// returns the lane the card came from, for `after_steps`.
///
/// When Jira cannot show the lane, the board holds the card in the lane while
/// the Jira status stays as it is: the card shows where the agent works.
async fn arrive(sh: &S, key: &str, target: &str) -> String {
    let board = sh.board_of(key);
    let from = ticket_lane(sh, &board, key);
    // No lane for this step on the board (for example, a board without QA): the card stays.
    if target.is_empty() {
        return from;
    }
    let res = place(sh, &board, key, target).await;
    let name = lane_name(&sh.board(&board), target);
    let status = sh.ticket(key).map(|t| t.status).unwrap_or_default();
    sh.update(key, |r| match &res {
        Ok(m) => {
            if !m.text.is_empty() {
                r.event("jira", format!("Jira: {}", m.text));
            }
            // A refused move is not a quiet Jira step: the ticket is not where the board shows it.
            if let Some(p) = &m.problem {
                r.event("warn", format!("Jira stays in {status}; the board shows the card in {name}")).detail = p.clone();
            }
        }
        Err(e) => {
            r.event("error", format!("Could not move the ticket to {name}")).detail = e.to_string();
        }
    });
    from
}

/// Autopilot moves a card on its run's board: the board places it and runs the lane's steps.
pub async fn move_by_autopilot(sh: &S, key: &str, lane: &str) {
    let from = arrive(sh, key, lane).await;
    after_steps(sh, &sh.board_of(key), key, lane, &from);
}

fn is_start(s: &LaneStep) -> bool {
    s.action == step::START_AGENT || s.action == step::START_QA
}

/// True when the lane starts the agent or QA (`what`) for a card from `from`.
fn lane_starts(b: &Board, lane: &str, from: &str, what: &str) -> bool {
    b.lane(lane).is_some_and(|l| l.steps_from(from).iter().any(|s| s.action == what))
}

/// A card dropped on a lane (or moved with "Move to"): move the ticket in
/// Jira, then run the lane's steps for a card from its lane. The start dialog
/// for "Start agent" is the page's job; here that step only sends waiting QA
/// findings back.
///
/// Returns why Jira did not follow, when it did not: the card stays in the
/// lane on the board all the same.
pub async fn enter_lane(sh: &S, board: &str, key: &str, lane_id: &str) -> Result<Option<String>> {
    let b = sh.board(board);
    if b.lane(lane_id).is_none() {
        bail!("The board has no lane \"{lane_id}\".");
    }
    let from = ticket_lane(sh, &b.id, key);
    // A run on another board is that board's work: this board's lanes do not start or send back its agents.
    let run = sh.get_run(key).filter(|r| r.board == b.id);
    let idle = !sh.is_live(key);
    if idle
        && lane_starts(&b, lane_id, &from, step::START_QA)
        && run.as_ref().is_some_and(|r| {
            r.impl_thread.as_ref().is_some_and(|t| !t.id.is_empty()) && r.phase != Phase::Passed
        })
    {
        start_qa_in(sh, key, lane_id).await?;
        return Ok(None);
    }
    if idle
        && lane_starts(&b, lane_id, &from, step::START_AGENT)
        && run
            .as_ref()
            .is_some_and(|r| !r.findings.is_empty() && r.phase == Phase::NeedsYou)
    {
        send_back_in(sh, key, lane_id).await;
        return Ok(None);
    }
    let moved = place(sh, &b.id, key, lane_id).await?;
    after_steps(sh, &b.id, key, lane_id, &from);
    Ok(moved.problem)
}

/// Runs the lane's other steps (merge request, comment, custom actions) for a
/// card that came from `from`, one after the other, in the background. Each
/// step runs also when the one before it failed. Results go in the action log.
pub fn after_steps(sh: &S, board: &str, key: &str, lane_id: &str, from: &str) {
    if from == lane_id {
        return;
    }
    let b = sh.board(board);
    let Some(lane) = b.lane(lane_id).cloned() else { return };
    let steps: Vec<LaneStep> = lane.steps_from(from).into_iter().filter(|s| !is_start(s)).collect();
    if steps.is_empty() {
        return;
    }
    let mv = actions::Moving {
        board: b.id.clone(),
        by_hand: false,
        lane: lane.name.clone(),
        from: if from.is_empty() { String::new() } else { lane_name(&b, from) },
    };
    let (sh, key) = (sh.clone(), key.to_string());
    tauri::async_runtime::spawn(async move {
        for s in steps {
            match s.action.as_str() {
                step::OPEN_MR => {
                    let run = sh.get_run(&key);
                    let open = run.as_ref().is_some_and(|r| r.mr.as_ref().is_some_and(|m| m.state == "opened"));
                    if run.as_ref().is_some_and(|r| r.no_change) {
                        sh.update(&key, |r| {
                            r.event("info", "No merge request: the agent changed nothing");
                        });
                    } else if run.is_some() && !sh.is_live(&key) && !open {
                        request_mr(&sh, &key).await;
                    }
                }
                step::COMMENT => {
                    if !s.comment.is_empty() {
                        actions::comment(&sh, &key, &s.comment, &mv).await;
                    }
                }
                id => {
                    if let Some(stage) = step::stage_id(id) {
                        crate::stages::run(&sh, &mv.board, &key, stage, &mv).await;
                    } else if let Some(a) = sh.config().action(id).cloned() {
                        actions::run(&sh, &key, &a, &mv).await;
                    }
                }
            }
        }
    });
}

// ---------------------------------------------------------------- dispatch

/// The newest finished result of each agent action for the ticket, oldest
/// first: what a triage (or another agent) found before the developer starts.
/// Only readiness checks and actions of lanes before In Progress count: the
/// steps after the work (for example release notes) are not about the plan.
fn earlier_findings(sh: &S, board: &str, key: &str) -> Vec<(String, String, String)> {
    let b = sh.board(board);
    let first = sh.config().first_board();
    let agent = b.agent_lane();
    let start = b.lanes.iter().position(|l| l.id == agent).unwrap_or(usize::MAX);
    let before = |name: &str| b.lanes.iter().position(|l| l.name == name).is_some_and(|i| i < start);
    let log = sh.action_runs.lock().unwrap();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(String, String, String)> = log
        .iter()
        .rev()
        .filter(|r| {
            r.key == key
                // Runs of this board only. Old runs have no board: they belong
                // to the first board, which got the settings from before boards.
                && (r.board == b.id || (r.kind == "agent" && r.board.is_empty() && b.id == first))
                && (r.kind == "agent" || r.kind == "stage")
                && (r.state == "ok" || r.state == "waits")
                && !r.detail.trim().is_empty()
        })
        .filter(|r| r.ready.is_some() || before(&r.lane))
        .filter(|r| seen.insert(r.action.clone()))
        .map(|r| {
            let mut detail = r.detail.clone();
            if r.already_done {
                detail.push_str(
                    "\n\nIt found that the code already does what the ticket asks. Check that first. \
If it is true, commit nothing and report `no_change` with the evidence.",
                );
            }
            // Answered questions go in "Answers from the user"; here only the open ones.
            let open: Vec<&String> = r
                .missing
                .iter()
                .enumerate()
                .filter(|(i, _)| r.answers.get(*i).is_none_or(|a| a.trim().is_empty()))
                .map(|(_, m)| m)
                .collect();
            if !open.is_empty() {
                detail.push_str("\n\nIt found these open questions:\n");
                detail.push_str(&open.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n"));
            }
            (r.name.clone(), r.finished.get(..10).unwrap_or(&r.finished).to_string(), detail)
        })
        .collect();
    out.reverse();
    out
}

/// The ticket with its newest comments: from Jira, or from a local task.
pub async fn ticket_and_comments(sh: &S, key: &str) -> Result<(Ticket, Vec<crate::jira::Comment>)> {
    if let Some(t) = crate::tasks::ticket(sh, key) {
        return Ok((t, crate::tasks::comments(sh, key, 5)));
    }
    let jira = sh.jira()?;
    let ticket = jira.issue(key).await?;
    let comments = jira.comments(key, 5).await.unwrap_or_default();
    Ok((ticket, comments))
}

/// Adds a comment to the ticket: in Jira, or on the local task.
pub async fn add_note(sh: &S, key: &str, text: &str) -> Result<()> {
    if sh.is_local(key) {
        crate::tasks::add_comment(sh, key, text)?;
        return Ok(());
    }
    sh.jira()?.add_comment(key, text).await
}

pub async fn draft(sh: &S, board: &str, key: &str) -> Result<Draft> {
    let (ticket, comments) = ticket_and_comments(sh, key).await?;
    let branch = prompts::branch_name(&sh.config().git.branch_prefix, &ticket.key, &ticket.summary);
    Ok(Draft {
        prompt: prompts::implement_brief(&ticket, &comments, &sh.config().prompts.implement)
            + &prompts::earlier_findings(&earlier_findings(sh, board, key))
            + &prompts::answers_block(&crate::actions::user_answers(sh, key)),
        branch,
    })
}

async fn unique_branch(root: &str, wanted: &str) -> String {
    let exists = |b: String| {
        let root = root.to_string();
        async move {
            tokio::process::Command::new("git")
                .args([
                    "-C",
                    &root,
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{b}"),
                ])
                .output()
                .await
                .map(|o| o.status.success())
                .unwrap_or(false)
        }
    };
    if !exists(wanted.to_string()).await {
        return wanted.to_string();
    }
    for i in 2..50 {
        let b = format!("{wanted}-{i}");
        if !exists(b.clone()).await {
            return b;
        }
    }
    format!("{wanted}-{}", chrono::Utc::now().timestamp())
}

/// The local harness for a run's coordinator. Runs from before this field
/// existed used the implementation harness; they get the default now.
pub(crate) fn coordinator_of(sh: &S, run: &Run) -> Harness {
    if run.coordinator.provider.is_empty() {
        sh.config.lock().unwrap().agents.coordinator.clone()
    } else {
        run.coordinator.clone()
    }
}

/// The tickets whose implementation run is starting. The start awaits Git and
/// T3 Code before the run exists, so two starts of one ticket (two boards, two
/// viewers) could both pass the "already at work" check without it.
static STARTING: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Starting(String);

impl Starting {
    fn take(key: &str) -> Option<Starting> {
        let mut list = STARTING.lock().unwrap();
        if list.iter().any(|k| k == key) {
            return None;
        }
        list.push(key.to_string());
        Some(Starting(key.to_string()))
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        STARTING.lock().unwrap().retain(|k| *k != self.0);
    }
}

pub async fn dispatch(sh: &S, req: DispatchRequest) -> Result<()> {
    let board = match req.board.as_deref().map(str::trim) {
        Some(b) if !b.is_empty() => sh.config().board_or_first(b),
        _ => sh.board_of(&req.key),
    };
    // Kept until the start ends; then the run exists, and the check below sees it.
    let _starting = Starting::take(&req.key).ok_or_else(|| anyhow!("{} has an agent that starts now.", req.key))?;
    if let Some(r) = sh.get_run(&req.key) {
        let there = if r.board == board { String::new() } else { format!(" on the board {}", sh.board(&r.board).name) };
        if matches!(r.phase, Phase::Implementing | Phase::Qa) || sh.is_live(&req.key) {
            bail!("{} already has an agent at work{there}.", req.key);
        }
        if r.phase == Phase::NeedsInput && r.board != board {
            bail!("{} has an agent that waits for your answer{there}. Answer it or stop it there first.", req.key);
        }
    }
    let remote = req
        .environment_id
        .as_deref()
        .is_some_and(|id| !id.trim().is_empty());
    // On a linked machine an empty harness means "that machine's default".
    if !remote && (req.implement.provider.is_empty() || req.implement.model.is_empty()) {
        bail!("Choose a harness and a model.");
    }
    let wanted = if req.branch.trim().is_empty() {
        format!("factory/{}", req.key.to_lowercase())
    } else {
        req.branch.trim().to_string()
    };
    let ticket = sh.ticket(&req.key);
    let summary = ticket
        .as_ref()
        .map(|t| t.summary.clone())
        .unwrap_or_default();
    let title = format!("{} · {}", req.key, summary);
    let pinned = req.project_id.as_deref().filter(|id| !id.is_empty());
    let env_id = req
        .environment_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(String::from);
    let coordinator = {
        let mut cfg = sh.config.lock().unwrap();
        cfg.last_environment_id = env_id.clone().unwrap_or_default();
        cfg.last_mr_early = req.mr_early;
        if let Some(id) = &env_id {
            cfg.remote_agents.insert(
                id.clone(),
                crate::config::RemoteAgents {
                    implement: req.implement.clone(),
                    qa: req.qa.clone(),
                },
            );
        }
        let _ = cfg.save();
        cfg.agents.coordinator.clone()
    };
    // A local task has no project to match the repositories against.
    let (pkey, pname) = ticket
        .as_ref()
        .filter(|t| !t.local)
        .map(|t| (t.project_key.clone(), t.project_name.clone()))
        .unwrap_or_default();

    let (run, target, prompt) = if let Some(env_id) = env_id {
        // The work runs in a linked T3 environment. A coordinator thread here
        // starts the agent there and relays its result.
        let env = sh
            .t3
            .environments()
            .await?
            .into_iter()
            .find(|e| e.id == env_id)
            .ok_or_else(|| {
                anyhow!("That environment is not linked any more. Link it again in Settings → Environments.")
            })?;
        let label = if env.label.is_empty() {
            env.id.clone()
        } else {
            env.label.clone()
        };
        let no_project = sh.t3.no_project_id()?;
        let mut run = Run {
            key: req.key.clone(),
            summary: summary.clone(),
            project_id: no_project.clone(),
            branch: wanted.clone(),
            implement: req.implement.clone(),
            qa: req.qa.clone(),
            qa_enabled: req.qa_enabled,
            mr_early: req.mr_early,
            auto_repo: true,
            environment_id: env.id.clone(),
            environment_label: label.clone(),
            coordinator: coordinator.clone(),
            ..Default::default()
        };
        run.event(
            "start",
            format!(
                "Implementation agent started on {label} · {}",
                sh.t3.harness_label(&req.implement, &env.id)
            ),
        )
        .detail = format!("The agent finds the repository on {label} · branch {wanted}");
        let message = format!(
            "{}{}",
            req.prompt.trim_end(),
            prompts::workflow_in_project(&req.key, &wanted, sh.config().git.attribution)
        );
        let prompt = prompts::remote_implement(
            &prompts::Remote {
                env_id: &env.id,
                env_label: &label,
                key: &req.key,
                title: &title,
                harness: &req.implement,
            },
            &pkey,
            &pname,
            &wanted,
            &message,
        );
        let target = TurnTarget::Start {
            project_id: no_project,
            title: format!("{title} · via {label}"),
            harness: coordinator,
            worktree_base: String::new(),
            branch: String::new(),
        };
        (run, target, prompt)
    } else if let Some(id) = pinned {
        // The user chose the repository: T3 makes the worktree.
        let project = sh
            .t3
            .projects()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| anyhow!("T3 Code project not found. Refresh the list."))?;
        if !project.is_git {
            bail!(
                "{} is not a git repository. The agents need git to make a worktree.",
                project.root
            );
        }
        let branch = unique_branch(&project.root, &wanted).await;
        {
            let mut cfg = sh.config.lock().unwrap();
            cfg.last_project_id = Some(project.id.clone());
            cfg.last_base_branch
                .insert(project.id.clone(), req.base_branch.clone());
            let _ = cfg.save();
        }
        let mut run = Run {
            key: req.key.clone(),
            summary: summary.clone(),
            project_id: project.id.clone(),
            project_title: project.title.clone(),
            project_root: project.root.clone(),
            base_branch: req.base_branch.clone(),
            branch: branch.clone(),
            implement: req.implement.clone(),
            qa: req.qa.clone(),
            qa_enabled: req.qa_enabled,
            mr_early: req.mr_early,
            ..Default::default()
        };
        run.event(
            "start",
            format!(
                "Implementation agent started · {}",
                sh.t3.harness_label(&req.implement, "")
            ),
        )
        .detail = format!(
            "{} · branch {branch} from {}",
            project.title, req.base_branch
        );
        let prompt = format!(
            "{}{}",
            req.prompt.trim_end(),
            prompts::workflow_in_project(&req.key, &branch, sh.config().git.attribution)
        );
        let target = TurnTarget::Start {
            project_id: project.id.clone(),
            title,
            harness: req.implement.clone(),
            worktree_base: req.base_branch.clone(),
            branch,
        };
        (run, target, prompt)
    } else {
        // The agent finds the repository, like a T3 thread with no project.
        let no_project = sh.t3.no_project_id()?;
        {
            let mut cfg = sh.config.lock().unwrap();
            cfg.last_project_id = Some(String::new());
            let _ = cfg.save();
        }
        let mut run = Run {
            key: req.key.clone(),
            summary: summary.clone(),
            project_id: no_project.clone(),
            branch: wanted.clone(),
            implement: req.implement.clone(),
            qa: req.qa.clone(),
            qa_enabled: req.qa_enabled,
            mr_early: req.mr_early,
            auto_repo: true,
            ..Default::default()
        };
        run.event(
            "start",
            format!(
                "Implementation agent started · {}",
                sh.t3.harness_label(&req.implement, "")
            ),
        )
        .detail = format!("The agent finds the repository · branch {wanted}");
        let prompt = format!(
            "{}{}",
            req.prompt.trim_end(),
            prompts::workflow_find_repo(&req.key, &pkey, &pname, &wanted, sh.config().git.attribution)
        );
        let target = TurnTarget::Start {
            project_id: no_project,
            title,
            harness: req.implement.clone(),
            worktree_base: String::new(),
            branch: String::new(),
        };
        (run, target, prompt)
    };
    let mut run = run;
    run.board = board.clone();
    sh.insert_run(run);
    spawn_turn(
        sh.clone(),
        req.key.clone(),
        Agent::Implement,
        target,
        prompt,
    );

    let sh2 = sh.clone();
    let key = req.key.clone();
    let b = sh.board(&board);
    let lane = req.lane.clone().filter(|l| b.lane(l).is_some()).unwrap_or_else(|| b.agent_lane());
    tauri::async_runtime::spawn(async move {
        let from = arrive(&sh2, &key, &lane).await;
        after_steps(&sh2, &board, &key, &lane, &from);
    });
    Ok(())
}

// ---------------------------------------------------------------- turns

fn spawn_turn(sh: S, key: String, agent: Agent, target: TurnTarget, message: String) {
    sh.live.lock().unwrap().insert(key.clone());
    let pending = Pending {
        agent,
        title: match &target {
            TurnTarget::Start { title, .. } => title.clone(),
            TurnTarget::Send { .. } => String::new(),
        },
        started_at: now(),
    };
    sh.update(&key, |r| {
        r.pending = Some(pending.clone());
        r.pending_requests = 0;
        r.no_change = false;
        r.set_phase(if agent == Agent::Qa {
            Phase::Qa
        } else {
            Phase::Implementing
        });
    });

    // A new thread's id is known only when `--wait` returns. Find it sooner
    // by its title so the UI can link to it while the agent works.
    if let TurnTarget::Start {
        project_id, title, ..
    } = &target
    {
        let (sh2, key2, project_id, title) =
            (sh.clone(), key.clone(), project_id.clone(), title.clone());
        let started = chrono::Utc::now() - chrono::Duration::seconds(90);
        tauri::async_runtime::spawn(async move {
            for _ in 0..60 {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let known = sh2
                    .get_run(&key2)
                    .and_then(|r| r.thread(agent).map(|t| !t.id.is_empty()))
                    .unwrap_or(true);
                if known || !sh2.is_live(&key2) {
                    return;
                }
                let Ok(list) = sh2.t3.thread_list(&project_id).await else {
                    continue;
                };
                let found = list.into_iter().find(|t| {
                    t.title == title
                        && chrono::DateTime::parse_from_rfc3339(&t.created_at)
                            .map(|d| d >= started)
                            .unwrap_or(true)
                });
                if let Some(t) = found {
                    let state = sh2.t3.thread_show(&t.id).await.ok();
                    sh2.update(&key2, |r| {
                        let slot = r.thread_mut(agent);
                        if slot.as_ref().map(|x| x.id.is_empty()).unwrap_or(true) {
                            *slot = Some(ThreadRef {
                                id: t.id.clone(),
                                title: t.title.clone(),
                                link: t.link.clone(),
                                branch: state
                                    .as_ref()
                                    .map(|s| s.branch.clone())
                                    .unwrap_or_default(),
                                worktree_path: state
                                    .as_ref()
                                    .map(|s| s.worktree_path.clone())
                                    .unwrap_or_default(),
                            });
                        }
                    });
                    return;
                }
            }
        });
    }

    let base = match agent {
        Agent::Implement => prompts::implement_schema(),
        Agent::Qa => prompts::qa_schema(),
    };
    let schema = if sh.get_run(&key).is_some_and(|r| r.is_remote()) {
        prompts::remote_schema(base)
    } else {
        base
    };
    tauri::async_runtime::spawn(async move {
        let res = sh.t3.run_turn(&target, &message, &schema).await;
        sh.settling.lock().unwrap().insert(key.clone());
        sh.live.lock().unwrap().remove(&key);
        handle_result(&sh, &key, agent, res).await;
        sh.settling.lock().unwrap().remove(&key);
    });
}

async fn handle_result(sh: &S, key: &str, agent: Agent, res: Result<TurnResult>) {
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            sh.update(key, |r| {
                r.pending = None;
                r.fail_retryable();
                r.event("error", "The T3 Code CLI failed").detail = e.to_string();
            });
            return;
        }
    };

    // Learn the thread's id, link, branch and worktree.
    let state = if res.thread_id.is_empty() {
        None
    } else {
        sh.t3.thread_show(&res.thread_id).await.ok()
    };
    let auto = sh.get_run(key).map(|r| r.auto_repo).unwrap_or(false);
    sh.update(key, |r| {
        r.pending = None;
        if let Some(s) = &state {
            r.seen_run_id = s.latest_run_id.clone();
            r.pending_requests = s.pending_requests;
            let slot = r.thread_mut(agent);
            let t = slot.get_or_insert_with(ThreadRef::default);
            t.id = s.id.clone();
            t.title = s.title.clone();
            t.link = s.link.clone();
            // In "find the repository" mode the T3 folder is only scratch;
            // the agent reports the real branch and worktree.
            if !auto {
                if !s.branch.is_empty() {
                    t.branch = s.branch.clone();
                }
                if !s.worktree_path.is_empty() {
                    t.worktree_path = s.worktree_path.clone();
                }
            }
        } else if !res.thread_id.is_empty() {
            r.thread_mut(agent)
                .get_or_insert_with(ThreadRef::default)
                .id = res.thread_id.clone();
        }
    });

    match res.exit_code {
        2 => {
            let q = if res.reply.trim().is_empty() {
                state
                    .as_ref()
                    .map(|s| s.last_assistant.clone())
                    .unwrap_or_default()
            } else {
                res.reply.clone()
            };
            sh.update(key, |r| {
                r.waiting_on = agent;
                r.question = q.clone();
                r.set_phase(Phase::NeedsInput);
                let who = if agent == Agent::Qa {
                    "QA agent"
                } else {
                    "Agent"
                };
                // The same state names as the board (DESIGN.md → State names).
                let text = if r.pending_requests > 0 {
                    "Waits for approval in T3 Code".to_string()
                } else if who == "QA agent" {
                    "QA agent waits for your answer".to_string()
                } else {
                    "Waits for your answer".to_string()
                };
                r.event("question", text).detail = q;
            });
            return;
        }
        0 => {}
        _ => {
            let msg = [res.error.as_str(), res.reply.as_str()]
                .into_iter()
                .find(|s| !s.trim().is_empty())
                .unwrap_or("The agent run failed.")
                .to_string();
            sh.update(key, |r| {
                r.set_phase(Phase::Failed);
                r.event(
                    "error",
                    format!(
                        "{} run failed",
                        if agent == Agent::Qa {
                            "QA"
                        } else {
                            "Implementation"
                        }
                    ),
                )
                .detail = msg;
            });
            return;
        }
    }

    let out = res.output.clone().unwrap_or(Value::Null);
    let remote = sh.get_run(key).is_some_and(|r| r.is_remote());
    if remote {
        if out.is_null() {
            // The coordinator ended its turn before the agent there finished.
            let tries = sh
                .update(key, |r| {
                    r.empty_turns += 1;
                    r.empty_turns
                })
                .unwrap_or(99);
            if tries <= 3 {
                sh.update(key, |r| {
                    r.event("info", "The coordinator stopped early. Prompt Factory asks it for the result");
                });
                let _ = recover(sh, key, agent);
            } else {
                sh.update(key, |r| {
                    r.set_phase(Phase::Failed);
                    r.event("error", "The coordinator gave no result after 3 tries")
                        .detail = res.reply.trim().to_string();
                });
            }
            return;
        }
        let (pid, tid, link) = (
            str_field(&out, "remote_project_id"),
            str_field(&out, "remote_thread_id"),
            str_field(&out, "remote_thread_link"),
        );
        sh.update(key, |r| {
            r.empty_turns = 0;
            if !pid.is_empty() && agent == Agent::Implement {
                r.remote_project_id = pid.clone();
            }
            if !tid.is_empty() {
                let t = r.remote_thread_mut(agent).get_or_insert_with(ThreadRef::default);
                t.id = tid.clone();
                let env = r.environment_id.clone();
                let url = thread_url(&link, &env, &tid);
                if !url.is_empty() {
                    r.remote_thread_mut(agent).as_mut().unwrap().link = url;
                }
            }
        });
        // The thread there links its merge requests; the coordinator copies them.
        let prs: Vec<crate::t3::ThreadPr> = out["remote_merge_requests"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| crate::t3::ThreadPr {
                host: String::new(),
                repository: str_field(p, "repository"),
                number: p["number"].as_u64().unwrap_or(0),
                url: str_field(p, "url"),
                state: str_field(p, "state"),
            })
            .filter(|p| p.number > 0 && !p.repository.is_empty() && !p.url.is_empty())
            .collect();
        if !prs.is_empty() {
            adopt_thread_mrs(sh, key, prs).await;
        }
    }
    match agent {
        Agent::Implement => on_impl_result(sh, key, &out, &res.reply).await,
        Agent::Qa => on_qa_result(sh, key, &out, &res.reply).await,
    }
}

/// T3 Code's hosted app. Its thread links open the thread in the desktop app
/// or in a browser, so they work outside T3 Code.
const HOSTED_APP: &str = "https://app.t3.codes";

/// An openable web link to a T3 thread. Agents give `t3-thread://v2/<env>/<id>`
/// links, often as Markdown (`[title](link)`); only T3 Code's own chat can open
/// those. Turn them into T3's hosted link, the one "Copy thread" copies.
/// A web link stays as it is. Empty when there is not enough to make a link.
pub fn thread_url(link: &str, environment_id: &str, thread_id: &str) -> String {
    let link = link.trim();
    // `[title](href)` or `<href>`: take the href.
    let href = if let Some(open) = link.rfind("](") {
        link[open + 2..].trim_end_matches(')').trim_start_matches('<').trim_end_matches('>')
    } else {
        link.trim_start_matches('<').trim_end_matches('>')
    };
    if href.starts_with("https://") || href.starts_with("http://") {
        return href.to_string();
    }
    let (env, id) = if let Some(path) = href.strip_prefix("t3-thread://v2/") {
        match path.split_once('/') {
            Some((e, i)) => (e.to_string(), i.to_string()),
            None => (String::new(), String::new()),
        }
    } else if let Some(id) = href.strip_prefix("t3-thread://v1/") {
        (environment_id.to_string(), id.to_string())
    } else {
        (environment_id.to_string(), thread_id.to_string())
    };
    if env.is_empty() || id.is_empty() {
        return String::new();
    }
    let seg = |s: &str| uri_component(&percent_decode(s));
    format!("{HOSTED_APP}/threads/{}/{}", seg(&env), seg(&id))
}

/// The T3 Code desktop link for a hosted thread link: `t3code://threads/<env>/<id>`.
/// The system gives this scheme to the T3 Code app, so the thread opens there,
/// not in a browser. None for any other link.
pub fn thread_app_link(url: &str) -> Option<String> {
    let rest = url.strip_prefix(HOSTED_APP)?.strip_prefix("/threads/")?;
    let (env, id) = rest.trim_end_matches('/').split_once('/')?;
    let ok = |s: &str| !s.is_empty() && !s.contains(['/', '?', '#']);
    (ok(env) && ok(id)).then(|| format!("t3code://threads/{env}/{id}"))
}

/// JavaScript's `encodeURIComponent`, which T3 uses for link segments.
pub fn uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn str_field(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().trim().to_string()
}

async fn on_impl_result(sh: &S, key: &str, out: &Value, reply: &str) {
    let result = str_field(out, "result");
    let summary = str_field(out, "summary");
    let question = str_field(out, "question");
    let (repo, worktree, branch, base) = (
        str_field(out, "repository"),
        str_field(out, "worktree"),
        str_field(out, "branch"),
        str_field(out, "base_branch"),
    );
    sh.update(key, |r| {
        if !repo.is_empty() && (r.auto_repo || r.project_root.is_empty()) {
            if r.project_root != repo {
                let name = std::path::Path::new(&repo)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                r.event("info", format!("The agent chose the repository {name}"))
                    .detail = repo.clone();
                r.project_title = name;
            }
            r.project_root = repo.clone();
        }
        if r.auto_repo {
            let t = r.impl_thread.get_or_insert_with(ThreadRef::default);
            if !worktree.is_empty() {
                t.worktree_path = worktree.clone();
            }
            if !branch.is_empty() {
                t.branch = branch.clone();
                r.branch = branch.clone();
            }
            if !base.is_empty() {
                r.base_branch = base.clone();
            }
        }
        // The developer's reply to each finding of the last round.
        let mut disputed = 0;
        for item in out["replies"].as_array().into_iter().flatten() {
            let n = item["finding"].as_u64().unwrap_or(0) as usize;
            let Some(f) = n.checked_sub(1).and_then(|i| r.finding_info.get_mut(i)) else { continue };
            let reason = item["reason"].as_str().unwrap_or_default().trim();
            f.reply = if item["status"].as_str() == Some("wont_fix") {
                disputed += 1;
                format!("won't fix: {}", if reason.is_empty() { "no reason given" } else { reason })
            } else {
                "fixed".into()
            };
        }
        if disputed > 0 {
            let items: Vec<String> = r
                .finding_info
                .iter()
                .filter(|f| f.reply.starts_with("won't fix"))
                .map(|f| format!("{} → {}", f.text, f.reply))
                .collect();
            let e = r.event("info", format!("The developer disputes {disputed} finding{}", if disputed == 1 { "" } else { "s" }));
            e.items = items;
        }
    });
    // Nothing to commit: no QA, no merge request. Only for the first work
    // on the ticket; in a fix round the branch already has commits.
    let first_work = sh
        .get_run(key)
        .is_some_and(|r| r.round == 1 && r.fixing.is_empty() && r.mr.is_none());
    if result == "no_change" && first_work {
        sh.update(key, |r| {
            r.impl_summary = summary.clone();
            r.waiting_on = Agent::Implement;
            r.question = summary.clone();
            r.no_change = true;
            r.set_phase(Phase::NeedsInput);
            r.event("question", "No code change needed").detail = summary.clone();
        });
        return;
    }
    if result != "done" && result != "no_change" {
        let q = if !question.is_empty() {
            question
        } else if !summary.is_empty() {
            summary
        } else {
            reply.trim().to_string()
        };
        sh.update(key, |r| {
            r.waiting_on = Agent::Implement;
            r.question = q.clone();
            r.set_phase(Phase::NeedsInput);
            r.event("question", "Waits for your answer").detail = q;
        });
        return;
    }
    // A fix of the merge request: back to where the run was, with no QA.
    if let Some(run) = sh.get_run(key).filter(|r| !r.fixing.is_empty()) {
        let text = if run.fixing == "conflicts" {
            "The agent fixed the merge conflicts"
        } else {
            "The agent fixed the pipeline"
        };
        sh.update(key, |r| {
            r.fixing.clear();
            let back = r.fix_from.take().unwrap_or(Phase::Passed);
            r.set_phase(back);
            r.event("done", text).detail = summary.clone();
        });
        if let (Ok(gl), Some(mr)) = (sh.gitlab(), ticket_mr(sh, key))
            && let Ok(new) = gl.refresh(&mr).await
        {
            store_mr(sh, key, new);
        }
        return;
    }
    let board = sh.board_of(key);
    let b = sh.board(&board);
    // The pipeline's next lane (by place: from the lane where the card is).
    // A lane that starts QA needs QA on for this run.
    let here = ticket_lane(sh, &board, key);
    let next = b.target(&b.automation.after_agent, &here).and_then(|id| b.lane(&id).cloned());
    let starts_qa = next.as_ref().is_some_and(|l| lane_starts(&b, &l.id, &here, step::START_QA));
    let go = sh
        .update(key, |r| {
            r.impl_summary = summary.clone();
            r.question.clear();
            r.event("done", "Implementation finished").detail = summary.clone();
            let qa = starts_qa;
            let go = next.is_some() && (!qa || r.qa_enabled);
            if !(go && qa) {
                r.set_phase(Phase::ImplDone);
            }
            go
        })
        .unwrap_or(false);
    // A draft merge request as soon as the work exists, when the start dialog
    // asked for one. Later rounds push to it (see `findings_message`).
    if let Some(r) = sh.get_run(key)
        && r.mr_early
        && r.mr.is_none()
        && r.round == 1
    {
        request_mr(sh, key).await;
    }
    let Some(lane) = next.filter(|_| go) else { return };
    if starts_qa {
        if let Err(e) = start_qa_in(sh, key, &lane.id).await {
            sh.update(key, |r| {
                r.fail_retryable();
                r.event("error", "Could not start the QA agent").detail = e.to_string();
            });
        }
    } else {
        let from = arrive(sh, key, &lane.id).await;
        after_steps(sh, &board, key, &lane.id, &from);
    }
}

/// Starts QA in the lane that starts QA on the run's board.
pub async fn start_qa(sh: &S, key: &str) -> Result<()> {
    let lane = sh.board(&sh.board_of(key)).qa_lane();
    start_qa_in(sh, key, &lane).await
}

async fn start_qa_in(sh: &S, key: &str, lane: &str) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    let (ticket, comments) = ticket_and_comments(sh, key).await?;
    let impl_thread = run.impl_thread.clone().unwrap_or_default();
    let impl_branch = if impl_thread.branch.is_empty() {
        run.branch.clone()
    } else {
        impl_thread.branch.clone()
    };
    if run.is_remote() && run.remote_project_id.is_empty() {
        bail!(
            "The coordinator did not report the project on {}, so QA cannot start. Ask the agent for its result.",
            run.environment_label
        );
    }
    if run.auto_repo && !run.is_remote() && run.project_root.is_empty() {
        bail!(
            "The implementation agent did not report its repository, so QA cannot start. Ask the agent for its result."
        );
    }
    let base_branch = if run.base_branch.is_empty() {
        "the default branch".to_string()
    } else {
        run.base_branch.clone()
    };
    // Runs from before findings had proof: only the texts.
    let previous: Vec<prompts::Finding> = if run.finding_info.is_empty() {
        run.findings.iter().map(|t| prompts::Finding { text: t.clone(), ..Default::default() }).collect()
    } else {
        run.finding_info.clone()
    };
    let ctx = prompts::QaContext {
        ticket: &ticket,
        comments: &comments,
        impl_branch: &impl_branch,
        base_branch: &base_branch,
        impl_worktree: &impl_thread.worktree_path,
        impl_summary: &run.impl_summary,
        round: run.round,
        previous_findings: &previous,
        last_reviewed: &run.qa_commit,
        // Remote QA gets a T3 worktree from the branch, like a pinned project.
        own_worktree_from: if run.auto_repo && !run.is_remote() {
            &run.project_root
        } else {
            ""
        },
    };
    let qa_message = prompts::qa_prompt(&ctx, &sh.config().prompts.qa);
    let stamp = chrono::Utc::now().format("%H%M%S");
    let qa_branch = format!("{impl_branch}-qa{}-{stamp}", run.round);
    let title = format!("{key} · QA round {} · {}", run.round, ticket.summary);
    let (prompt, local_title) = if run.is_remote() {
        (
            prompts::remote_qa(
                &prompts::Remote {
                    env_id: &run.environment_id,
                    env_label: &run.environment_label,
                    key,
                    title: &title,
                    harness: &run.qa,
                },
                &run.remote_project_id,
                &impl_branch,
                &qa_branch,
                &qa_message,
            ),
            format!("{title} · via {}", run.environment_label),
        )
    } else {
        (qa_message, title.clone())
    };

    let qa_label = sh.t3.harness_label(&run.qa, &run.environment_id);
    sh.update(key, |r| {
        r.qa_thread = None;
        r.remote_qa_thread = None;
        r.empty_turns = 0;
        r.set_phase(Phase::Qa);
        r.event(
            "qa",
            format!("QA agent started · {qa_label} · round {}", r.round),
        );
    });
    let (worktree_base, branch) = if run.auto_repo {
        (String::new(), String::new())
    } else {
        (impl_branch, qa_branch)
    };
    let target = TurnTarget::Start {
        project_id: run.project_id.clone(),
        title: local_title,
        // Remote: the QA harness goes to the coordinator's modelSelection.
        harness: if run.is_remote() {
            coordinator_of(sh, &run)
        } else {
            run.qa.clone()
        },
        worktree_base,
        branch,
    };
    spawn_turn(sh.clone(), key.to_string(), Agent::Qa, target, prompt);
    let from = arrive(sh, key, lane).await;
    after_steps(sh, &run.board, key, lane, &from);
    Ok(())
}

async fn on_qa_result(sh: &S, key: &str, out: &Value, reply: &str) {
    let verdict = str_field(out, "verdict");
    let summary = {
        let s = str_field(out, "summary");
        if s.is_empty() {
            reply.trim().to_string()
        } else {
            s
        }
    };
    let commit = str_field(out, "reviewed_commit");
    let found: Vec<prompts::Finding> = out["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(prompts::Finding::from_json)
        .collect();
    let board = sh.board_of(key);
    let b = sh.board(&board);
    let Some(run) = sh.get_run(key) else { return };
    if !commit.is_empty() {
        sh.update(key, |r| r.qa_commit = commit.clone());
    }

    // Prompt Factory decides the verdict: only blockers send the work back.
    let (mut blockers, minors): (Vec<_>, Vec<_>) = found.into_iter().partition(|f| f.is_blocker());
    // The findings that the user dismissed stay on the run until it ends.
    let mut notes: Vec<String> = run
        .notes
        .iter()
        .filter(|n| n.starts_with("You dismissed:"))
        .cloned()
        .chain(minors.iter().map(|f| format!("Minor: {}", f.text)))
        .collect();
    if blockers.is_empty() && minors.is_empty() && verdict != "pass" && verdict != "fail" {
        blockers.push(prompts::Finding {
            text: format!("The QA agent gave no verdict. Its reply: {}", reply.trim()),
            severity: "blocker".into(),
            ..Default::default()
        });
    }
    // The user's decision wins: a repeat of a finding that the user
    // dismissed does not go back.
    let (again, rest): (Vec<_>, Vec<_>) = blockers.into_iter().partition(|f| {
        f.repeat_of > 0
            && run
                .finding_info
                .get(f.repeat_of as usize - 1)
                .is_some_and(|p| !p.dismissed.is_empty())
    });
    blockers = rest;
    if !again.is_empty() {
        let items: Vec<String> = again.iter().map(|f| format!("Dismissed by you before: {}", f.text)).collect();
        sh.update(key, |r| {
            let e = r.event(
                "info",
                format!("QA repeated {} finding{} that you dismissed. They do not go back.", again.len(), if again.len() == 1 { "" } else { "s" }),
            );
            e.items = items;
        });
    }
    if !blockers.is_empty()
        && b.automation.review_findings
        && let Some(decisions) = review_findings(sh, key, &run, &summary, &blockers).await
    {
        let mut keep = Vec::new();
        let (mut noted, mut dropped) = (Vec::new(), Vec::new());
        for (i, f) in blockers.into_iter().enumerate() {
            match decisions.get(&(i + 1)) {
                Some((d, why)) if d == "note" => noted.push(format!("{} (reviewer: {why})", f.text)),
                Some((d, why)) if d == "drop" => dropped.push(format!("{} (reviewer: {why})", f.text)),
                _ => keep.push(f),
            }
        }
        sh.update(key, |r| {
            let e = r.event(
                "info",
                format!("Reviewer: {} go back, {} kept as notes, {} dropped", keep.len(), noted.len(), dropped.len()),
            );
            e.items = noted.iter().map(|n| format!("Note: {n}")).chain(dropped.iter().map(|d| format!("Dropped: {d}"))).collect();
        });
        notes.extend(noted.into_iter().map(|n| format!("Note: {n}")));
        notes.extend(dropped.into_iter().map(|d| format!("Dropped: {d}")));
        blockers = keep;
    }

    if blockers.is_empty() {
        finish_pass(sh, key, &summary, notes, false).await;
        return;
    }

    let round = run.round;
    let here = ticket_lane(sh, &board, key);
    let fail_lane = b.target(&b.automation.after_fail, &here).and_then(|id| b.lane(&id).cloned());
    let sends_back = fail_lane
        .as_ref()
        .is_some_and(|l| lane_starts(&b, &l.id, &here, step::START_AGENT));
    // Stop rules: QA brings back a finding the developer disputed with no
    // change (deadlock), or finds mostly new things instead of checking the
    // last ones (drift). Both need a person.
    let disputed_again: Vec<&prompts::Finding> = blockers
        .iter()
        .filter(|f| {
            f.repeat_of > 0
                && run
                    .finding_info
                    .get(f.repeat_of as usize - 1)
                    .is_some_and(|p| p.reply.starts_with("won't fix"))
        })
        .collect();
    let new = blockers.iter().filter(|f| f.repeat_of == 0).count();
    let drift = round > 1 && new >= 2 && new * 2 > blockers.len();
    let deadlock = !disputed_again.is_empty();
    let can_retry = sends_back && round < b.automation.max_rounds && !drift && !deadlock;
    let texts: Vec<String> = blockers.iter().map(|f| f.text.clone()).collect();
    let n = texts.len();
    sh.update(key, |r| {
        r.qa_summary = summary.clone();
        r.findings = texts.clone();
        r.finding_info = blockers.clone();
        r.notes = notes.clone();
        let e = r.event("fail", format!("QA failed · {n} finding{}", if n == 1 { "" } else { "s" }));
        e.detail = summary.clone();
        e.items = texts.clone();
        if !notes.is_empty() {
            let e = r.event("info", format!("{} note{} that do not go back", notes.len(), if notes.len() == 1 { "" } else { "s" }));
            e.items = notes.clone();
        }
        if !can_retry {
            r.set_phase(Phase::NeedsYou);
            r.question = if deadlock {
                "QA repeats a finding that the developer will not fix. Read both sides, then send the findings back, or mark the ticket done.".into()
            } else if drift {
                format!("In round {round}, QA found {new} new problems instead of checking the last ones. Send them back only if the ticket needs them, or mark the ticket done.")
            } else if sends_back {
                format!("QA failed {round} time(s). Read the findings, then send them back, start QA again, or mark the ticket done.")
            } else {
                "QA failed. Read the findings, then send them back, or mark the ticket done.".into()
            };
        }
    });
    match fail_lane {
        Some(l) if can_retry => send_back_in(sh, key, &l.id).await,
        // A lane that does not start the agent (for example "Needs rework").
        Some(l) if !sends_back => {
            let from = arrive(sh, key, &l.id).await;
            after_steps(sh, &board, key, &l.id, &from);
        }
        _ if !can_retry => crate::autopilot::after_qa_stop(sh, key, round).await,
        _ => {}
    }
}

/// The finding reviewer: a short turn of a small model in "No project", with
/// the ticket and the findings only. Returns the decision and reason for each
/// finding number, or None when the turn fails (then every finding goes back).
async fn review_findings(
    sh: &S,
    key: &str,
    run: &Run,
    summary: &str,
    blockers: &[prompts::Finding],
) -> Option<BTreeMap<usize, (String, String)>> {
    let cfg = sh.config();
    let ticket = match sh.ticket(key) {
        Some(t) => t,
        None => sh.jira().ok()?.issue(key).await.ok()?,
    };
    let fail = |why: String| {
        sh.update(key, |r| {
            r.event("error", "The finding reviewer failed, so every finding goes back").detail = why;
        });
        None
    };
    let project_id = match sh.t3.no_project_id() {
        Ok(id) => id,
        Err(e) => return fail(e.to_string()),
    };
    let label = sh.t3.harness_label(&cfg.agents.reviewer, "");
    sh.update(key, |r| {
        r.event("info", format!("The reviewer checks {} finding{} · {label}", blockers.len(), if blockers.len() == 1 { "" } else { "s" }));
    });
    let target = TurnTarget::Start {
        project_id,
        title: format!("{key} · check QA findings · round {}", run.round),
        harness: cfg.agents.reviewer.clone(),
        worktree_base: String::new(),
        branch: String::new(),
    };
    let msg = prompts::review_message(&ticket, run.round, summary, blockers, &run.finding_info);
    sh.live.lock().unwrap().insert(key.to_string());
    let res = sh.t3.run_turn(&target, &msg, &prompts::review_schema()).await;
    sh.live.lock().unwrap().remove(key);
    let res = match res {
        Ok(r) => r,
        Err(e) => return fail(e.to_string()),
    };
    let Some(out) = res.output else {
        return fail([res.error.trim(), res.reply.trim()].into_iter().find(|s| !s.is_empty()).unwrap_or("no answer").to_string());
    };
    let map: BTreeMap<usize, (String, String)> = out["decisions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let n = d["finding"].as_u64()? as usize;
            let decision = d["decision"].as_str()?.to_string();
            Some((n, (decision, d["reason"].as_str().unwrap_or_default().trim().to_string())))
        })
        .collect();
    if map.is_empty() {
        return fail("The reviewer returned no decisions.".into());
    }
    Some(map)
}

/// The end of the QA rounds: QA passed, or the user said the ticket is done.
/// The run passes, a draft merge request becomes ready, and the ticket goes
/// to the lane after a pass (Done when that is "stay" and the user decided).
async fn finish_pass(sh: &S, key: &str, summary: &str, notes: Vec<String>, by_user: bool) {
    let cfg = sh.config();
    let Some(run) = sh.get_run(key) else { return };
    sh.update(key, |r| {
        if !by_user {
            r.qa_summary = summary.to_string();
        }
        r.findings.clear();
        r.finding_info.clear();
        r.notes = notes.clone();
        r.question.clear();
        r.set_phase(Phase::Passed);
        let e = if by_user && r.no_change {
            r.event("pass", "Marked done by you: no code change needed")
        } else if by_user {
            r.event("pass", format!("Marked done by you after {} QA round{}", r.round, if r.round == 1 { "" } else { "s" }))
        } else {
            r.event("pass", format!("QA passed · round {}", r.round))
        };
        e.detail = if by_user { String::new() } else { summary.to_string() };
        e.items = notes.clone();
    });
    mark_mr_ready(sh, key).await;
    let b = sh.board(&run.board);
    let here = ticket_lane(sh, &b.id, key);
    let target = match b.automation.after_pass.as_str() {
        // A board with no QA step: "after a pass" is not a place of its own.
        _ if by_user && b.qa_lane().is_empty() => b.done_lane(),
        "" if by_user => b.done_lane(),
        // "Stay in its lane": the ticket stays in the QA status, for a QA team.
        "" => here.clone(),
        // The next lane of the last lane: the card stays.
        to => b.target(to, &here).unwrap_or_else(|| here.clone()),
    };
    let Some(lane) = b.lane(&target).cloned() else { return };
    // A card held in its lane (Jira refused the move to the lane before)
    // tries the move again.
    let from = if lane.id == here && sh.hold(&b.id, key).is_none() {
        here
    } else {
        arrive(sh, key, &lane.id).await
    };
    if sh.jira().is_ok() || sh.is_local(key) {
        let impl_link = run.impl_thread.as_ref().map(|t| t.link.clone()).unwrap_or_default();
        let branch = run
            .impl_thread
            .as_ref()
            .map(|t| t.branch.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or(run.branch.clone());
        let text = if by_user && run.no_change {
            prompts::jira_no_change_comment(cfg.git.attribution, &run.impl_summary, &impl_link)
        } else if by_user {
            prompts::jira_done_comment(cfg.git.attribution, run.round, &branch, &notes, &impl_link)
        } else {
            let qa_link = sh.get_run(key).and_then(|r| r.qa_thread.map(|t| t.link)).unwrap_or_default();
            prompts::jira_pass_comment(cfg.git.attribution, run.round, &branch, summary, &impl_link, &qa_link)
        };
        if let Err(e) = add_note(sh, key, &text).await {
            sh.update(key, |r| {
                r.event("error", "Could not add the Jira comment").detail = e.to_string();
            });
        }
    }
    after_steps(sh, &b.id, key, &lane.id, &from);
}

/// The user says the ticket is done: no more QA rounds. Open findings stay
/// on the run as notes.
pub async fn mark_done(sh: &S, key: &str) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    if sh.is_live(key) {
        bail!("An agent is at work on {key}. Wait until it stops, then mark the ticket done.");
    }
    let mut notes = run.notes.clone();
    notes.extend(run_findings(&run).iter().map(|f| {
        if f.dismissed.is_empty() {
            format!("Open finding: {}", f.text)
        } else {
            dismissed_note(f)
        }
    }));
    finish_pass(sh, key, &run.qa_summary, notes, true).await;
    Ok(())
}

/// A draft merge request (opened before QA) becomes ready for review.
async fn mark_mr_ready(sh: &S, key: &str) {
    let Some(mr) = sh.get_run(key).and_then(|r| r.mr).filter(|m| m.state == "opened" && m.draft) else {
        return;
    };
    let Ok(gl) = sh.gitlab() else { return };
    match gl.mark_ready(&mr).await {
        Ok(m) => sh.update(key, |r| {
            r.event("pr", format!("Merge request !{} is ready for review", m.iid)).detail = m.web_url.clone();
            r.mr = Some(m);
        }),
        Err(e) => sh.update(key, |r| {
            r.event("error", "Could not mark the merge request ready").detail = e.to_string();
        }),
    };
}

/// The run's open findings with their proof. Older runs keep only the texts.
fn run_findings(run: &Run) -> Vec<prompts::Finding> {
    if run.finding_info.is_empty() {
        run.findings
            .iter()
            .map(|t| prompts::Finding { text: t.clone(), severity: "blocker".into(), ..Default::default() })
            .collect()
    } else {
        run.finding_info.clone()
    }
}

fn dismissed_note(f: &prompts::Finding) -> String {
    format!("You dismissed: {} (your reason: {})", f.text, f.dismissed)
}

/// The user dismisses a finding (with a reason) or takes the dismissal back
/// (`reason` is None). A dismissed finding does not go back to the developer,
/// and QA must not report it again.
pub fn dismiss_finding(sh: &S, key: &str, index: usize, reason: Option<String>) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    if run.phase != Phase::NeedsYou {
        bail!("You can dismiss a finding only when QA failed and the ticket waits for you.");
    }
    let mut list = run_findings(&run);
    let f = list
        .get_mut(index)
        .ok_or_else(|| anyhow!("{key} has no finding {}.", index + 1))?;
    f.dismissed = match reason {
        None => String::new(),
        Some(r) if r.trim().is_empty() => "no reason given".into(),
        Some(r) => r.trim().to_string(),
    };
    sh.update(key, |r| {
        r.findings = list.iter().map(|f| f.text.clone()).collect();
        r.finding_info = list;
    });
    Ok(())
}

/// Sends the QA findings to the implementation thread for a new round.
pub async fn send_back(sh: &S, key: &str) {
    let lane = sh.board(&sh.board_of(key)).agent_lane();
    send_back_in(sh, key, &lane).await
}

async fn send_back_in(sh: &S, key: &str, lane: &str) {
    let Some(run) = sh.get_run(key) else { return };
    let Some(thread) = run.impl_thread.clone().filter(|t| !t.id.is_empty()) else {
        sh.update(key, |r| {
            r.set_phase(Phase::Failed);
            r.event(
                "error",
                "The implementation thread is unknown, so the findings cannot be sent.",
            );
        });
        return;
    };
    let next = run.round + 1;
    let branch = if thread.branch.is_empty() {
        run.branch.clone()
    } else {
        thread.branch.clone()
    };
    // The findings that the user dismissed stay out. They go last, so that
    // the developer's numbers (1..n of the kept ones) match the run's list.
    let (findings, dismissed): (Vec<_>, Vec<_>) = run_findings(&run).into_iter().partition(|f| f.dismissed.is_empty());
    // With a merge request open, the fixes go to it.
    let push = run.mr_early || run.mr.as_ref().is_some_and(|m| m.state == "opened");
    let msg = prompts::findings_message(key, run.round, &branch, &findings, &run.qa_summary, push);
    sh.update(key, |r| {
        r.round = next;
        r.question.clear();
        r.notes.extend(dismissed.iter().map(dismissed_note));
        r.finding_info = findings.iter().chain(dismissed.iter()).cloned().collect();
        r.findings = r.finding_info.iter().map(|f| f.text.clone()).collect();
        let e = r.event(
            "start",
            format!("Findings sent to the implementation agent · round {next}"),
        );
        if !dismissed.is_empty() {
            e.detail = format!(
                "{} sent, {} dismissed by you",
                findings.len(),
                dismissed.len()
            );
            e.items = dismissed.iter().map(dismissed_note).collect();
        }
    });
    spawn_turn(
        sh.clone(),
        key.to_string(),
        Agent::Implement,
        TurnTarget::Send {
            thread_id: thread.id,
        },
        msg,
    );
    let from = arrive(sh, key, lane).await;
    after_steps(sh, &run.board, key, lane, &from);
}

// ---------------------------------------------------------------- merge requests

/// Opens a merge request for the run's branch. With GitLab connected, the
/// agent pushes and Prompt Factory opens it; else the agent opens it. Errors go on the run.
async fn request_mr(sh: &S, key: &str) {
    let Some(run) = sh.get_run(key) else { return };
    if sh.gitlab.lock().unwrap().is_some() {
        if let Err(e) = open_mr(sh, key).await {
            sh.update(key, |r| {
                r.mr_step = "error".into();
                r.mr_error = e.to_string();
                r.event("error", "Could not open the merge request").detail = e.to_string();
            });
        }
    } else if let Some(t) = run.impl_thread.as_ref().filter(|t| !t.id.is_empty()) {
        let res = sh.t3.send_no_wait(&t.id, &prompts::pr_message(key)).await;
        sh.update(key, |r| match res {
            Ok(()) => {
                r.event(
                    "info",
                    "Asked the implementation agent to open a pull request",
                );
            }
            Err(e) => {
                r.event("error", "Could not ask for a pull request").detail = e.to_string();
            }
        });
    }
}

/// Asks the implementation agent to push its branch, then opens a merge
/// request in GitLab and links it in Jira. Errors after the start are
/// recorded on the run.
pub async fn open_mr(sh: &S, key: &str) -> Result<()> {
    let gl = sh.gitlab()?;
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    if run.mr.as_ref().is_some_and(|m| m.state == "opened") {
        // Opened before QA: after a pass it becomes ready; else nothing to do.
        if run.phase == Phase::Passed {
            mark_mr_ready(sh, key).await;
        } else {
            sh.update(key, |r| {
                r.event("info", "The merge request is already open");
            });
        }
        return Ok(());
    }
    let thread = run
        .impl_thread
        .clone()
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The implementation thread is unknown."))?;
    let branch = if thread.branch.is_empty() {
        run.branch.clone()
    } else {
        thread.branch.clone()
    };
    sh.live.lock().unwrap().insert(key.to_string());
    sh.update(key, |r| {
        r.mr_step = "pushing".into();
        r.mr_error.clear();
        r.event("info", "Asked the agent to push the branch");
    });
    let res = sh
        .t3
        .run_turn(
            &TurnTarget::Send {
                thread_id: thread.id.clone(),
            },
            &prompts::push_message(
                key,
                &branch,
                if thread.worktree_path.is_empty() {
                    &run.project_root
                } else {
                    &thread.worktree_path
                },
                run.is_remote(),
                if sh.board(&run.board).qa_lane().is_empty() { None } else { Some(run.phase == Phase::Passed) },
            ),
            &prompts::push_schema(),
        )
        .await;
    sh.live.lock().unwrap().remove(key);

    let made = async {
        let res = res?;
        match res.exit_code {
            0 => {}
            2 => bail!("The agent asks a question in T3 Code instead of pushing. Answer it there, then try again."),
            _ => bail!("The push turn failed. {}", res.error.trim()),
        }
        let out = res.output.unwrap_or(Value::Null);
        if str_field(&out, "result") != "pushed" {
            let why = [str_field(&out, "detail"), res.reply.trim().to_string()]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_else(|| "no reason given".into());
            bail!("The agent could not push the branch: {why}");
        }
        let remote_url = str_field(&out, "remote_url");
        let pushed = match str_field(&out, "branch") {
            b if b.is_empty() => branch.clone(),
            b => b,
        };
        let path = crate::gitlab::project_path(&remote_url, gl.base()).ok_or_else(|| {
            anyhow!(
                "The repository's remote ({remote_url}) is not on {}. Prompt Factory opens merge requests only there.",
                gl.base()
            )
        })?;
        let project = gl.project(&path).await?;
        let target = match run.base_branch.trim() {
            "" => project.default_branch.clone(),
            b => b
                .strip_prefix("origin/")
                .unwrap_or(b)
                .to_string(),
        };
        if let Some(mr) = gl.find_open_mr(&project, &pushed).await? {
            return Ok((gl.refresh(&mr).await.unwrap_or(mr), false));
        }
        // Only a sure "no commits" stops it: a failed compare does not.
        if gl.commits_ahead(&project, &target, &pushed).await.ok() == Some(0) {
            bail!("The branch {pushed} has no commits that are not on {target}, so Prompt Factory did not open a merge request.");
        }
        let ticket = sh.ticket(key);
        let summary = ticket.as_ref().map(|t| t.summary.clone()).unwrap_or(run.summary.clone());
        let url = ticket.as_ref().map(|t| t.url.clone()).unwrap_or_default();
        let mut desc = format!("Jira: [{key}]({url})\n\n");
        if !run.impl_summary.trim().is_empty() {
            desc.push_str(&format!("{}\n\n", run.impl_summary.trim()));
        }
        let qa_summary = sh.get_run(key).map(|r| r.qa_summary).unwrap_or_default();
        if !qa_summary.trim().is_empty() {
            desc.push_str(&format!("**QA (round {}):** {}\n\n", run.round, qa_summary.trim()));
        }
        if sh.config().git.attribution {
            desc.push_str("_Opened by Prompt Factory._");
        }
        let desc = desc.trim_end();
        // Before QA passes, a draft: it becomes ready after the pass. A board
        // with no QA step has no pass to wait for.
        let draft = sh.get_run(key).is_some_and(|r| r.phase != Phase::Passed && !sh.board(&r.board).qa_lane().is_empty());
        let title = format!("{}{key}: {summary}", if draft { "Draft: " } else { "" });
        let mr = gl.create_mr(&project, &pushed, &target, &title, desc).await?;
        Ok((gl.refresh(&mr).await.unwrap_or(mr), true))
    }
    .await;

    match made {
        Ok((mr, created)) => {
            sh.update(key, |r| {
                r.mr = Some(mr.clone());
                r.mr_step.clear();
                r.event(
                    "pr",
                    format!(
                        "Merge request !{} {}",
                        mr.iid,
                        if created { "opened" } else { "found" }
                    ),
                )
                .detail = mr.web_url.clone();
            });
            if created && (sh.jira().is_ok() || sh.is_local(key)) {
                let credit = if sh.config().git.attribution { " (Prompt Factory)" } else { "" };
                let text = format!("Merge request{credit}: {}", mr.web_url);
                if let Err(e) = add_note(sh, key, &text).await {
                    sh.update(key, |r| {
                        r.event("error", "Could not add the MR link to Jira").detail = e.to_string();
                    });
                }
            }
        }
        Err(e) => {
            sh.update(key, |r| {
                r.mr_step = "error".into();
                r.mr_error = e.to_string();
                r.event("error", "Could not open the merge request").detail = e.to_string();
            });
        }
    }
    Ok(())
}

/// Reads the state, pipeline and approvals of the open merge requests.
pub async fn refresh_mrs(sh: &S) {
    let Ok(gl) = sh.gitlab() else { return };
    let open: Vec<(String, MergeRequest)> = sh
        .runs
        .lock()
        .unwrap()
        .values()
        .filter_map(|r| {
            r.mr.clone()
                .filter(|m| m.state == "opened" || m.project_id == 0)
                .map(|m| (r.key.clone(), m))
        })
        .collect();
    let found: Vec<(String, MergeRequest)> = sh
        .found_mrs
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(k, f)| f.mr.clone().filter(|m| m.state == "opened").map(|m| (k.clone(), m)))
        .collect();
    for (key, old) in found {
        if let Ok(new) = gl.refresh(&old).await
            && new != old
        {
            store_mr(sh, &key, new);
        }
    }
    for (key, old) in open {
        let Ok(new) = gl.refresh(&old).await else {
            continue;
        };
        if new == old {
            continue;
        }
        sh.update(&key, |r| {
            if new.pipeline_status != old.pipeline_status {
                match new.pipeline_status.as_str() {
                    "success" => {
                        r.event("pass", "Pipeline passed").detail = new.pipeline_url.clone();
                    }
                    "failed" => {
                        r.event("fail", "Pipeline failed").detail = new.pipeline_url.clone();
                    }
                    _ => {}
                }
            }
            if new.state != old.state {
                match new.state.as_str() {
                    "merged" => {
                        r.event("pass", format!("Merge request !{} merged", new.iid));
                    }
                    "closed" => {
                        r.event("info", format!("Merge request !{} closed", new.iid));
                    }
                    _ => {}
                }
            }
            r.mr = Some(new.clone());
        });
    }
}

/// The run's MR wins, unless it is closed and search found one that is not.
fn pick_mr<'a>(run: Option<&'a MergeRequest>, found: Option<&'a MergeRequest>) -> Option<&'a MergeRequest> {
    match (run, found) {
        (Some(r), Some(f)) if r.state == "closed" && f.state != "closed" => Some(f),
        (Some(r), _) => Some(r),
        (None, f) => f,
    }
}

/// The ticket's merge request, as the board shows it.
pub(crate) fn ticket_mr(sh: &S, key: &str) -> Option<MergeRequest> {
    let run = sh.get_run(key).and_then(|r| r.mr);
    let found = sh.found_mrs.lock().unwrap().get(key).and_then(|f| f.mr.clone()).or_else(|| crate::sources::card_mr(sh, key));
    pick_mr(run.as_ref(), found.as_ref()).cloned()
}

/// Keeps a newer copy of a ticket's MR where it came from: the run or the search.
fn store_mr(sh: &S, key: &str, mr: MergeRequest) {
    let on_run = sh
        .get_run(key)
        .and_then(|r| r.mr)
        .is_some_and(|m| m.project_id == mr.project_id && m.iid == mr.iid);
    if on_run {
        sh.update(key, |r| r.mr = Some(mr));
    } else {
        sh.found_mrs.lock().unwrap().insert(
            key.to_string(),
            FoundMr { mr: Some(mr), checked: std::time::Instant::now(), searched: true },
        );
        sh.emit();
    }
}

/// The MR that T3 Code links to a thread, as far as T3 Code knows it.
fn mr_from_thread(p: &crate::t3::ThreadPr) -> MergeRequest {
    MergeRequest {
        project_path: p.repository.clone(),
        iid: p.number,
        web_url: p.url.clone(),
        state: match p.state.as_str() {
            "open" | "opened" => "opened".into(),
            "merged" | "closed" => p.state.clone(),
            _ => String::new(),
        },
        can_merge: true,
        ..Default::default()
    }
}

/// Keeps the merge request that T3 Code links to a run's thread on the run:
/// an open one first, else the newest. Only ones on the connected GitLab.
async fn adopt_thread_mrs(sh: &S, key: &str, mut prs: Vec<crate::t3::ThreadPr>) {
    let gl = sh.gitlab().ok();
    prs.retain(|p| gl.as_ref().is_none_or(|g| g.owns(&p.url)));
    let Some(p) = prs
        .iter()
        .rev()
        .find(|p| p.state != "merged" && p.state != "closed")
        .or(prs.last())
    else {
        return;
    };
    let basic = mr_from_thread(p);
    // Keep what the run knows when it is the same MR; refresh_mrs reads it again.
    if sh
        .get_run(key)
        .and_then(|r| r.mr)
        .is_some_and(|m| m.iid == basic.iid && m.project_path == basic.project_path && m.state != "closed")
    {
        return;
    }
    let mr = match &gl {
        Some(g) => g.refresh(&basic).await.unwrap_or(basic),
        None => basic,
    };
    let n = mr.iid;
    let url = mr.web_url.clone();
    sh.update(key, |r| {
        r.mr = Some(mr);
        r.event("pr", format!("Merge request !{n}: linked to the agent's thread in T3 Code")).detail = url;
    });
}

/// Finds the merge request of each ticket on the board.
/// 1. A run's threads: T3 Code links the merge requests that an agent opens
///    to its thread. Prompt Factory keeps the MR on the run.
/// 2. Tickets with no thread: GitLab search for the key.
///
/// Threads are read each time; GitLab search runs at most every 10 minutes
/// per ticket (30 after a find).
pub async fn discover_mrs(sh: &S) {
    let gl = sh.gitlab().ok();
    let mut keys: Vec<String> = sh.tickets.lock().unwrap().iter().map(|t| t.key.clone()).collect();
    // A card from a GitLab source has its MR already (see sources.rs).
    keys.extend(sh.tasks.lock().unwrap().tasks.iter().filter(|t| t.mr.is_none()).map(|t| t.key.clone()));
    let mut changed = false;
    for key in keys {
        let run = sh.get_run(&key);
        if run.as_ref().and_then(|r| r.mr.as_ref()).is_some_and(|m| m.state != "closed") {
            continue;
        }
        let threads: Vec<String> = run
            .iter()
            .flat_map(|r| [r.impl_thread.as_ref(), r.qa_thread.as_ref()])
            .flatten()
            .map(|t| t.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        // Threads are local and cheap to read: every time. GitLab search: seldom.
        let due = !threads.is_empty()
            || sh.found_mrs.lock().unwrap().get(&key).is_none_or(|f| {
                let wait = if f.mr.is_some() { 30 * 60 } else { 10 * 60 };
                f.checked.elapsed() > std::time::Duration::from_secs(wait)
            });
        if !due {
            continue;
        }
        let mut pick: Option<MergeRequest> = None;
        if !threads.is_empty() {
            let mut prs = Vec::new();
            for id in &threads {
                if let Ok(st) = sh.t3.thread_show(id).await {
                    prs.extend(st.pull_requests);
                }
            }
            adopt_thread_mrs(sh, &key, prs).await;
        } else if let Some(g) = &gl {
            // No thread to ask: search GitLab. It cannot be reached (for example, no VPN): try next time.
            let Ok(list) = g.find_mrs_for_key(&key).await else { break };
            pick = list
                .iter()
                .find(|m| m.state == "opened")
                .or_else(|| list.iter().find(|m| m.state == "merged"))
                .cloned();
            if let Some(m) = pick.take() {
                pick = Some(if m.state == "opened" { g.refresh(&m).await.unwrap_or(m) } else { m });
            }
        }
        let searched = !threads.is_empty() || gl.is_some();
        let before = sh.found_mrs.lock().unwrap().insert(
            key.clone(),
            FoundMr { mr: pick.clone(), checked: std::time::Instant::now(), searched },
        );
        changed |= before.as_ref().is_some_and(|f| f.searched) != searched;
        changed |= before.and_then(|f| f.mr) != pick;
    }
    if changed {
        sh.emit();
    }
}

/// Asks the ticket's developer agent to fix its merge request: the failed
/// pipeline (`pipeline`) or the merge conflicts (`conflicts`). One agent turn;
/// QA does not run again after it.
pub async fn fix_mr(sh: &S, key: &str, what: &str) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}, so no agent can fix it."))?;
    if sh.is_live(key) {
        bail!("An agent is at work on {key}. Wait until it stops.");
    }
    if !matches!(run.phase, Phase::Passed | Phase::ImplDone | Phase::NeedsYou) {
        bail!("The work on {key} is not complete. Fix the merge request when the agent is done.");
    }
    let thread = run
        .impl_thread
        .clone()
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The developer agent's thread of {key} is unknown."))?;
    let gl = sh.gitlab()?;
    let old = ticket_mr(sh, key).ok_or_else(|| anyhow!("{key} has no merge request."))?;
    let mr = gl.refresh(&old).await?;
    store_mr(sh, key, mr.clone());
    if mr.state != "opened" {
        bail!("Merge request !{} is {} now.", mr.iid, mr.state);
    }
    let branch = match thread.branch.as_str() {
        "" if !mr.source_branch.is_empty() => mr.source_branch.clone(),
        "" => run.branch.clone(),
        b => b.to_string(),
    };
    let (msg, text, items) = match what {
        "pipeline" => {
            if mr.pipeline_status != "failed" {
                bail!("The pipeline of !{} did not fail.", mr.iid);
            }
            let jobs = gl.failed_jobs(&mr).await.unwrap_or_default();
            let items = jobs.iter().map(|j| format!("{} ({})", j.name, j.stage)).collect();
            (
                prompts::fix_pipeline_message(key, &mr, &branch, &jobs),
                format!("Fixing the pipeline of merge request !{}", mr.iid),
                items,
            )
        }
        "conflicts" => {
            if !mr.has_conflicts {
                bail!("Merge request !{} has no conflicts.", mr.iid);
            }
            (
                prompts::fix_conflicts_message(key, &mr, &branch),
                format!("Fixing the merge conflicts of merge request !{} with {}", mr.iid, mr.target_branch),
                vec![],
            )
        }
        _ => bail!("Unknown fix: {what}."),
    };
    sh.update(key, |r| {
        r.fixing = what.to_string();
        r.fix_from = Some(r.phase);
        r.set_phase(Phase::Implementing);
        let e = r.event("start", text);
        e.detail = mr.web_url.clone();
        e.items = items;
    });
    spawn_turn(sh.clone(), key.to_string(), Agent::Implement, TurnTarget::Send { thread_id: thread.id }, msg);
    Ok(())
}

/// What the user does with a ticket's merge request: `merge`, `auto` (merge
/// when the pipeline passes), `train`, `rebase`, `cancel` (auto-merge) or `ready`.
pub async fn mr_action(sh: &S, key: &str, action: &str) -> Result<()> {
    mr_action_by(sh, key, action, "You").await
}

/// `mr_action` for `who` ("You" or "Autopilot"): the name on the timeline.
pub async fn mr_action_by(sh: &S, key: &str, action: &str, who: &str) -> Result<()> {
    mr_action_at(sh, key, action, who, "").await
}

/// `mr_action_by`, only when the head commit is still `head` (when not
/// empty): Autopilot merges only the commit whose checks it saw.
pub async fn mr_action_at(sh: &S, key: &str, action: &str, who: &str, head: &str) -> Result<()> {
    let gl = sh.gitlab()?;
    let old = ticket_mr(sh, key).ok_or_else(|| anyhow!("{key} has no merge request."))?;
    // Read it again: the merge calls send the head commit that GitLab has now.
    let mr = gl.refresh(&old).await?;
    if mr.state != "opened" {
        store_mr(sh, key, mr.clone());
        bail!("Merge request !{} is {} now.", mr.iid, mr.state);
    }
    if !head.is_empty() && mr.sha != head {
        store_mr(sh, key, mr.clone());
        bail!("Merge request !{} has new commits since the checks. Nothing was merged.", mr.iid);
    }
    let n = mr.iid;
    let target = mr.target_branch.clone();
    let text = match action {
        "merge" => {
            gl.merge(&mr, false).await?;
            String::new()
        }
        "auto" => {
            gl.merge(&mr, true).await?;
            format!("Merge request !{n} merges into {target} when its pipeline passes")
        }
        "train" => {
            let wait = mr.pipeline_status != "success";
            gl.add_to_train(&mr, wait).await?;
            if wait {
                format!("Merge request !{n} goes on the merge train when its pipeline passes")
            } else {
                format!("Merge request !{n} is on the merge train")
            }
        }
        "rebase" => {
            if sh.is_live(key) {
                bail!("An agent is at work on this branch. Rebase after it stops, or its next push fails.");
            }
            gl.rebase(&mr).await?;
            format!("Merge request !{n}: rebased onto {target}")
        }
        "retry" => {
            gl.retry_pipeline(&mr).await?;
            format!("Pipeline of merge request !{n} started again")
        }
        "cancel" => {
            gl.cancel_auto_merge(&mr).await?;
            format!("Auto-merge of merge request !{n} canceled")
        }
        "ready" => {
            gl.mark_ready(&mr).await?;
            format!("Merge request !{n} is ready for review")
        }
        _ => bail!("Unknown merge request action: {action}."),
    };
    let mut new = gl.refresh(&mr).await.unwrap_or(mr.clone());
    if action == "rebase" {
        // GitLab rebases in the background.
        for _ in 0..20 {
            if !new.rebase_in_progress {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            new = gl.refresh(&mr).await.unwrap_or(new);
        }
        if !new.merge_error.is_empty() && new.sha == mr.sha {
            let why = new.merge_error.clone();
            store_mr(sh, key, new);
            bail!("GitLab could not rebase merge request !{n}: {why}");
        }
    }
    let text = if action == "merge" {
        if new.state == "merged" {
            format!("{who} merged merge request !{n} into {target}")
        } else {
            format!("GitLab merges merge request !{n} into {target}")
        }
    } else {
        text
    };
    let url = new.web_url.clone();
    sh.update(key, |r| {
        r.event("pr", text).detail = url;
    });
    store_mr(sh, key, new);
    Ok(())
}

pub async fn answer(sh: &S, key: &str, text: &str) -> Result<()> {
    send_answer(sh, key, text, "You answered", text).await
}

/// Sends an answer to the agent that waits. `what` and `detail` go on the
/// timeline (the user's answer, or the stand-in's).
pub async fn send_answer(sh: &S, key: &str, text: &str, what: &str, detail: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Write a message first.");
    }
    if sh.is_live(key) {
        bail!("The agent is still at work. Wait until it stops, or answer in T3 Code.");
    }
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    let agent = if run.phase == Phase::NeedsInput {
        run.waiting_on
    } else {
        Agent::Implement
    };
    let thread = run
        .thread(agent)
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The agent thread is unknown."))?;
    let thread_id = thread.id.clone();
    sh.update(key, |r| {
        r.question.clear();
        r.event("answer", what).detail = detail.to_string();
    });
    spawn_turn(
        sh.clone(),
        key.to_string(),
        agent,
        TurnTarget::Send { thread_id },
        prompts::answer_message(text),
    );
    Ok(())
}

/// Sends a Jira comment to the implementation agent as more work.
pub async fn forward_comment(sh: &S, key: &str, author: &str, text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("The comment is empty.");
    }
    if sh.is_live(key) {
        bail!("The agent is at work. Send the comment when it stops.");
    }
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}. Start an agent first."))?;
    if run.phase == Phase::NeedsInput && run.waiting_on == Agent::Qa {
        bail!("The QA agent waits for your answer. Answer it first.");
    }
    let thread = run
        .thread(Agent::Implement)
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The agent thread is unknown."))?;
    let thread_id = thread.id.clone();
    let author = if author.trim().is_empty() { "someone" } else { author.trim() };
    sh.update(key, |r| {
        r.question.clear();
        r.event("answer", format!("Sent a Jira comment from {author}")).detail = text.to_string();
    });
    spawn_turn(
        sh.clone(),
        key.to_string(),
        Agent::Implement,
        TurnTarget::Send { thread_id },
        prompts::comment_message(key, author, text),
    );
    Ok(())
}

/// Asks the agent to report its result again (after a restart or a failure).
pub fn recover(sh: &S, key: &str, agent: Agent) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    let thread = run
        .thread(agent)
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The agent thread is unknown."))?;
    let thread_id = thread.id.clone();
    sh.update(key, |r| {
        r.event("info", "Asked the agent for its result");
    });
    spawn_turn(
        sh.clone(),
        key.to_string(),
        agent,
        TurnTarget::Send { thread_id },
        prompts::recovery_message(key, agent == Agent::Qa, run.is_remote()),
    );
    Ok(())
}

pub async fn retry(sh: &S, key: &str) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    match run.phase {
        Phase::NeedsYou => {
            if run_findings(&run).iter().all(|f| !f.dismissed.is_empty()) {
                bail!("You dismissed all findings of {key}. Mark the ticket done, or run QA again.");
            }
            send_back(sh, key).await;
            Ok(())
        }
        Phase::ImplDone | Phase::Passed => start_qa(sh, key).await,
        _ => {
            let agent = if run.qa_thread.as_ref().is_some_and(|t| !t.id.is_empty())
                && run
                    .events
                    .iter()
                    .rev()
                    .find(|e| e.kind == "qa" || e.kind == "start")
                    .map(|e| e.kind == "qa")
                    .unwrap_or(false)
            {
                Agent::Qa
            } else {
                Agent::Implement
            };
            recover(sh, key, agent)
        }
    }
}

// ---------------------------------------------------------------- watcher

/// Checks runs that no CLI process waits for: after an app restart, or when
/// the user answered the agent inside T3 Code.
pub async fn watch_once(sh: &S) {
    let runs: Vec<Run> = sh.runs.lock().unwrap().values().cloned().collect();
    for run in runs {
        if sh.is_live(&run.key) {
            continue;
        }
        let Some(agent) = run.active_agent() else {
            continue;
        };
        let thread_id = run.thread(agent).map(|t| t.id.clone()).unwrap_or_default();
        if thread_id.is_empty() {
            if let Some(p) = &run.pending {
                // The app stopped before it learned the thread id. Find it by title.
                if let Ok(list) = sh.t3.thread_list(&run.project_id).await
                    && let Some(t) = list.into_iter().find(|t| t.title == p.title)
                {
                    sh.update(&run.key, |r| {
                        *r.thread_mut(agent) = Some(ThreadRef {
                            id: t.id,
                            title: t.title,
                            link: t.link,
                            ..Default::default()
                        });
                    });
                    continue;
                }
                let age = chrono::DateTime::parse_from_rfc3339(&p.started_at)
                    .map(|d| chrono::Utc::now().signed_duration_since(d).num_minutes())
                    .unwrap_or(0);
                if age > 10 {
                    sh.update(&run.key, |r| {
                        r.pending = None;
                        r.set_phase(Phase::Failed);
                        r.event("error", "The agent thread was not found in T3 Code.");
                    });
                }
            }
            continue;
        }
        let Ok(state) = sh.t3.thread_show(&thread_id).await else {
            continue;
        };
        apply_thread_state(sh, &run, agent, &state);
        if sh.is_live(&run.key) || sh.is_settling(&run.key) {
            continue;
        }
        let new_run = state.latest_run_id != run.seen_run_id;
        match run.phase {
            Phase::NeedsInput => {
                if state.is_busy() && new_run {
                    sh.update(&run.key, |r| {
                        r.question.clear();
                        r.set_phase(if agent == Agent::Qa {
                            Phase::Qa
                        } else {
                            Phase::Implementing
                        });
                        r.event("answer", "You answered in T3 Code");
                    });
                } else if !state.is_busy()
                    && new_run
                    && state.pending_requests == 0
                    && !state.is_failed()
                {
                    let _ = recover(sh, &run.key, agent);
                }
            }
            Phase::Implementing | Phase::Qa => {
                if state.is_busy() || state.pending_requests > 0 {
                    continue;
                }
                if state.is_failed() {
                    sh.update(&run.key, |r| {
                        r.set_phase(Phase::Failed);
                        r.event(
                            "error",
                            format!("The agent thread ended with status \"{}\"", state.status),
                        );
                    });
                } else {
                    let _ = recover(sh, &run.key, agent);
                }
            }
            _ => {}
        }
    }
}

fn apply_thread_state(sh: &S, run: &Run, agent: Agent, s: &ThreadState) {
    let cur = run.thread(agent).cloned().unwrap_or_default();
    // In "find the repository" mode T3's folder is scratch; keep what the agent reported.
    let s = &if run.auto_repo {
        ThreadState {
            branch: String::new(),
            worktree_path: String::new(),
            ..s.clone()
        }
    } else {
        s.clone()
    };
    let changed = (!s.link.is_empty() && cur.link != s.link)
        || (!s.branch.is_empty() && cur.branch != s.branch)
        || (!s.worktree_path.is_empty() && cur.worktree_path != s.worktree_path)
        || run.pending_requests != s.pending_requests;
    if !changed {
        return;
    }
    sh.update(&run.key, |r| {
        r.pending_requests = s.pending_requests;
        let t = r.thread_mut(agent).get_or_insert_with(ThreadRef::default);
        if !s.link.is_empty() {
            t.link = s.link.clone();
        }
        if !s.branch.is_empty() {
            t.branch = s.branch.clone();
        }
        if !s.worktree_path.is_empty() {
            t.worktree_path = s.worktree_path.clone();
        }
        if t.title.is_empty() {
            t.title = s.title.clone();
        }
    });
}

/// Starts the background loops: thread watcher and Jira sync.
pub fn start_loops(sh: S) {
    {
        let mut cfg = sh.config.lock().unwrap();
        if crate::debug::apply_logins(&mut cfg)
            && let Err(e) = cfg.save()
        {
            crate::debug::error("app", &format!("Cannot save the settings: {e}"));
        }
    }
    let sh1 = sh.clone();
    tauri::async_runtime::spawn(async move {
        restore(&sh1).await;
        restore_gitlab(&sh1).await;
        *sh1.starting.lock().unwrap() = false;
        sh1.emit();
        let sh2 = sh1.clone();
        tauri::async_runtime::spawn(async move { discover_mrs(&sh2).await });
        let mut tick: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(6)).await;
            tick += 1;
            watch_once(&sh1).await;
            // Live runs: refresh their thread links and approval state every ~30s.
            if tick.is_multiple_of(5) {
                let live: Vec<Run> = {
                    let keys = sh1.live.lock().unwrap().clone();
                    sh1.runs
                        .lock()
                        .unwrap()
                        .values()
                        .filter(|r| keys.contains(&r.key))
                        .cloned()
                        .collect()
                };
                for run in live {
                    if let Some(agent) = run.active_agent()
                        && let Some(id) = run
                            .thread(agent)
                            .map(|t| t.id.clone())
                            .filter(|i| !i.is_empty())
                        && let Ok(st) = sh1.t3.thread_show(&id).await
                    {
                        apply_thread_state(&sh1, &run, agent, &st);
                    }
                }
            }
            // Autopilot every 30 s.
            if tick.is_multiple_of(5) {
                crate::autopilot::tick(&sh1).await;
            }
            // GitLab merge requests every 60 s.
            if tick.is_multiple_of(10) {
                crate::sources::sync(&sh1).await;
                refresh_mrs(&sh1).await;
                discover_mrs(&sh1).await;
            }
            // Jira every 60 s.
            if tick.is_multiple_of(10) && sh1.jira.lock().unwrap().is_some() {
                let _ = sync(&sh1).await;
            } else {
                sh1.emit(); // keeps the T3 status and elapsed times fresh
            }
        }
    });
}

// ---------------------------------------------------------------- new tasks

/// "Use local tasks": the board shows with no Jira connection.
pub fn use_without_jira(sh: &S) -> Result<()> {
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.tasks.without_jira = true;
        cfg.save()?;
    }
    sh.emit();
    Ok(())
}

/// Makes a Jira issue from the New task dialog and puts it on the board.
/// Returns its key.
/// A Jira issue that Prompt Factory made. `problem` tells what did not work
/// after Jira made it (the assignee or the lane): the issue is there, so the
/// user must not make it again.
pub struct Made {
    pub key: String,
    pub problem: Option<String>,
}

pub async fn create_jira_issue(sh: &S, new: &crate::jira::NewIssue) -> Result<Made> {
    if new.summary.trim().is_empty() {
        bail!("Write a title.");
    }
    let jira = sh.jira()?;
    let screen = jira.create_fields(&new.project, &new.issue_type).await?;
    let me = sh.me.lock().unwrap().clone();
    let key = jira.create_issue(new, &screen, me.as_ref()).await?;
    let mut problems = Vec::new();
    if new.assign_to_me
        && !screen.on_screen.iter().any(|f| f == "assignee")
        && let Some(m) = &me
        && let Err(e) = jira.assign(&key, m).await
    {
        problems.push(format!("Jira did not assign it to you: {e}"));
    }
    let b = sh.board(&new.board);
    sh.add_to_board(&b.id, &key);
    refresh_ticket(sh, &key).await;
    // The new issue starts in Jira's first status. Put it in the lane the user chose.
    if !new.lane.is_empty() && b.lane(&new.lane).is_some() && ticket_lane(sh, &b.id, &key) != new.lane {
        match place(sh, &b.id, &key, &new.lane).await {
            Ok(Moved { problem: Some(p), .. }) => {
                let status = sh.ticket(&key).map(|t| t.status).unwrap_or_default();
                problems.push(format!("{p} Jira stays in {status}; the card is in {}.", lane_name(&b, &new.lane)));
            }
            Ok(_) => {}
            Err(e) => problems.push(e.to_string()),
        }
    }
    let problem = (!problems.is_empty()).then(|| problems.join(" "));
    Ok(Made { key, problem })
}

/// Makes a Jira issue from a local task. The task becomes the Jira ticket: its
/// agent run, its lane step log and its comments go with it, and the board
/// puts it in the task's lane. Returns the new key.
pub async fn task_to_jira(sh: &S, key: &str, new: &crate::jira::NewIssue) -> Result<Made> {
    if sh.is_live(key) {
        bail!("An agent is at work on {key}. Wait until it stops.");
    }
    let task = sh
        .tasks
        .lock()
        .unwrap()
        .tasks
        .iter()
        .find(|t| t.key == key)
        .cloned()
        .ok_or_else(|| anyhow!("There is no local task {key}."))?;
    // The issue goes to the lane of the task.
    let new = crate::jira::NewIssue { lane: task.lane.clone(), board: task.board.clone(), ..new.clone() };
    let Made { key: new_key, problem } = create_jira_issue(sh, &new).await?;
    let jira = sh.jira()?;
    if !task.comments.is_empty() {
        let text = std::iter::once(format!("Comments from {key} in Prompt Factory:"))
            .chain(task.comments.iter().map(|c| {
                // "2026-12-05T23:39:17Z" -> "2026-12-05 23:39 UTC"
                let when = c.created.get(..16).map(|d| format!("{} UTC", d.replace('T', " "))).unwrap_or_default();
                format!("{}, {when}:\n{}", c.author, c.body)
            }))
            .collect::<Vec<_>>()
            .join("\n\n");
        let _ = jira.add_comment(&new_key, &text).await;
    }
    crate::tasks::take(sh, key)?;
    {
        let mut runs = sh.runs.lock().unwrap();
        if let Some(mut r) = runs.remove(key) {
            r.key = new_key.clone();
            r.event("jira", format!("{key} is now the Jira ticket {new_key}"));
            runs.insert(new_key.clone(), r);
        }
    }
    sh.save_runs();
    {
        let mut log = sh.action_runs.lock().unwrap();
        for a in log.iter_mut().filter(|a| a.key == key) {
            a.key = new_key.clone();
        }
    }
    actions::save_log(sh);
    sh.found_mrs.lock().unwrap().remove(key);
    sh.emit();
    Ok(Made { key: new_key, problem })
}

// ---------- free moves ----------

/// "Try Jira again": moves the ticket in Jira to the lane where the board
/// holds the card. The card stays there when Jira still cannot follow.
pub async fn retry_hold(sh: &S, board: &str, key: &str) -> Result<()> {
    let h = sh.hold(board, key).ok_or_else(|| anyhow!("Jira already shows {key} in its lane."))?;
    place(sh, board, key, &h.lane).await?;
    Ok(())
}

/// A status that Jira allows from the ticket's status, with the lane it puts the card in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusMove {
    pub id: String,
    pub name: String,
    pub to_status: String,
    pub lane: String,
    pub lane_name: String,
}

pub async fn status_moves(sh: &S, board: &str, key: &str) -> Result<Vec<StatusMove>> {
    let b = sh.board(board);
    let list = sh.jira()?.transitions(key).await?;
    Ok(list
        .into_iter()
        .map(|t| {
            let lane = status_lane(&t.to_status, &t.to_category, &b);
            StatusMove { lane_name: lane_name(&b, &lane), lane, id: t.id, name: t.name, to_status: t.to_status }
        })
        .collect())
}

/// "Set a Jira status…": changes the status in Jira only. The card stays in
/// its lane on the board; when the new status is not a status of that lane,
/// the board holds it there.
pub async fn set_jira_status(sh: &S, board: &str, key: &str, transition: &str) -> Result<()> {
    let b = sh.board(board);
    let here = ticket_lane(sh, &b.id, key);
    let before = sh.ticket(key).map(|t| t.status).unwrap_or_default();
    let unsynced = sh.hold(&b.id, key).is_some_and(|h| h.unsynced);
    sh.jira()?.do_transition(key, transition).await?;
    refresh_ticket(sh, key).await;
    let Some(t) = sh.ticket(key) else { return Ok(()) };
    sh.update(key, |r| {
        r.event("jira", format!("Jira: {before} → {} (set by hand)", t.status));
    });
    if unsynced {
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, reason: String::new(), unsynced, fits: false }));
    } else if lane_for(&t, &b) == here || here.is_empty() {
        sh.set_hold(&b.id, key, None);
    } else if status_fits(&b, &here, &t.status, &t.status_category) {
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, fits: true, ..Default::default() }));
    } else {
        let reason = format!("{} is not a status of {}.", t.status, lane_name(&b, &here));
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, reason, unsynced, fits: false }));
    }
    sh.emit();
    Ok(())
}

/// Turns the status sync of a ticket off or on. Off: the card stays in its
/// lane whatever Jira says, and moves change the board only. On: Jira gets
/// the card's lane again when it can.
pub async fn set_status_sync(sh: &S, board: &str, key: &str, on: bool) -> Result<()> {
    if sh.is_local(key) {
        bail!("A local task has no Jira status.");
    }
    let b = sh.board(board);
    let t = sh.ticket(key).ok_or_else(|| anyhow!("{key} is not on the board."))?;
    let here = ticket_lane(sh, &b.id, key);
    if !on {
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, unsynced: true, ..Default::default() }));
        sh.update(key, |r| {
            r.event("jira", "Status sync off: the card stays where you put it".to_string());
        });
        sh.emit();
        return Ok(());
    }
    let Some(h) = sh.hold(&b.id, key) else { return Ok(()) };
    sh.set_hold(&b.id, key, None);
    sh.update(key, |r| {
        r.event("jira", "Status sync on".to_string());
    });
    if lane_for(&t, &b) == h.lane {
        sh.emit();
        return Ok(());
    }
    place(sh, &b.id, key, &h.lane).await?;
    Ok(())
}

/// Deletes a local task and its agent run.
pub fn delete_task(sh: &S, key: &str) -> Result<()> {
    if sh.is_live(key) {
        bail!("An agent is at work on {key}. Stop it first.");
    }
    crate::tasks::delete(sh, key)?;
    if sh.get_run(key).is_some() {
        sh.remove_run(key);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Lane;

    #[test]
    fn a_hand_added_card_leaves_when_it_is_done_and_old() {
        let mut b = Board::default();
        let mut x = t("Done", "done", &[]);
        x.updated = "2020-01-01T10:00:00.000+0000".into();
        assert!(added_card_is_old(&x, &b), "done and not changed for years");
        x.updated = chrono::Utc::now().to_rfc3339();
        assert!(!added_card_is_old(&x, &b), "done today: it stays for now");
        let mut open = t("To Do", "new", &[]);
        open.updated = "2020-01-01T10:00:00.000+0000".into();
        assert!(!added_card_is_old(&open, &b), "an open ticket stays");
        b.filter.updated_days = 100_000;
        x.updated = "2020-01-01T10:00:00.000+0000".into();
        assert!(!added_card_is_old(&x, &b), "the board's updated days win");
    }

    fn t(status: &str, cat: &str, labels: &[&str]) -> Ticket {
        Ticket {
            key: "A-1".into(),
            summary: String::new(),
            status: status.into(),
            status_category: cat.into(),
            issue_type: String::new(),
            priority: String::new(),
            project_key: "A".into(),
            project_name: String::new(),
            labels: labels.iter().map(|s| s.to_string()).collect(),
            components: vec![],
            reporter: String::new(),
            created: String::new(),
            updated: String::new(),
            url: String::new(),
            description: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn a_status_in_no_lane_shows_by_its_category_only() {
        let mut b = Board::default();
        // No guess from the name: a review or QA status is work in progress.
        assert_eq!(status_lane("In Review", "indeterminate", &b), "inProgress");
        assert_eq!(status_lane("QA", "indeterminate", &b), "inProgress");
        assert_eq!(status_lane("Bloqueado", "indeterminate", &b), "inProgress");
        assert_eq!(status_lane("Por hacer", "new", &b), "todo");
        assert_eq!(status_lane("Finalizada", "done", &b), "done");
        // A review board with its own lane ids and no agent steps.
        b.automation.after_pass.clear();
        b.lanes = vec![
            Lane { id: "lane-a".into(), ..Default::default() },
            Lane { id: "lane-b".into(), ..Default::default() },
            Lane { id: "lane-c".into(), ..Default::default() },
        ];
        assert_eq!(status_lane("To Do", "new", &b), "lane-a");
        assert_eq!(status_lane("In Progress", "indeterminate", &b), "lane-b");
        assert_eq!(status_lane("Closed", "done", &b), "lane-c");
        // The roles follow the pipeline, not the ids.
        b.lanes.push(Lane { id: "lane-d".into(), ..Default::default() });
        b.automation.after_pass = "lane-d".into();
        assert_eq!(status_lane("Released", "done", &b), "lane-d");
        // Two lanes: new and work in the first, done in the last.
        b.automation.after_pass.clear();
        b.lanes = vec![Lane { id: "a".into(), ..Default::default() }, Lane { id: "b".into(), ..Default::default() }];
        assert_eq!(status_lane("In Progress", "indeterminate", &b), "a");
        assert_eq!(status_lane("Done", "done", &b), "b");
    }

    #[test]
    fn lanes() {
        let mut cfg = Board::default();
        let lane = |t: &Ticket, cfg: &Board| lane_for(t, cfg);
        assert_eq!(lane(&t("To Do", "new", &[]), &cfg), "todo");
        assert_eq!(lane(&t("In Progress", "indeterminate", &[]), &cfg), "inProgress");
        assert_eq!(lane(&t("In Progress", "indeterminate", &["agent-qa"]), &cfg), "qa");
        // Done in Jira wins over a lane label.
        assert_eq!(lane(&t("Done", "done", &["agent-qa"]), &cfg), "done");
        // A status that a lane lists goes there, whatever its name or category.
        cfg.lanes[2].statuses.push("ready to test".into());
        cfg.lanes[0].statuses.push("listo".into());
        assert_eq!(lane(&t("Ready To Test", "indeterminate", &[]), &cfg), "qa");
        assert_eq!(lane(&t("Listo", "done", &[]), &cfg), "todo");
        // A user lane with its own status, and one marked by a label.
        cfg.lanes.insert(1, Lane { id: "blocked".into(), name: "Blocked".into(), statuses: vec!["blocked".into()], ..Default::default() });
        cfg.lanes.insert(2, Lane { id: "wait".into(), name: "Waiting".into(), label: "waiting".into(), ..Default::default() });
        assert_eq!(lane(&t("Blocked", "indeterminate", &[]), &cfg), "blocked");
        assert_eq!(lane(&t("To Do", "new", &["Waiting"]), &cfg), "wait");
        assert!(status_placed(&cfg, "BLOCKED"));
        assert!(!status_placed(&cfg, "In Review"));
        cfg.no_lane.push("in review".into());
        assert!(status_placed(&cfg, "In Review"));
    }

    #[test]
    fn thread_links_open_outside_t3() {
        let env = "332d863d-0c66-49bf-a912-d6f00e9281eb";
        let md = format!("[AP-1 · Fix (it)](t3-thread://v2/{env}/mcp:launch:dc0d7c63)");
        let want = format!("https://app.t3.codes/threads/{env}/mcp%3Alaunch%3Adc0d7c63");
        assert_eq!(thread_url(&md, "", ""), want);
        assert_eq!(thread_url(&format!("<t3-thread://v2/{env}/mcp%3Alaunch%3Adc0d7c63>"), "", ""), want);
        assert_eq!(thread_url("t3-thread://v1/mcp:launch:dc0d7c63", env, ""), want);
        assert_eq!(thread_url("", env, "mcp:launch:dc0d7c63"), want);
        let web = "https://app.t3.codes/threads/a/mcp%3Ab";
        assert_eq!(thread_url(web, "", ""), web);
        assert_eq!(thread_url("t3-thread://v1/x", "", ""), "");
        assert_eq!(
            thread_app_link(&want).as_deref(),
            Some(format!("t3code://threads/{env}/mcp%3Alaunch%3Adc0d7c63").as_str())
        );
        assert_eq!(thread_app_link("https://example.com/threads/a/b"), None);
        assert_eq!(thread_app_link("https://app.t3.codes/threads/a"), None);
        // Bad escapes and other text stay as they are.
        assert_eq!(percent_decode("a%zzé%4"), "a%zzé%4");
    }

    fn tr(to: &str, cat: &str) -> Transition {
        Transition { id: to.into(), name: to.into(), to_status: to.into(), to_category: cat.into() }
    }

    #[test]
    fn a_move_sets_only_a_status_that_the_lane_lists() {
        // The Development board of a real setup.
        let mut b = Board::default();
        b.lanes[1].statuses = vec!["in dev".into()];
        b.lanes[2].statuses = vec!["ready to test".into()];
        b.lanes[3].statuses = vec!["ready for release".into(), "release candidate".into(), "finalizada".into()];
        b.lanes[3].view_only = vec!["finalizada".into()];
        let lane = |id: &str| b.lane(id).unwrap().clone();
        let pick = |list: &[Transition], remembered: &str, l: &Lane| pick_transition(list, l, remembered).map(|t| t.to_status.clone());
        let from_dev = [tr("Ready To Test", "indeterminate"), tr("Finalizada", "done"), tr("Blocked", "indeterminate")];
        // Done shows Finalizada but never sets it, also when the pipeline used it before.
        assert_eq!(pick(&from_dev, "", &lane("done")), None);
        assert_eq!(pick(&from_dev, "Finalizada", &lane("done")), None);
        assert_eq!(pick(&from_dev, "", &lane("qa")).as_deref(), Some("Ready To Test"));
        // No status that the lane does not list, whatever its name: In Progress lists only In Dev.
        let from_review = [tr("In Progress", "indeterminate"), tr("Fixing", "indeterminate")];
        assert_eq!(pick(&from_review, "", &lane("inProgress")), None);
        // From Ready To Test: the first listed status that Jira allows.
        let from_test = [tr("Release Candidate", "indeterminate"), tr("Ready for Release", "indeterminate"), tr("Finalizada", "done")];
        assert_eq!(pick(&from_test, "", &lane("done")).as_deref(), Some("Ready for Release"));
        // The remembered status wins over the order, and the drop status over both.
        assert_eq!(pick(&from_test, "Release Candidate", &lane("done")).as_deref(), Some("Release Candidate"));
        let mut dropped = lane("done");
        dropped.drop_status = "Ready for Release".into();
        assert_eq!(pick(&from_test, "Release Candidate", &dropped).as_deref(), Some("Ready for Release"));
        // A drop status that the lane only shows is never set (an imported file can have both).
        dropped.drop_status = "Finalizada".into();
        assert_eq!(pick(&from_test, "Release Candidate", &dropped).as_deref(), Some("Release Candidate"));
        // A status that a lane lists may close the ticket when the user did not mark it view only.
        let mut open = lane("done");
        open.view_only.clear();
        assert_eq!(pick(&from_dev, "", &open).as_deref(), Some("Finalizada"));
        // The message says why and lists the moves that Jira allows.
        let text = no_move_text(&from_dev, &lane("done"), "In Dev");
        assert_eq!(text, "Jira has no move from In Dev to a status of Done. From In Dev, Jira allows: Ready To Test, Finalizada, Blocked.");
        let none = Board::default().lane("inProgress").unwrap().clone();
        assert!(no_move_text(&[], &none, "To Do").starts_with("In Progress lists no Jira status that a move may set."));
    }

    #[test]
    fn in_progress_fits_a_middle_lane_with_no_status() {
        let b: Board = serde_json::from_str(include_str!("../templates/exploratory-testing.json"))
            .map(|v: serde_json::Value| serde_json::from_value(v["board"].clone()).unwrap())
            .unwrap();
        // Plan, Testing and Bugs found list no status: Jira's In Progress fits them.
        for lane in ["plan", "testing", "bugs"] {
            assert!(status_fits(&b, lane, "In Progress", "indeterminate"), "{lane}");
        }
        // Not the first or the done lane, not a status that is not under way.
        assert!(!status_fits(&b, "todo", "In Progress", "indeterminate"));
        assert!(!status_fits(&b, "passed", "In Progress", "indeterminate"));
        assert!(!status_fits(&b, "bugs", "To Do", "new"));
        // Not a status that the user put in a lane, or in no lane.
        let mut placed = b.clone();
        placed.lanes[0].statuses.push("blocked".into());
        placed.no_lane.push("on hold".into());
        assert!(!status_fits(&placed, "bugs", "Blocked", "indeterminate"));
        assert!(!status_fits(&placed, "bugs", "On Hold", "indeterminate"));
        // A lane that lists a status, or has a label, wants its own.
        let mut b2 = b.clone();
        b2.lanes[3].statuses.push("Bugs open".into());
        assert!(!status_fits(&b2, "bugs", "In Progress", "indeterminate"));
        // The Development board's QA lane has a label.
        assert!(!status_fits(&Board::default(), "qa", "In Progress", "indeterminate"));
    }

    #[test]
    fn a_held_card_shows_in_its_lane_until_jira_changes() {
        let mut cfg = Board::default();
        cfg.lanes[2].statuses = vec!["eng review".into(), "in testing".into()];
        let review = t("Eng Review", "indeterminate", &[]);
        let hold = Hold { lane: "inProgress".into(), status: "Eng Review".into(), ..Default::default() };
        assert_eq!(board_lane(&review, Some(&hold), &cfg), "inProgress");
        assert_eq!(board_lane(&review, None, &cfg), "qa");
        // Someone changed the status in Jira: Jira wins.
        assert_eq!(board_lane(&t("In Testing", "indeterminate", &[]), Some(&hold), &cfg), "qa");
        assert_eq!(board_lane(&t("Done", "done", &[]), Some(&hold), &cfg), "done");
        // A card held in Done stays there while Jira keeps the status.
        let held_done = Hold { lane: "done".into(), ..hold.clone() };
        assert_eq!(board_lane(&review, Some(&held_done), &cfg), "done");
        // A lane that is gone ends the hold.
        let gone = Hold { lane: "nowhere".into(), ..hold.clone() };
        assert_eq!(board_lane(&review, Some(&gone), &cfg), "qa");
        // Sync off: the card stays whatever Jira says.
        let off = Hold { unsynced: true, ..hold };
        assert_eq!(board_lane(&t("Done", "done", &[]), Some(&off), &cfg), "inProgress");
        // A local task has no hold.
        let local = Ticket { local: true, lane: "todo".into(), ..review };
        assert_eq!(board_lane(&local, Some(&off), &cfg), "todo");
    }
}
