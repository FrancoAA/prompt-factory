//! What the engine keeps and shows: runs, cards, and the snapshot for the page.

use super::state::Hold;
use crate::actions::{ActionRun, now};
use crate::config::{Config, Harness};
use crate::gitlab::{GlUser, MergeRequest, ReviewComment};
use crate::jira::{Me, Ticket};
use crate::prompts;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// The implementation agent works.
    Implementing,
    /// An agent waits for an answer from the user.
    NeedsInput,
    /// The implementation agent finished and QA did not start: the board has
    /// no QA step after the agent, or QA is off for this run.
    ImplDone,
    /// The QA agent works.
    Qa,
    /// QA passed.
    Passed,
    /// QA failed too many times. The user must decide.
    NeedsYou,
    /// An agent run or a CLI call failed.
    Failed,
    /// The user stopped the agent (`waiting_on` names it). Its work stays on
    /// the branch; nothing more happens until the user continues or starts over.
    Stopped,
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
    /// start | jira | warn | question | answer | done | qa | pass | fail | error | info | autopilot | pr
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
    /// The finding reviewer's thread. Each QA round's check goes to it.
    pub review_thread: Option<ThreadRef>,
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
    /// The developer agent fixes the merge request: `pipeline`, `conflicts` or
    /// `review` (the review comments). Empty: no fix.
    pub fixing: String,
    /// The phase to go back to when the fix is done. QA does not run again.
    pub fix_from: Option<Phase>,
    /// The review comments that went to the developer agent, by the id of their discussion.
    pub review_sent: BTreeMap<String, SentReview>,
    /// The discussions in the agent's current turn: its replies have their numbers (1, 2 …).
    pub fix_comments: Vec<String>,
    /// The newest review comment that the timeline tells about.
    pub review_seen: u64,
    pub events: Vec<Event>,
    pub pending: Option<Pending>,
    /// T3 `latestRunId` when the app last read a result from the waiting thread.
    pub seen_run_id: String,
    pub created_at: String,
    /// The merge request that the app opened in GitLab.
    pub mr: Option<MergeRequest>,
    /// "" | "pushing" | "error"
    pub mr_step: String,
    pub mr_error: String,
    /// The Jira status the ticket had each time the pipeline put it in a
    /// lane, by lane id. A later move to that lane tries this status first.
    pub lane_status: BTreeMap<String, String>,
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
    /// The times Autopilot sent review comments (one more after it said that it
    /// stops), and the newest comment it handled.
    pub auto_reviews: u32,
    pub auto_review_note: u64,
    /// Answers of the stand-in agent, and the last question it took.
    pub standin_answers: u32,
    pub standin_question: String,
    /// The head commit that Autopilot tried to merge.
    pub auto_merge_sha: String,
    /// The user put the card in Autopilot's lane after this run ended:
    /// Autopilot may start a new run for it.
    pub again: bool,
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
            review_thread: None,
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
            review_sent: BTreeMap::new(),
            fix_comments: vec![],
            review_seen: 0,
            events: vec![],
            pending: None,
            seen_run_id: String::new(),
            created_at: now(),
            mr: None,
            mr_step: String::new(),
            mr_error: String::new(),
            lane_status: BTreeMap::new(),
            autopilot: false,
            retryable: false,
            auto_tries: 0,
            auto_pipeline_fixes: 0,
            auto_pipeline_id: 0,
            auto_conflict_fixes: 0,
            auto_conflict_sha: String::new(),
            auto_reviews: 0,
            auto_review_note: 0,
            standin_answers: 0,
            standin_question: String::new(),
            auto_merge_sha: String::new(),
            again: false,
            live: false,
        }
    }
}

/// The timeline's words for the end of the work on the ticket.
pub(super) const WORK_DONE: &str = "Implementation finished";

impl Run {
    /// The user marked the ticket done (`engine::mark_done`): QA did not pass it.
    pub fn done_by_user(&self) -> bool {
        self.phase == Phase::Passed && self.events.iter().rev().find(|e| e.kind == "pass").is_some_and(|e| e.text.starts_with("Marked done by you"))
    }

    /// The run's newest result, when that is a fix of its merge request: the
    /// run went back to its old state, and QA did not run again.
    pub fn last_fix(&self) -> Option<&Event> {
        self.events.iter().rfind(|e| matches!(e.kind.as_str(), "start" | "qa" | "pass" | "done")).filter(|e| e.kind == "done" && e.text != WORK_DONE)
    }

    pub(crate) fn set_phase(&mut self, p: Phase) {
        if self.phase != p {
            self.phase = p;
            self.phase_since = now();
        }
        if p != Phase::Failed {
            self.retryable = false;
        }
    }
    /// A failure of T3 Code or its CLI: Autopilot can try the run again.
    pub(super) fn fail_retryable(&mut self) {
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
    pub(super) fn thread_mut(&mut self, a: Agent) -> &mut Option<ThreadRef> {
        match a {
            Agent::Implement => &mut self.impl_thread,
            Agent::Qa => &mut self.qa_thread,
        }
    }
    /// The branch with the developer's commits: the thread's branch, else the run's.
    pub(crate) fn work_branch(&self) -> String {
        match self.impl_thread.as_ref().filter(|t| !t.branch.is_empty()) {
            Some(t) => t.branch.clone(),
            None => self.branch.clone(),
        }
    }
    /// The agent whose thread is active in the current phase, or that waits for the user.
    pub(super) fn active_agent(&self) -> Option<Agent> {
        match self.phase {
            Phase::Implementing => Some(Agent::Implement),
            Phase::Qa => Some(Agent::Qa),
            Phase::NeedsInput | Phase::Stopped => Some(self.waiting_on),
            _ => None,
        }
    }
}

/// A review comment that the developer agent got.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SentReview {
    /// The newest note at that time: a later reply opens the comment again.
    pub note: u64,
    pub at: String,
    /// The agent's answer. Empty: none yet.
    pub answer: String,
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
    /// The user put the Jira ticket on this board (Add from Jira, a move, a
    /// new ticket), so the user can take it off. False for a ticket that is
    /// there only for its agent run.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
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
    /// Ticket key → the comments on its open merge request that are not resolved.
    pub reviews: BTreeMap<String, Vec<ReviewComment>>,
    /// The Autopilot button in the top bar, by board id.
    pub autopilot: BTreeMap<String, crate::autopilot::Status>,
    /// The last read of each board source, by `board|source`.
    pub sources: BTreeMap<String, crate::sources::SourceStatus>,
    /// Saved files that could not be read since the app started (store.rs).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub load_problems: Vec<String>,
    /// A newer version of the app, and the last look for one.
    pub updates: crate::updates::Updates,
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
