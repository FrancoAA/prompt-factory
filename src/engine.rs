//! The workflow: In Progress -> implementation agent -> QA agent -> Done,
//! or back to the implementation agent with the QA findings.

use crate::config::{BoardFilter, Column, Config, Harness, Vault, app_data_dir, write_atomic};
use crate::gitlab::{GitLab, GlUser, MergeRequest};
use crate::jira::{Jira, Me, Ticket};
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
    /// start | jira | question | answer | done | qa | pass | fail | error | info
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
    pub findings: Vec<String>,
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
    /// Set in memory only: a CLI process waits for this run's current turn.
    #[serde(skip_deserializing)]
    pub live: bool,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            key: String::new(),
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
    }
    fn event(&mut self, kind: &str, text: impl Into<String>) -> &mut Event {
        self.events.push(Event {
            kind: kind.into(),
            text: text.into(),
            ..Default::default()
        });
        self.events.last_mut().unwrap()
    }
    fn thread(&self, a: Agent) -> Option<&ThreadRef> {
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
    pub column: Column,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub connected: bool,
    pub cloud: bool,
    pub me: Option<Me>,
    pub config: Config,
    pub tickets: Vec<BoardTicket>,
    pub runs: BTreeMap<String, Run>,
    pub t3_online: bool,
    pub last_sync: Option<String>,
    pub sync_error: Option<String>,
    pub syncing: bool,
    /// True until the saved Jira session is restored at startup.
    pub starting: bool,
    pub gitlab: Option<GitLabInfo>,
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
    pub prompt: String,
    /// Linked T3 environment. Empty or None: this machine.
    #[serde(default)]
    pub environment_id: Option<String>,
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
    pub tickets: Mutex<Vec<Ticket>>,
    pub last_sync: Mutex<Option<String>>,
    pub sync_error: Mutex<Option<String>>,
    pub syncing: Mutex<bool>,
    pub starting: Mutex<bool>,
    pub runs: Mutex<BTreeMap<String, Run>>,
    pub live: Mutex<HashSet<String>>,
    pub gitlab: Mutex<Option<GitLab>>,
    pub gitlab_user: Mutex<Option<GlUser>>,
    pub gitlab_error: Mutex<Option<String>>,
}

pub type S = Arc<Shared>;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn runs_path() -> std::path::PathBuf {
    app_data_dir().join("runs.json")
}

impl Shared {
    pub fn new(app: AppHandle) -> Self {
        let mut runs: BTreeMap<String, Run> = std::fs::read_to_string(runs_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // A push that was in progress when the app stopped has no waiter now.
        for r in runs.values_mut() {
            if r.mr_step == "pushing" {
                r.mr_step = "error".into();
                r.mr_error = "Handoff stopped before the push finished. Try again.".into();
            }
        }
        Self {
            app,
            t3: T3::discover(),
            config: Mutex::new(Config::load()),
            jira: Mutex::new(None),
            me: Mutex::new(None),
            tickets: Mutex::new(vec![]),
            last_sync: Mutex::new(None),
            sync_error: Mutex::new(None),
            syncing: Mutex::new(false),
            starting: Mutex::new(true),
            runs: Mutex::new(runs),
            live: Mutex::new(HashSet::new()),
            gitlab: Mutex::new(None),
            gitlab_user: Mutex::new(None),
            gitlab_error: Mutex::new(None),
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
            .ok_or_else(|| anyhow!("Jira is not connected."))
    }

    pub fn snapshot(&self) -> Snapshot {
        let cfg = self.config();
        let tickets = self
            .tickets
            .lock()
            .unwrap()
            .iter()
            .map(|t| BoardTicket {
                column: column_for(t, &cfg),
                ticket: t.clone(),
            })
            .collect();
        let live = self.live.lock().unwrap().clone();
        let mut runs = self.runs.lock().unwrap().clone();
        for (k, r) in runs.iter_mut() {
            r.live = live.contains(k);
        }
        let jira = self.jira.lock().unwrap().clone();
        Snapshot {
            connected: jira.is_some(),
            cloud: jira.map(|j| j.is_cloud()).unwrap_or(false),
            me: self.me.lock().unwrap().clone(),
            config: cfg,
            tickets,
            runs,
            t3_online: self.t3.server_running(),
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
        }
    }

    pub fn emit(&self) {
        let _ = self.app.emit("snapshot", self.snapshot());
    }

    fn save_runs(&self) {
        let runs = self.runs.lock().unwrap().clone();
        let _ = std::fs::create_dir_all(app_data_dir());
        if let Ok(text) = serde_json::to_string_pretty(&runs) {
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
            runs.get_mut(key).map(f)
        };
        if out.is_some() {
            self.save_runs();
            self.emit();
        }
        out
    }

    pub fn insert_run(&self, run: Run) {
        self.runs.lock().unwrap().insert(run.key.clone(), run);
        self.save_runs();
        self.emit();
    }

    pub fn remove_run(&self, key: &str) {
        self.runs.lock().unwrap().remove(key);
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

    fn ticket(&self, key: &str) -> Option<Ticket> {
        self.tickets
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.key == key)
            .cloned()
    }

    fn is_live(&self, key: &str) -> bool {
        self.live.lock().unwrap().contains(key)
    }
}

// ---------------------------------------------------------------- columns

fn is_qa_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "qa"
        || n.starts_with("qa ")
        || n.ends_with(" qa")
        || n.contains("review")
        || n.contains("testing")
        || n.contains("verif")
        || n.contains("validat")
}

fn auto_column(status: &str, category: &str) -> Column {
    match category {
        "done" => Column::Done,
        "new" => Column::Todo,
        _ if is_qa_name(status) => Column::Qa,
        _ => Column::InProgress,
    }
}

pub fn status_column(status: &str, category: &str, cfg: &Config) -> Column {
    cfg.status_columns
        .get(&status.to_lowercase())
        .copied()
        .unwrap_or_else(|| auto_column(status, category))
}

pub fn column_for(t: &Ticket, cfg: &Config) -> Column {
    let col = status_column(&t.status, &t.status_category, cfg);
    if col == Column::InProgress
        && t.labels
            .iter()
            .any(|l| l.eq_ignore_ascii_case(&cfg.qa_label))
    {
        return Column::Qa;
    }
    col
}

fn column_name(c: Column) -> &'static str {
    match c {
        Column::Todo => "To Do",
        Column::InProgress => "In Progress",
        Column::Qa => "QA",
        Column::Done => "Done",
    }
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
    *sh.sync_error.lock().unwrap() = None;
    sh.emit();
}

/// Saves the board filter. Reloads from Jira when the JQL part changed.
pub async fn set_filter(sh: &S, f: BoardFilter) -> Result<()> {
    let reload = {
        let mut cfg = sh.config.lock().unwrap();
        let reload = cfg.filter.updated_days != f.updated_days || cfg.filter.sprint != f.sprint;
        cfg.filter = f;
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
    sh.emit();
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
    sh.emit();
}

pub async fn sync(sh: &S) -> Result<()> {
    let jira = sh.jira()?;
    *sh.syncing.lock().unwrap() = true;
    sh.emit();
    let cfg = sh.config();
    let jql = crate::jira::filtered_jql(&cfg.jql, cfg.filter.updated_days, cfg.filter.sprint);
    let res = async {
        if sh.me.lock().unwrap().is_none() {
            let me = jira.myself().await?;
            *sh.me.lock().unwrap() = Some(me);
        }
        jira.search(&jql).await
    }
    .await;
    *sh.syncing.lock().unwrap() = false;
    match res {
        Ok(mut tickets) => {
            // Keep tickets that have a run even when the JQL no longer returns them.
            let keys: HashSet<String> = tickets.iter().map(|t| t.key.clone()).collect();
            let missing: Vec<String> = sh
                .runs
                .lock()
                .unwrap()
                .keys()
                .filter(|k| !keys.contains(*k))
                .cloned()
                .collect();
            for k in missing {
                if let Ok(t) = jira.issue(&k).await {
                    tickets.push(t);
                }
            }
            *sh.tickets.lock().unwrap() = tickets;
            *sh.last_sync.lock().unwrap() = Some(now());
            *sh.sync_error.lock().unwrap() = None;
            sh.emit();
            Ok(())
        }
        Err(e) => {
            *sh.sync_error.lock().unwrap() = Some(e.to_string());
            sh.emit();
            Err(e)
        }
    }
}

async fn refresh_ticket(sh: &S, key: &str) {
    let Ok(jira) = sh.jira() else { return };
    if let Ok(t) = jira.issue(key).await {
        let mut list = sh.tickets.lock().unwrap();
        match list.iter_mut().find(|x| x.key == key) {
            Some(x) => *x = t,
            None => list.push(t),
        }
    }
    sh.emit();
}

/// Moves a Jira ticket to the given board column. Returns a short description
/// of what changed in Jira.
pub async fn move_to(sh: &S, key: &str, target: Column) -> Result<String> {
    let jira = sh.jira()?;
    let cfg = sh.config();
    let ticket = match sh.ticket(key) {
        Some(t) => t,
        None => jira.issue(key).await?,
    };
    let has_label = ticket
        .labels
        .iter()
        .any(|l| l.eq_ignore_ascii_case(&cfg.qa_label));
    let current = status_column(&ticket.status, &ticket.status_category, &cfg);
    let mut done = Vec::new();

    if current != target {
        let transitions = jira.transitions(key).await?;
        let pick = transitions
            .iter()
            .find(|t| status_column(&t.to_status, &t.to_category, &cfg) == target);
        match pick {
            Some(t) => {
                jira.do_transition(key, &t.id).await?;
                done.push(format!("{} → {}", ticket.status, t.to_status));
            }
            None if target == Column::Qa && current == Column::InProgress => {
                // No QA status in this workflow: use the label (below).
            }
            None if target == Column::Qa => {
                // Try to reach In Progress first, then mark with the label.
                let ip = transitions
                    .iter()
                    .find(|t| {
                        status_column(&t.to_status, &t.to_category, &cfg) == Column::InProgress
                    })
                    .ok_or_else(|| {
                        anyhow!(
                            "Jira has no transition from \"{}\" to a QA or In Progress status.",
                            ticket.status
                        )
                    })?;
                jira.do_transition(key, &ip.id).await?;
                done.push(format!("{} → {}", ticket.status, ip.to_status));
            }
            None => {
                let names: Vec<_> = transitions.iter().map(|t| t.to_status.clone()).collect();
                bail!(
                    "Jira has no transition from \"{}\" to a {} status. Allowed: {}. Map statuses in Settings → Columns.",
                    ticket.status,
                    column_name(target),
                    if names.is_empty() {
                        "none".into()
                    } else {
                        names.join(", ")
                    }
                );
            }
        }
    }

    // The QA label marks QA when the workflow has no QA status.
    let after = jira.issue(key).await.ok();
    let after_col = after
        .as_ref()
        .map(|t| status_column(&t.status, &t.status_category, &cfg))
        .unwrap_or(target);
    let want_label = target == Column::Qa && after_col == Column::InProgress;
    if want_label && !has_label {
        jira.set_label(key, &cfg.qa_label, true).await?;
        done.push(format!("added label {}", cfg.qa_label));
    } else if !want_label && has_label {
        jira.set_label(key, &cfg.qa_label, false).await?;
        done.push(format!("removed label {}", cfg.qa_label));
    }
    refresh_ticket(sh, key).await;
    Ok(if done.is_empty() {
        format!("already in {}", column_name(target))
    } else {
        done.join(", ")
    })
}

/// Moves the ticket and records the result as a run event.
async fn move_and_log(sh: &S, key: &str, target: Column) {
    let res = move_to(sh, key, target).await;
    sh.update(key, |r| match res {
        Ok(what) => {
            r.event("jira", format!("Jira: {what}"));
        }
        Err(e) => {
            r.event(
                "error",
                format!(
                    "Could not move the ticket to {} in Jira",
                    column_name(target)
                ),
            )
            .detail = e.to_string();
        }
    });
}

// ---------------------------------------------------------------- dispatch

pub async fn draft(sh: &S, key: &str) -> Result<Draft> {
    let jira = sh.jira()?;
    let ticket = jira.issue(key).await?;
    let comments = jira.comments(key, 5).await.unwrap_or_default();
    let branch = prompts::branch_name(&ticket.key, &ticket.summary);
    Ok(Draft {
        prompt: prompts::implement_brief(&ticket, &comments, &sh.config().prompts.implement),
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
fn coordinator_of(sh: &S, run: &Run) -> Harness {
    if run.coordinator.provider.is_empty() {
        sh.config.lock().unwrap().agents.coordinator.clone()
    } else {
        run.coordinator.clone()
    }
}

pub async fn dispatch(sh: &S, req: DispatchRequest) -> Result<()> {
    if let Some(r) = sh.get_run(&req.key)
        && (matches!(r.phase, Phase::Implementing | Phase::Qa) || sh.is_live(&req.key))
    {
        bail!("{} already has an agent at work.", req.key);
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
        format!("handoff/{}", req.key.to_lowercase())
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
    let (pkey, pname) = ticket
        .as_ref()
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
            prompts::workflow_in_project(&req.key, &wanted)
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
            prompts::workflow_in_project(&req.key, &branch)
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
            prompts::workflow_find_repo(&req.key, &pkey, &pname, &wanted)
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
    tauri::async_runtime::spawn(async move { move_and_log(&sh2, &key, Column::InProgress).await });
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
        sh.live.lock().unwrap().remove(&key);
        handle_result(&sh, &key, agent, res).await;
    });
}

async fn handle_result(sh: &S, key: &str, agent: Agent, res: Result<TurnResult>) {
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            sh.update(key, |r| {
                r.pending = None;
                r.set_phase(Phase::Failed);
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
                    r.event("info", "The coordinator stopped early. Handoff asks it for the result");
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
                if !link.is_empty() {
                    t.link = link.clone();
                }
            }
        });
    }
    match agent {
        Agent::Implement => on_impl_result(sh, key, &out, &res.reply).await,
        Agent::Qa => on_qa_result(sh, key, &out, &res.reply).await,
    }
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
    });
    if result != "done" {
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
    let cfg = sh.config();
    let start_qa_now = sh
        .update(key, |r| {
            r.impl_summary = summary.clone();
            r.question.clear();
            r.event("done", "Implementation finished").detail = summary.clone();
            let go = r.qa_enabled && cfg.automation.move_to_qa;
            if !go {
                r.set_phase(Phase::ImplDone);
            }
            go
        })
        .unwrap_or(false);
    if start_qa_now && let Err(e) = start_qa(sh, key).await {
        sh.update(key, |r| {
            r.set_phase(Phase::Failed);
            r.event("error", "Could not start the QA agent").detail = e.to_string();
        });
    }
}

pub async fn start_qa(sh: &S, key: &str) -> Result<()> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}."))?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    let jira = sh.jira()?;
    let ticket = jira.issue(key).await?;
    let comments = jira.comments(key, 5).await.unwrap_or_default();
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
    let ctx = prompts::QaContext {
        ticket: &ticket,
        comments: &comments,
        impl_branch: &impl_branch,
        base_branch: &base_branch,
        impl_worktree: &impl_thread.worktree_path,
        impl_summary: &run.impl_summary,
        round: run.round,
        previous_findings: &run.findings,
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
    move_and_log(sh, key, Column::Qa).await;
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
    let findings: Vec<String> = out["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect();
    let cfg = sh.config();
    let Some(run) = sh.get_run(key) else { return };

    if verdict == "pass" {
        sh.update(key, |r| {
            r.qa_summary = summary.clone();
            r.findings.clear();
            r.set_phase(Phase::Passed);
            r.event("pass", format!("QA passed · round {}", r.round))
                .detail = summary.clone();
        });
        if cfg.automation.done_on_pass {
            move_and_log(sh, key, Column::Done).await;
            if let Ok(jira) = sh.jira() {
                let impl_link = run
                    .impl_thread
                    .as_ref()
                    .map(|t| t.link.clone())
                    .unwrap_or_default();
                let qa_link = sh
                    .get_run(key)
                    .and_then(|r| r.qa_thread.map(|t| t.link))
                    .unwrap_or_default();
                let branch = run
                    .impl_thread
                    .as_ref()
                    .map(|t| t.branch.clone())
                    .filter(|b| !b.is_empty())
                    .unwrap_or(run.branch.clone());
                let text =
                    prompts::jira_pass_comment(run.round, &branch, &summary, &impl_link, &qa_link);
                if let Err(e) = jira.add_comment(key, &text).await {
                    sh.update(key, |r| {
                        r.event("error", "Could not add the Jira comment").detail = e.to_string();
                    });
                }
            }
        } else {
            // Leave the ticket in QA for a person to review.
        }
        if cfg.automation.open_pr_on_pass && sh.gitlab.lock().unwrap().is_some() {
            if let Err(e) = open_mr(sh, key).await {
                sh.update(key, |r| {
                    r.mr_step = "error".into();
                    r.mr_error = e.to_string();
                    r.event("error", "Could not open the merge request").detail = e.to_string();
                });
            }
        } else if cfg.automation.open_pr_on_pass
            && let Some(t) = run.impl_thread.as_ref().filter(|t| !t.id.is_empty())
        {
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
        return;
    }

    // Fail (or no verdict).
    let findings = if findings.is_empty() && verdict != "fail" {
        vec![format!(
            "The QA agent gave no verdict. Its reply: {}",
            reply.trim()
        )]
    } else {
        findings
    };
    let round = run.round;
    let can_retry = cfg.automation.send_back_on_fail && round < cfg.automation.max_rounds;
    sh.update(key, |r| {
        r.qa_summary = summary.clone();
        r.findings = findings.clone();
        let e = r.event("fail", format!("QA failed · {} finding{}", findings.len(), if findings.len() == 1 { "" } else { "s" }));
        e.detail = summary.clone();
        e.items = findings.clone();
        if !can_retry {
            r.set_phase(Phase::NeedsYou);
            r.question = if cfg.automation.send_back_on_fail {
                format!("QA failed {round} time(s). Read the findings, then send them back, start QA again, or take over.")
            } else {
                "QA failed. Read the findings, then send them back or take over.".into()
            };
        }
    });
    if can_retry {
        send_back(sh, key).await;
    }
}

/// Sends the QA findings to the implementation thread for a new round.
pub async fn send_back(sh: &S, key: &str) {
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
    let msg = prompts::findings_message(key, run.round, &branch, &run.findings, &run.qa_summary);
    sh.update(key, |r| {
        r.round = next;
        r.question.clear();
        r.event(
            "start",
            format!("Findings sent to the implementation agent · round {next}"),
        );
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
    move_and_log(sh, key, Column::InProgress).await;
}

// ---------------------------------------------------------------- merge requests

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
        bail!("{key} already has an open merge request.");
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
                "The repository's remote ({remote_url}) is not on {}. Handoff opens merge requests only there.",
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
        desc.push_str("_Opened by Handoff._");
        let mr = gl
            .create_mr(&project, &pushed, &target, &format!("{key}: {summary}"), &desc)
            .await?;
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
            if created && let Ok(jira) = sh.jira() {
                let text = format!("Merge request (Handoff): {}", mr.web_url);
                if let Err(e) = jira.add_comment(key, &text).await {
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
        .filter_map(|r| r.mr.clone().filter(|m| m.state == "opened").map(|m| (r.key.clone(), m)))
        .collect();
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

pub async fn answer(sh: &S, key: &str, text: &str) -> Result<()> {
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
        r.event("answer", "You answered").detail = text.to_string();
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
        if sh.is_live(&run.key) {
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
    let sh1 = sh.clone();
    tauri::async_runtime::spawn(async move {
        restore(&sh1).await;
        restore_gitlab(&sh1).await;
        *sh1.starting.lock().unwrap() = false;
        sh1.emit();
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
            // GitLab merge requests every 60 s.
            if tick.is_multiple_of(10) {
                refresh_mrs(&sh1).await;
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

#[cfg(test)]
mod tests {
    use super::*;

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
            updated: String::new(),
            url: String::new(),
            description: String::new(),
        }
    }

    #[test]
    fn columns() {
        let mut cfg = Config::default();
        assert_eq!(column_for(&t("To Do", "new", &[]), &cfg), Column::Todo);
        assert_eq!(
            column_for(&t("In Progress", "indeterminate", &[]), &cfg),
            Column::InProgress
        );
        assert_eq!(
            column_for(&t("In Review", "indeterminate", &[]), &cfg),
            Column::Qa
        );
        assert_eq!(column_for(&t("QA", "indeterminate", &[]), &cfg), Column::Qa);
        assert_eq!(
            column_for(&t("In Progress", "indeterminate", &["agent-qa"]), &cfg),
            Column::Qa
        );
        assert_eq!(
            column_for(&t("Done", "done", &["agent-qa"]), &cfg),
            Column::Done
        );
        cfg.status_columns
            .insert("in review".into(), Column::InProgress);
        assert_eq!(
            column_for(&t("In Review", "indeterminate", &[]), &cfg),
            Column::InProgress
        );
        assert!(!is_qa_name("Quality gate"));
    }
}
