//! App settings, saved as JSON in the user config folder.
//! The Jira token is kept in the OS keyring, never in this file.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct JiraConfig {
    /// Base URL, for example https://acme.atlassian.net
    pub site: String,
    /// Atlassian account email. Needed for Jira Cloud. Empty for Data Center tokens.
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HarnessOption {
    pub id: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Harness {
    /// T3 Code provider instance id, for example `claudeAgent` or `codex`.
    pub provider: String,
    pub model: String,
    pub options: Vec<HarnessOption>,
}

pub fn provider_display_name(id: &str) -> String {
    match id {
        "claudeAgent" => "Claude".into(),
        "codex" => "Codex".into(),
        "opencode" => "OpenCode".into(),
        "cursor" => "Cursor".into(),
        "antigravity" => "Antigravity".into(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Agents {
    pub implement: Harness,
    pub qa: Harness,
    /// Checks each QA blocker against the ticket before it goes back to the
    /// developer. It gets no repository, so a small model is enough.
    pub reviewer: Harness,
}

impl Default for Agents {
    fn default() -> Self {
        let claude = |model: &str, effort: &str| Harness {
            provider: "claudeAgent".into(),
            model: model.into(),
            options: vec![HarnessOption { id: "effort".into(), value: effort.into() }],
        };
        Self {
            implement: claude("claude-opus-5-5", "high"),
            qa: claude("claude-sonnet-5-5", "high"),
            reviewer: claude("claude-haiku-5-5", "low"),
        }
    }
}

/// The agent pipeline: the lane a ticket goes to after each step. An empty
/// lane id means "stay". What happens in a lane is the lane's own action.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Automation {
    /// When the implementation agent finishes: a lane id, a place (`to::NEXT`),
    /// or "" (the card stays). A lane that starts QA runs the QA agent.
    pub after_agent: String,
    /// When QA passes. Prompt Factory also adds a Jira comment with the QA summary.
    pub after_pass: String,
    /// When QA fails (`to::AGENT`: back to the agent's lane). A lane that
    /// starts the agent sends the findings back.
    pub after_fail: String,
    /// Number of QA rounds before the app stops and asks the user.
    pub max_rounds: u32,
    /// The reviewer agent checks QA blockers before they go back.
    pub review_findings: bool,
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            after_agent: to::NEXT.into(),
            after_pass: to::NEXT.into(),
            after_fail: to::AGENT.into(),
            max_rounds: 2,
            review_findings: true,
        }
    }
}

/// Built-in step ids. Any other step id is a custom action from `Config::actions`.
/// Where a card goes after an agent, by place and not by lane id: these stay
/// right when lanes are renamed, moved, added or deleted.
pub mod to {
    /// The lane to the right of the card's lane. On the last lane the card stays.
    pub const NEXT: &str = "@next";
    /// The lane where the implementation agent works.
    pub const AGENT: &str = "@agent";

    pub fn is_place(v: &str) -> bool {
        v == NEXT || v == AGENT
    }
}

pub mod step {
    /// Open the start dialog, or send waiting QA findings back to the agent.
    pub const START_AGENT: &str = "startAgent";
    /// Start the QA agent on the implementation branch.
    pub const START_QA: &str = "startQa";
    /// Open a merge request for the agent's branch.
    pub const OPEN_MR: &str = "openMr";
    /// Add a Jira comment (the step's `comment` text).
    pub const COMMENT: &str = "comment";
    /// Merge the card's merge request when it is approved and its pipeline
    /// passed (see `autopilot::merges`). The card waits in the lane until then.
    pub const MERGE: &str = "merge";
    pub const BUILTIN: [&str; 5] = [START_AGENT, START_QA, OPEN_MR, COMMENT, MERGE];
    /// A step `stage:<id>` starts the board's stage with that id.
    pub const STAGE: &str = "stage:";

    /// The stage id of a stage step.
    pub fn stage_id(action: &str) -> Option<&str> {
        action.strip_prefix(STAGE)
    }
}

/// Where a stage's agent works.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Workspace {
    /// No repository: the agent reads the card and what the prompt gives.
    #[default]
    None,
    /// The worktree of the card's implementation agent, when there is one.
    Ticket,
    /// The stage's T3 Code project, to read only.
    Repository,
    /// A new branch and worktree of the stage's T3 Code project.
    Branch,
    /// A worktree with the code of the card's merge request, in the T3 Code
    /// project whose remote is the merge request's project.
    MergeRequest,
}

/// Whose merge requests a GitLab source reads.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum MrWho {
    /// Review requested from me.
    #[default]
    Reviewer,
    /// Assigned to me.
    Assignee,
    /// Made by me.
    Author,
    /// All open merge requests of the source's projects.
    Anyone,
}

/// A board source that makes a card for each open merge request that it finds.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MrSource {
    pub id: String,
    pub who: MrWho,
    /// GitLab project paths, for example `group/app`. Empty: all projects
    /// (not with `Anyone`).
    pub projects: Vec<String>,
    /// Labels that a merge request must all have.
    pub labels: Vec<String>,
    /// Draft merge requests also make cards.
    pub drafts: bool,
    /// The lane of a new card. Empty or gone: the first lane.
    pub lane: String,
    /// The steps of `lane` run when a card arrives (for example, a review stage).
    pub run_steps: bool,
    /// The lane of a card whose merge request is merged or closed. Empty or gone: Done.
    pub done_lane: String,
}

impl MrSource {
    /// The project path from a path or a project URL: `https://host/group/app/-/merge_requests` → `group/app`.
    pub fn project_path(raw: &str) -> String {
        let s = raw.trim().trim_end_matches('/');
        let s = s.split_once("://").map_or(s, |(_, rest)| rest.split_once('/').map_or("", |(_, p)| p));
        let s = s.split("/-/").next().unwrap_or_default();
        s.trim_end_matches(".git").trim_matches('/').to_string()
    }
}

/// The type of a result field.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    #[default]
    Text,
    Number,
    /// One of `choices`.
    Choice,
    /// A list. Each item has the `items` fields, or is a text when `items` is empty.
    List,
    /// True or false.
    Flag,
}

/// A value that a stage's agent must give back. The output schema, the card
/// and the next stages use it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ResultField {
    /// Lower case letters, digits and `_` (see `field_name`).
    pub name: String,
    pub kind: FieldKind,
    /// What the agent must put in it. It goes into the schema.
    pub help: String,
    pub choices: Vec<String>,
    /// The fields of each list item (one level, no lists in it).
    pub items: Vec<ResultField>,
}

/// A way a stage can end, and what then happens to the card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Outcome {
    /// Lower case letters, digits and `_`: the agent gives it in `outcome`.
    pub name: String,
    /// When the agent must choose it. It goes into the schema.
    pub when: String,
    /// The lane the card moves to: a lane id or `to::NEXT`. Empty: it stays.
    pub lane: String,
    /// The card waits for the user (Needs you) after this outcome.
    pub wait: bool,
}

/// An agent step of a board: a prompt, where the agent works, the fields it
/// gives back and its outcomes. A lane step `stage:<id>` starts it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Stage {
    pub id: String,
    pub name: String,
    /// Empty provider: the implementation agent of Settings → Agents.
    pub harness: Harness,
    pub workspace: Workspace,
    /// The T3 Code project for `Repository` and `Branch`.
    pub project_id: String,
    /// The prompt template. Ticket placeholders work.
    pub prompt: String,
    pub fields: Vec<ResultField>,
    pub outcomes: Vec<Outcome>,
    /// What the result does outside Prompt Factory, after an outcome.
    pub effects: Vec<Effect>,
    /// Each run starts a new T3 thread. Off: a run goes to the thread of the
    /// stage's last run on the card (see `same_thread`).
    pub new_thread: bool,
}

impl Stage {
    /// A run goes to the thread of the last run on the card, when that thread
    /// is free. A new branch and the merge request's code always get a new
    /// thread, because each run makes its own worktree.
    pub fn same_thread(&self) -> bool {
        !self.new_thread && matches!(self.workspace, Workspace::None | Workspace::Ticket | Workspace::Repository)
    }
}

/// What an effect sends: one thing for each item of a result list.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum EffectKind {
    /// A comment on the card's merge request, on the item's file and line.
    #[default]
    MrComments,
    /// A Jira issue (for example a bug) for each item.
    JiraIssues,
}

/// What a stage result does outside Prompt Factory: for each item of a
/// result list, a merge request comment or a Jira issue. With `ask`, nothing
/// goes out until the user chooses the items and clicks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Effect {
    pub id: String,
    /// The outcome that sends it. Empty: any outcome.
    pub when: String,
    pub kind: EffectKind,
    /// The result list whose items it sends.
    pub list: String,
    /// Ask me first: the user chooses the items and clicks. On by default.
    pub ask: bool,
    /// MrComments: the item fields with the file path and the line.
    pub file_field: String,
    pub line_field: String,
    /// JiraIssues: the project key (empty: the card's Jira project), the
    /// issue type name, and the item field for the issue title.
    pub project: String,
    pub issue_type: String,
    pub title_field: String,
}

impl Default for Effect {
    fn default() -> Self {
        Self {
            id: String::new(),
            when: String::new(),
            kind: EffectKind::MrComments,
            list: String::new(),
            ask: true,
            file_field: String::new(),
            line_field: String::new(),
            project: String::new(),
            issue_type: String::new(),
            title_field: String::new(),
        }
    }
}

impl Effect {
    /// Valid against the stage's fields and outcomes. False: drop it.
    fn normalize(&mut self, fields: &[ResultField], outcomes: &[Outcome]) -> bool {
        self.when = field_name(&self.when);
        if !self.when.is_empty() && !outcomes.iter().any(|o| o.name == self.when) {
            self.when.clear();
        }
        let Some(list) = fields.iter().find(|f| f.name == self.list && f.kind == FieldKind::List) else {
            // No list (yet): the first list field, if any.
            let Some(first) = fields.iter().find(|f| f.kind == FieldKind::List) else { return false };
            self.list = first.name.clone();
            return self.normalize(fields, outcomes);
        };
        // An item field by name, else the first one the test accepts.
        let pick = |cur: &str, names: &[&str], ok: &dyn Fn(&ResultField) -> bool| -> String {
            let items = &list.items;
            if items.iter().any(|f| f.name == cur) {
                return cur.to_string();
            }
            names
                .iter()
                .find_map(|n| items.iter().find(|f| f.name == *n))
                .or_else(|| items.iter().find(|f| ok(f)))
                .map(|f| f.name.clone())
                .unwrap_or_default()
        };
        self.file_field = pick(&self.file_field, &["file", "path", "file_path"], &|_| false);
        self.line_field = pick(&self.line_field, &["line", "line_number"], &|f| f.kind == FieldKind::Number);
        // No title field: the summary is the first line of the item's main text.
        self.title_field = pick(&self.title_field, &["title", "summary", "name"], &|_| false);
        self.project = self.project.trim().to_uppercase();
        self.issue_type = self.issue_type.trim().to_string();
        if self.issue_type.is_empty() {
            self.issue_type = "Bug".into();
        }
        true
    }

    /// True when the outcome sends it.
    pub fn applies(&self, outcome: &str) -> bool {
        self.when.is_empty() || self.when == outcome
    }
}

/// Field and outcome names the result always has.
const RESERVED_FIELDS: [&str; 2] = ["summary", "outcome"];

/// A name for a field or an outcome: lower case letters, digits and `_`.
pub fn field_name(raw: &str) -> String {
    let mut n: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    while n.contains("__") {
        n = n.replace("__", "_");
    }
    let n = n.trim_matches('_').chars().take(40).collect::<String>();
    if n.starts_with(|c: char| c.is_ascii_digit()) { format!("f_{n}") } else { n }
}

fn normalize_fields(fields: &mut Vec<ResultField>, nested: bool) {
    let mut seen = std::collections::HashSet::new();
    fields.retain_mut(|f| {
        f.name = field_name(&f.name);
        if f.name.is_empty() || RESERVED_FIELDS.contains(&f.name.as_str()) || !seen.insert(f.name.clone()) {
            return false;
        }
        f.help = f.help.trim().to_string();
        f.choices = f.choices.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
        f.choices.dedup();
        if f.kind == FieldKind::Choice && f.choices.is_empty() {
            f.kind = FieldKind::Text;
        }
        if f.kind == FieldKind::List && !nested {
            normalize_fields(&mut f.items, true);
        } else {
            f.items.clear();
        }
        // No lists in a list item.
        if nested && f.kind == FieldKind::List {
            f.kind = FieldKind::Text;
        }
        true
    });
}

impl Stage {
    pub fn outcome(&self, name: &str) -> Option<&Outcome> {
        self.outcomes.iter().find(|o| o.name == name)
    }

    /// Valid names, at least one outcome, and lanes of the board.
    fn normalize(&mut self, lanes: &[Lane]) {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            self.name = "Stage".into();
        }
        if !matches!(self.workspace, Workspace::Repository | Workspace::Branch) {
            self.project_id.clear();
        }
        normalize_fields(&mut self.fields, false);
        let mut seen = std::collections::HashSet::new();
        self.outcomes.retain_mut(|o| {
            o.name = field_name(&o.name);
            o.when = o.when.trim().to_string();
            if o.lane != to::NEXT && !lanes.iter().any(|l| l.id == o.lane) {
                o.lane.clear();
            }
            !o.name.is_empty() && seen.insert(o.name.clone())
        });
        if self.outcomes.is_empty() {
            self.outcomes.push(Outcome { name: "done".into(), when: "You finished the task.".into(), lane: String::new(), wait: true });
        }
        let (fields, outcomes) = (&self.fields, &self.outcomes);
        let mut ids = std::collections::HashSet::new();
        self.effects.retain_mut(|e| {
            e.id = board_id(&e.id);
            if e.id.is_empty() || ids.contains(&e.id) {
                e.id = (1..).map(|i| format!("effect-{i}")).find(|x| !ids.contains(x)).unwrap();
            }
            ids.insert(e.id.clone());
            e.normalize(fields, outcomes)
        });
    }

    pub fn effect(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }
}

/// One thing a lane does when a card enters it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LaneStep {
    /// A built-in step id (`step::*`) or a custom action id.
    pub action: String,
    /// Run only when the card comes from one of these lanes. Empty: from any lane.
    pub from: Vec<String>,
    /// The text for the built-in comment step. Placeholders work.
    pub comment: String,
}

impl LaneStep {
    pub fn applies(&self, from: &str) -> bool {
        self.from.is_empty() || self.from.iter().any(|f| f == from)
    }
}

/// A board lane. New boards start with four lanes (To Do, In Progress, QA,
/// Done); a board can change, add and remove lanes, but keeps at least one.
/// No lane id has a meaning of its own: a lane's role comes from its place
/// and its steps (see `Board::done_lane`, `agent_lane`, `qa_lane`, `work_lane`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Lane {
    pub id: String,
    pub name: String,
    /// Jira statuses (lower case) shown in this lane. A move to the lane sets
    /// one of them (the drop status first), except the `view_only` ones. A
    /// status in no lane shows by its Jira category only, and a move never
    /// sets it: the board asks the user to choose its lane.
    pub statuses: Vec<String>,
    /// Statuses of this lane (lower case) that a move never sets: the lane
    /// shows them only. For example a Jira status that closes the ticket.
    pub view_only: Vec<String>,
    /// The Jira status to set when a card moves here. Empty: any status of the lane.
    pub drop_status: String,
    /// Tickets with this label show here. Prompt Factory adds it when it moves a card
    /// here and Jira has no status for the lane, and removes it when the card leaves.
    pub label: String,
    /// What runs when a card enters the lane (a drop, "Move to", or the agent
    /// pipeline), in order. A Jira status change made outside Prompt Factory runs nothing.
    pub actions: Vec<LaneStep>,
}

impl Lane {
    /// The steps that run for a card that comes from the lane `from`.
    pub fn steps_from(&self, from: &str) -> Vec<LaneStep> {
        self.actions.iter().filter(|s| s.applies(from)).cloned().collect()
    }

    /// True when some step (from any lane) is `action`.
    pub fn has(&self, action: &str) -> bool {
        self.actions.iter().any(|s| s.action == action)
    }
}

/// A user-defined action (Settings → Actions). Lanes run it by its id.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomAction {
    pub id: String,
    pub name: String,
    pub kind: ActionKind,
    // Agent: a T3 Code agent with this prompt, on this machine.
    pub harness: Harness,
    pub prompt: String,
    /// Post the agent's summary as a Jira comment.
    pub post_comment: bool,
    /// Readiness check: the agent also says if a developer agent can implement
    /// the ticket now, and lists what is missing. The board shows the verdict,
    /// and the start dialog warns when the ticket is not ready.
    pub readiness: bool,
    /// Each run starts a new T3 thread. Off: a run goes to the thread of the
    /// action's last run on the card, when that thread is free.
    pub new_thread: bool,
    // Shell: a command on this machine, with the ticket in HANDOFF_* variables.
    pub command: String,
    /// Working folder. Empty: the ticket's worktree on this machine, else the home folder.
    pub folder: String,
    pub timeout_minutes: u32,
    // Webhook: an HTTP POST.
    pub url: String,
    /// JSON body with placeholders. Empty: Prompt Factory's own JSON of the ticket.
    pub body: String,
    /// Header name for the secret (for example Authorization). The value is in the keyring.
    pub secret_header: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ActionKind {
    #[default]
    Agent,
    Shell,
    Webhook,
}

/// The lanes of a new board. Only a start: the ids have no meaning of their own.
const DEFAULT_LANES: [(&str, &str); 4] =
    [("todo", "To Do"), ("inProgress", "In Progress"), ("qa", "QA"), ("done", "Done")];

fn default_lane(id: &str) -> Lane {
    let name = DEFAULT_LANES.iter().find(|(b, _)| *b == id).map(|(_, n)| *n).unwrap_or(id);
    let first = match id {
        "inProgress" => Some(step::START_AGENT),
        "qa" => Some(step::START_QA),
        _ => None,
    };
    Lane {
        id: id.into(),
        name: name.into(),
        label: if id == "qa" { "agent-qa".into() } else { String::new() },
        actions: first
            .map(|a| LaneStep { action: a.into(), ..Default::default() })
            .into_iter()
            .collect(),
        ..Default::default()
    }
}

pub fn default_lanes() -> Vec<Lane> {
    DEFAULT_LANES.iter().map(|(id, _)| default_lane(id)).collect()
}

/// Settings → App → Web access: serve the board to browsers on the network,
/// and MCP to bots and AI agents (see mcp.rs). One server does both.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct WebSettings {
    /// Serve the board to browsers.
    pub enabled: bool,
    /// `127.0.0.1` (this computer only) or `0.0.0.0` (all networks).
    pub address: String,
    pub port: u16,
    /// Accept MCP connections at `/mcp`.
    pub mcp: bool,
    /// Where a bot's new task goes when the bot names no board or lane.
    /// Empty or gone: the first board, and its first lane.
    pub mcp_board: String,
    pub mcp_lane: String,
}

impl Default for WebSettings {
    fn default() -> Self {
        Self { enabled: false, address: "127.0.0.1".into(), port: 7437, mcp: false, mcp_board: String::new(), mcp_lane: String::new() }
    }
}

/// Settings → App → System: work in the background, and notifications (see
/// background.rs and notices.rs). "Start when I sign in" is the system's own list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SystemSettings {
    pub on_close: OnClose,
    /// Notify when a ticket needs the user.
    pub notify_needs: bool,
    /// Notify when an agent finished and nothing waits for the user.
    pub notify_done: bool,
    /// Notify when somebody comments on a run's merge request.
    pub notify_review: bool,
    /// The custom action (a webhook or a command) that each notification runs. Empty: none.
    pub notify_action: String,
    /// Look for new versions (updates.rs). On the About page.
    pub check_updates: bool,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self { on_close: OnClose::Ask, notify_needs: true, notify_done: false, notify_review: true, notify_action: String::new(), check_updates: true }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeSettings {
    /// Remove an agent's worktree and local branch after GitLab merged its merge request.
    pub remove_after_merge: bool,
    /// When the user turned it on: older merges do not count.
    pub since: String,
}

/// What a click on the window's close button does.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OnClose {
    /// Ask while something works; else quit.
    #[default]
    Ask,
    /// Hide the window and continue.
    Background,
    Quit,
}

/// Branch names and credit lines. Settings → Connections → Git.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct GitSettings {
    /// Put before each new agent branch name, for example `factory/` or `jdoe/`.
    /// Empty means no prefix.
    pub branch_prefix: String,
    /// Credit Prompt Factory and the agents: "Prompt Factory" in Jira comments and merge
    /// requests, and the agents' own credit lines (Co-Authored-By trailers,
    /// "Generated with" lines) in commits and pull requests. Off by default.
    pub attribution: bool,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self { branch_prefix: "factory/".into(), attribution: false }
    }
}

/// Settings → App → Appearance. The same choices as T3 Code's Appearance page,
/// where Prompt Factory has the surface for them, and the compact view.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Appearance {
    /// A theme id (a file name in a theme folder, see themes.rs). Empty: use
    /// the theme that T3 Code uses.
    pub theme: String,
    /// `system`, `light` or `dark`, for a theme that has both. Not used when
    /// Prompt Factory follows T3 Code.
    pub mode: String,
    /// 50 to 200 percent: the contrast of borders and muted text.
    pub contrast: u32,
    /// Font families. Empty: T3 Code's font, else Prompt Factory's.
    pub font_sans: String,
    pub font_mono: String,
    /// 12 to 20. 16 is the normal size; the desktop app zooms by size / 16.
    pub font_size: u32,
    /// 10 to 18. 13 is the normal size of code.
    pub font_size_mono: u32,
    pub font_smoothing: bool,
    /// 0 to 400: how long the ticket panel and dialogs take to open.
    pub panel_animation_ms: u32,
    /// `locale`, `12-hour` or `24-hour`.
    pub timestamp_format: String,
    /// The tighter phone layout on any screen.
    pub compact: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: String::new(),
            mode: "system".into(),
            contrast: 100,
            font_sans: String::new(),
            font_mono: String::new(),
            font_size: 16,
            font_size_mono: 13,
            font_smoothing: true,
            panel_animation_ms: 220,
            timestamp_format: "locale".into(),
            compact: false,
        }
    }
}

impl Appearance {
    /// Values in their ranges, and known words only.
    pub fn clean(mut self) -> Self {
        let d = Self::default();
        if !crate::themes::safe_id(&self.theme) {
            self.theme.clear();
        }
        if !["system", "light", "dark"].contains(&self.mode.as_str()) {
            self.mode = d.mode;
        }
        if !["locale", "12-hour", "24-hour"].contains(&self.timestamp_format.as_str()) {
            self.timestamp_format = d.timestamp_format;
        }
        self.contrast = self.contrast.clamp(50, 200);
        self.font_size = self.font_size.clamp(12, 20);
        self.font_size_mono = self.font_size_mono.clamp(10, 18);
        self.panel_animation_ms = self.panel_animation_ms.min(400);
        // A font family goes into CSS: no characters that could end the rule.
        for f in [&mut self.font_sans, &mut self.font_mono] {
            if f.len() > 200 || f.contains([';', '{', '}', '<', '>']) {
                f.clear();
            }
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct GitLabConfig {
    /// Base URL, for example https://gitlab.com or https://git.example.com
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub jira: JiraConfig,
    /// The boards, in the order of the sidebar. Never empty after `normalize`.
    /// Missing in a file from before boards: empty here, so `migrate` makes it.
    #[serde(default)]
    pub boards: Vec<Board>,
    /// The user's own actions (Settings → Actions). Lanes of all boards run them by id.
    pub actions: Vec<CustomAction>,
    // Settings from before boards: the one board's settings. Read once to make
    // the first board, never written.
    #[serde(rename = "lanes", skip_serializing)]
    pub old_lanes: Option<Vec<Lane>>,
    #[serde(rename = "automation", skip_serializing)]
    pub old_automation: Option<Automation>,
    #[serde(rename = "autopilot", skip_serializing)]
    pub old_autopilot: Option<Autopilot>,
    pub agents: Agents,
    /// Last T3 Code project used in the start dialog.
    pub last_project_id: Option<String>,
    /// Last base branch per T3 project id.
    pub last_base_branch: BTreeMap<String, String>,
    /// Last choice in the start dialog: open a draft merge request when the
    /// agent finishes, before QA.
    pub last_mr_early: bool,
    pub gitlab: GitLabConfig,
    pub git: GitSettings,
    pub web: WebSettings,
    /// Settings → App → System.
    pub system: SystemSettings,
    /// Settings → App → Worktrees.
    pub worktrees: WorktreeSettings,
    /// Prompt templates from Settings → Agents → Prompts.
    pub prompts: PromptTemplates,
    /// Settings → App → Appearance.
    pub appearance: Appearance,
    /// Local tasks: tasks that live only in Prompt Factory.
    pub tasks: TaskSettings,
    /// The setup checklist.
    pub setup: SetupSettings,
}

/// The id of the board that a config from before boards becomes.
pub const FIRST_BOARD: &str = "dev";

/// A board: where its cards come from, its lanes, its agent pipeline and its
/// Autopilot. The other settings are for all boards.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Board {
    /// Letters, digits and dashes (see `normalize`). Runs and holds keep it.
    pub id: String,
    pub name: String,
    /// The name of a UI icon, for example `kanban`.
    pub icon: String,
    /// The lanes, in screen order.
    pub lanes: Vec<Lane>,
    /// The agent pipeline: the lane after each agent step.
    pub automation: Automation,
    /// The steps Prompt Factory does without the user on this board.
    pub autopilot: Autopilot,
    /// The board's own agent steps. Lane steps `stage:<id>` start them.
    pub stages: Vec<Stage>,
    /// GitLab sources: each open merge request that one finds is a card.
    pub sources: Vec<MrSource>,
    /// Jira statuses (lower case) that the user put in no lane: their tickets
    /// do not show on the board, except a ticket with work on this board.
    pub no_lane: Vec<String>,
    /// What a move to another lane does in Jira (see `jira_follows_moves`):
    /// `ask`: the board only, and the app offers the Jira move. `always`: the
    /// ticket also moves in Jira.
    pub jira_moves: String,
}

impl Default for Board {
    /// The Development board: Jira tickets, an implementation agent and QA.
    fn default() -> Self {
        Self {
            id: FIRST_BOARD.into(),
            name: "Development".into(),
            icon: "kanban".into(),
            lanes: default_lanes(),
            automation: Automation::default(),
            autopilot: Autopilot::default(),
            stages: Vec::new(),
            sources: Vec::new(),
            no_lane: Vec::new(),
            jira_moves: "ask".into(),
        }
    }
}

static NO_BOARD: std::sync::LazyLock<Board> = std::sync::LazyLock::new(Board::default);

impl Board {
    pub fn lane(&self, id: &str) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.id == id)
    }

    /// True when a move to another lane also moves the ticket in Jira: the
    /// board says "always", or its Autopilot is on (nobody is there to
    /// answer the offer).
    pub fn jira_follows_moves(&self) -> bool {
        self.jira_moves == "always" || self.autopilot.active()
    }

    pub fn stage(&self, id: &str) -> Option<&Stage> {
        self.stages.iter().find(|s| s.id == id)
    }

    /// The lane of `target` (a lane id, `to::NEXT`, `to::AGENT` or "") for a
    /// card in `from`. None: the card stays, or the lane is gone.
    pub fn target(&self, target: &str, from: &str) -> Option<String> {
        let id = match target {
            "" => return None,
            to::NEXT => {
                let i = self.lanes.iter().position(|l| l.id == from)?;
                self.lanes.get(i + 1)?.id.clone()
            }
            to::AGENT => self.agent_lane(),
            id => id.to_string(),
        };
        self.lane(&id).map(|l| l.id.clone())
    }

    /// The lane that starts QA: the pipeline's lane after the agent when it
    /// starts QA, else the first lane that does. Empty: no lane starts QA.
    pub fn qa_lane(&self) -> String {
        let after = self.target(&self.automation.after_agent, &self.agent_lane()).unwrap_or_default();
        self.lane_with(&after, step::START_QA)
    }

    /// The lane where the implementation agent works: the pipeline's lane
    /// after a failed QA when it starts the agent, else the first lane that
    /// does. Empty: no lane starts the agent.
    pub fn agent_lane(&self) -> String {
        // `to::AGENT` is not a lane id, so it gives the first lane that starts the agent.
        self.lane_with(&self.automation.after_fail, step::START_AGENT)
    }

    /// The lane for finished work: the pipeline's lane after a QA pass, else
    /// the last lane (also on a board with no QA step).
    pub fn done_lane(&self) -> String {
        let qa = self.qa_lane();
        (!qa.is_empty())
            .then(|| self.target(&self.automation.after_pass, &qa))
            .flatten()
            .or_else(|| self.lanes.last().map(|l| l.id.clone()))
            .unwrap_or_default()
    }

    /// The lane for work in progress: the agent's lane, else the second of
    /// three or more lanes, else the first.
    pub fn work_lane(&self) -> String {
        let agent = self.agent_lane();
        if !agent.is_empty() {
            return agent;
        }
        self.lanes.get(if self.lanes.len() > 2 { 1 } else { 0 }).map(|l| l.id.clone()).unwrap_or_default()
    }

    /// Empty when no lane fits: the card stays where it is.
    fn lane_with(&self, first: &str, action: &str) -> String {
        self.lane(first)
            .filter(|l| l.has(action))
            .or_else(|| self.lanes.iter().find(|l| l.has(action)))
            .map_or(String::new(), |l| l.id.clone())
    }

    /// True when Jira never fills the lane: it has no status, no drop status
    /// and no label, and it is not a lane where tickets go by their Jira
    /// category (the first, the work and the done lane, see
    /// `engine::category_lane`). Only the user (or a step) puts cards in it.
    /// Autopilot takes its tickets from such a lane.
    pub fn board_only(&self, id: &str) -> bool {
        self.lane(id).is_some_and(|l| l.statuses.is_empty() && l.drop_status.is_empty() && l.label.is_empty())
            && id != self.first_lane()
            && id != self.work_lane()
            && id != self.done_lane()
    }

    /// The id of the `n`th "Up next" lane: `upNext`, `upNext-2`, ...
    fn up_next_id(n: u32) -> String {
        if n == 1 { "upNext".into() } else { format!("upNext-{n}") }
    }

    /// Adds an empty board-only "Up next" lane before the agent's lane (after
    /// the first lane when no lane starts the agent). Returns its id.
    pub fn add_up_next(&mut self) -> String {
        let n = (1..).find(|&n| self.lane(&Self::up_next_id(n)).is_none()).unwrap();
        let id = Self::up_next_id(n);
        let agent = self.agent_lane();
        let at = self.lanes.iter().position(|l| l.id == agent).unwrap_or(1).min(self.lanes.len());
        self.lanes.insert(at, Lane { id: id.clone(), name: if n == 1 { "Up next".into() } else { format!("Up next {n}") }, ..Default::default() });
        id
    }

    /// The first lane, where new cards go.
    pub fn first_lane(&self) -> String {
        self.lanes.first().map(|l| l.id.clone()).unwrap_or_default()
    }

    /// Makes the lanes valid: at least one lane, ids are unique, each
    /// status is in one lane only, steps name known actions (`actions`: the
    /// custom action ids), and the pipeline points at real lanes.
    pub(crate) fn normalize(&mut self, actions: &std::collections::HashSet<String>) {
        // Stage ids first: the lane steps name them.
        let mut seen_stages = std::collections::HashSet::new();
        for (n, st) in self.stages.iter_mut().enumerate() {
            let mut id = board_id(&st.id);
            if id.is_empty() {
                id = board_id(&st.name);
            }
            if id.is_empty() || seen_stages.contains(&id) {
                let base = if id.is_empty() { format!("stage-{n}") } else { id.clone() };
                id = std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}-{i}"))).find(|x| !seen_stages.contains(x)).unwrap();
            }
            seen_stages.insert(id.clone());
            st.id = id;
        }
        let mut actions = actions.clone();
        actions.extend(seen_stages.iter().map(|id| format!("{}{id}", step::STAGE)));
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_status = std::collections::HashSet::new();
        let mut lanes = Vec::new();
        for (n, mut l) in std::mem::take(&mut self.lanes).into_iter().enumerate() {
            l.id = l.id.trim().to_string();
            if l.id.is_empty() || seen_ids.contains(&l.id) {
                l.id = (n..).map(|i| format!("lane-{i}")).find(|id| !seen_ids.contains(id)).unwrap();
            }
            seen_ids.insert(l.id.clone());
            l.name = l.name.trim().to_string();
            if l.name.is_empty() {
                // The first lanes version saved the four first lanes with no name.
                l.name = DEFAULT_LANES.iter().find(|(id, _)| *id == l.id).map_or("New lane", |(_, n)| *n).into();
            }
            l.statuses = l
                .statuses
                .iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty() && seen_status.insert(s.clone()))
                .collect();
            let listed = l.statuses.clone();
            l.view_only = l
                .view_only
                .iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| listed.contains(s))
                .collect();
            l.view_only.dedup();
            l.drop_status = l.drop_status.trim().to_string();
            l.label = l.label.trim().to_string();
            lanes.push(l);
        }
        // A board with no lanes gets the four first lanes.
        if lanes.is_empty() {
            lanes = default_lanes();
        }
        // Steps: known actions only, and "from" names real lanes.
        let lane_ids: Vec<String> = lanes.iter().map(|l| l.id.clone()).collect();
        for l in lanes.iter_mut() {
            l.actions.retain(|s| step::BUILTIN.contains(&s.action.as_str()) || actions.contains(&s.action));
            for s in l.actions.iter_mut() {
                // The merge step acts on every card in the lane, wherever it came from.
                s.from.retain(|f| lane_ids.contains(f) && *f != l.id && s.action != step::MERGE);
                s.comment = s.comment.trim().to_string();
            }
        }
        self.lanes = lanes;
        // A status in a lane is not also in "no lane".
        let mut seen_none = std::collections::HashSet::new();
        self.no_lane = std::mem::take(&mut self.no_lane)
            .into_iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty() && !seen_status.contains(s) && seen_none.insert(s.clone()))
            .collect();
        let a = &mut self.automation;
        for target in [&mut a.after_agent, &mut a.after_pass, &mut a.after_fail] {
            if !to::is_place(target) && !self.lanes.iter().any(|l| l.id == *target) {
                target.clear();
            }
        }
        if a.max_rounds == 0 {
            a.max_rounds = 1;
        }
        // Autopilot's old "Merge after approval": the merge step goes on the
        // lane where a QA pass lands ("Stay in its lane": the QA lane).
        if std::mem::take(&mut self.autopilot.merge_after_approval) {
            let qa = self.qa_lane();
            let land = if !qa.is_empty() && self.automation.after_pass.is_empty() { qa } else { self.done_lane() };
            if let Some(l) = self.lanes.iter_mut().find(|l| l.id == land && !l.has(step::MERGE)) {
                l.actions.push(LaneStep { action: step::MERGE.into(), ..Default::default() });
            }
        }
        // Autopilot's old ticket rules: a board that picked up tickets gets an
        // empty "Up next" lane before the agent's lane, so nothing starts until
        // the user drags a card there.
        if self.autopilot.old_rules.take().is_some() && self.autopilot.pick_up && !self.board_only(&self.autopilot.from_lane) {
            self.autopilot.from_lane = self.add_up_next();
        }
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            self.name = "Board".into();
        }
        if self.icon.is_empty() || self.icon.len() > 40 || !self.icon.chars().all(|c| c.is_ascii_alphanumeric()) {
            self.icon = "kanban".into();
        }
        let lanes = self.lanes.clone();
        for st in self.stages.iter_mut() {
            st.normalize(&lanes);
        }
        let has = |id: &str| lanes.iter().any(|l| l.id == id);
        let done = self.done_lane();
        let mut seen = std::collections::HashSet::new();
        for (n, src) in self.sources.iter_mut().enumerate() {
            let id = board_id(&src.id);
            src.id = if id.is_empty() || seen.contains(&id) {
                (n + 1..).map(|i| format!("gitlab-{i}")).find(|x| !seen.contains(x)).unwrap()
            } else {
                id
            };
            seen.insert(src.id.clone());
            let mut projects: Vec<String> = Vec::new();
            for p in src.projects.iter().flat_map(|p| p.split([',', ' ', '\n'])).map(MrSource::project_path) {
                if !p.is_empty() && !projects.contains(&p) {
                    projects.push(p);
                }
            }
            src.projects = projects;
            let mut labels: Vec<String> = Vec::new();
            for l in src.labels.iter().flat_map(|l| l.split(',')).map(str::trim) {
                if !l.is_empty() && !labels.iter().any(|x| x == l) {
                    labels.push(l.to_string());
                }
            }
            src.labels = labels;
            if !has(&src.lane) {
                src.lane = lanes.first().map(|l| l.id.clone()).unwrap_or_default();
            }
            if !has(&src.done_lane) {
                src.done_lane = done.clone();
            }
        }
    }

    pub fn source(&self, id: &str) -> Option<&MrSource> {
        self.sources.iter().find(|s| s.id == id)
    }
}

/// A board id: lower-case letters, digits and dashes. Other characters go.
pub fn board_id(raw: &str) -> String {
    let mut id: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while id.contains("--") {
        id = id.replace("--", "-");
    }
    id.trim_matches('-').chars().take(40).collect()
}

/// Autopilot (see autopilot.rs). The preset is only a name for the UI: the
/// switches below decide what Autopilot does.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Autopilot {
    /// assist | supervised | custom: the preset the user chose last.
    pub preset: String,
    /// The user paused Autopilot in the top bar. Nothing automatic happens.
    pub paused: bool,
    /// Start tickets without the user.
    pub pick_up: bool,
    /// The lane the tickets come from: a board-only lane (see
    /// `Lane::board_only`), so only the user puts cards in it. Empty, or a
    /// lane that Jira fills: Autopilot starts nothing.
    pub from_lane: String,
    /// The ticket rules before the "Up next" lane ("Only tickets with"): read
    /// once, never written. `Board::normalize` gives a board that picked up
    /// tickets an "Up next" lane.
    #[serde(skip_serializing, rename = "only")]
    pub old_rules: Option<serde_json::Value>,
    /// priority (then oldest) | oldest | manual (the user's own: the first drag
    /// in the lane sets it; the order is in `queue-order.json`)
    pub order: String,
    /// When QA fails the last round: stop (wait in the lane) | lane (move it).
    pub qa_fail: String,
    pub qa_fail_lane: String,
    /// Tries after a run fails because of T3 Code or its CLI. 0: none.
    pub retries: u32,
    pub retry_wait_min: u32,
    /// Send a failed pipeline of the run's merge request to the developer agent.
    pub fix_pipeline: bool,
    /// Pipeline fixes for one run, at most.
    pub pipeline_tries: u32,
    /// Ask the developer agent to fix the merge conflicts of the merge request.
    pub fix_conflicts: bool,
    /// Send the review threads of the merge request to the developer agent.
    pub fix_review: bool,
    /// When an agent asks a question: wait (for the user) | standin (a
    /// stand-in agent answers when it is sure).
    pub questions: String,
    /// Settings before the "Merge when approved" lane step: read once, never
    /// written. `Board::normalize` puts the step on the lane where a QA pass lands.
    #[serde(skip_serializing)]
    pub merge_after_approval: bool,
    /// Agents at the same time, the agents the user starts included.
    pub max_agents: u32,
    /// USD per day for all agents. 0: no budget.
    pub daily_budget: f64,
    pub hours: WorkHours,
}

impl Default for Autopilot {
    fn default() -> Self {
        Self {
            preset: "assist".into(),
            paused: false,
            pick_up: false,
            from_lane: String::new(),
            old_rules: None,
            order: "priority".into(),
            qa_fail: "stop".into(),
            qa_fail_lane: String::new(),
            retries: 0,
            retry_wait_min: 5,
            fix_pipeline: false,
            pipeline_tries: 2,
            fix_conflicts: false,
            fix_review: false,
            questions: "wait".into(),
            merge_after_approval: false,
            max_agents: 3,
            daily_budget: 0.0,
            hours: WorkHours::default(),
        }
    }
}

impl Autopilot {
    /// Something is switched on, and the user did not pause it.
    pub fn active(&self) -> bool {
        !self.paused && self.any_on()
    }
    pub fn any_on(&self) -> bool {
        self.pick_up || self.qa_fail == "lane" || self.retries > 0 || self.fix_pipeline
            || self.fix_conflicts
            || self.fix_review
            || self.questions == "standin"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkHours {
    pub on: bool,
    /// weekdays (Monday to Friday) | every (every day)
    pub days: String,
    /// "09:00"
    pub start: String,
    pub end: String,
}

impl Default for WorkHours {
    fn default() -> Self {
        Self { on: false, days: "weekdays".into(), start: "09:00".into(), end: "19:00".into() }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupSettings {
    /// The user chose "Skip for now": the board shows without T3 Code.
    pub skipped: bool,
}

/// Local tasks (see tasks.rs).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskSettings {
    /// The key of a new local task is this prefix and a number: PF-1, PF-2.
    pub key_prefix: String,
    /// The user chose "Use local tasks" (or skipped the setup): the board shows with no Jira connection.
    pub without_jira: bool,
}

impl Default for TaskSettings {
    fn default() -> Self {
        Self { key_prefix: "PF".into(), without_jira: false }
    }
}

impl TaskSettings {
    /// The prefix in capitals with only letters and digits; "PF" when that is empty.
    pub fn prefix(&self) -> String {
        let p: String = self.key_prefix.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
        if p.is_empty() || !p.starts_with(|c: char| c.is_ascii_alphabetic()) { "PF".into() } else { p }
    }
}

/// The user's prompt templates. Empty means Prompt Factory's default, so a better
/// default in a later version reaches the users who did not change it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptTemplates {
    pub implement: String,
    pub qa: String,
    /// The finding reviewer: what goes back to the developer.
    pub review: String,
    /// Autopilot's stand-in: which questions it answers for the user.
    pub standin: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            jira: JiraConfig::default(),
            boards: vec![Board::default()],
            actions: vec![],
            old_lanes: None,
            old_automation: None,
            old_autopilot: None,
            agents: Agents::default(),
            last_project_id: None,
            last_base_branch: BTreeMap::new(),
            last_mr_early: false,
            gitlab: GitLabConfig::default(),
            git: GitSettings::default(),
            web: WebSettings::default(),
            system: SystemSettings::default(),
            worktrees: WorktreeSettings::default(),
            prompts: PromptTemplates::default(),
            appearance: Appearance::default(),
            tasks: TaskSettings::default(),
            setup: SetupSettings::default(),
        }
    }
}

/// `handoff` in the OS config folder. Debug mode uses the same folders.
pub fn app_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("handoff")
}

pub fn app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("handoff")
}

pub fn app_cache_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("handoff"))
}

fn config_path() -> PathBuf {
    app_config_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let mut cfg: Config = crate::store::load_json(&config_path());
        cfg.migrate();
        cfg.normalize();
        cfg
    }

    /// A config from before boards: its settings become the first board.
    pub fn migrate(&mut self) {
        let (lanes, automation, autopilot) = (self.old_lanes.take(), self.old_automation.take(), self.old_autopilot.take());
        if !self.boards.is_empty() {
            return;
        }
        let mut b = Board {
            automation: automation.unwrap_or_default(),
            autopilot: autopilot.unwrap_or_default(),
            ..Board::default()
        };
        b.lanes = lanes.filter(|l| !l.is_empty()).unwrap_or_else(default_lanes);
        self.boards = vec![b];
    }

    /// Makes the settings valid: custom actions have unique ids and a name,
    /// there is at least one board, board ids are unique, and each board's
    /// lanes are valid (see `Board::normalize`).
    pub fn normalize(&mut self) {
        let mut seen_actions = std::collections::HashSet::new();
        for (n, act) in self.actions.iter_mut().enumerate() {
            act.id = act.id.trim().to_string();
            if act.id.is_empty() || seen_actions.contains(&act.id) || step::BUILTIN.contains(&act.id.as_str()) {
                act.id = (n..).map(|i| format!("action-{i}")).find(|id| !seen_actions.contains(id)).unwrap();
            }
            seen_actions.insert(act.id.clone());
            act.name = act.name.trim().to_string();
            if act.name.is_empty() {
                act.name = "Action".into();
            }
            act.url = act.url.trim().to_string();
            act.secret_header = act.secret_header.trim().to_string();
            if act.timeout_minutes == 0 {
                act.timeout_minutes = 10;
            }
        }
        if self.boards.is_empty() {
            self.boards.push(Board::default());
        }
        let mut seen_boards = std::collections::HashSet::new();
        for b in self.boards.iter_mut() {
            let mut id = board_id(&b.id);
            if id.is_empty() {
                id = board_id(&b.name);
            }
            if id.is_empty() || seen_boards.contains(&id) {
                let base = if id.is_empty() { "board".to_string() } else { id.clone() };
                // The id with its number fits in 40 characters, so the next
                // normalize keeps it as it is (`board_id` cuts at 40).
                id = (2..)
                    .map(|i| {
                        let n = format!("-{i}");
                        let head: String = base.chars().take(40 - n.len()).collect();
                        format!("{}{n}", head.trim_end_matches('-'))
                    })
                    .find(|x| !seen_boards.contains(x))
                    .unwrap();
            }
            seen_boards.insert(id.clone());
            b.id = id;
            b.normalize(&seen_actions);
        }
    }

    /// The board with this id, else the first board.
    pub fn board(&self, id: &str) -> &Board {
        self.boards.iter().find(|b| b.id == id).or(self.boards.first()).unwrap_or(&NO_BOARD)
    }

    pub fn board_mut(&mut self, id: &str) -> Option<&mut Board> {
        self.boards.iter_mut().find(|b| b.id == id)
    }

    /// The id of the first board: the board of runs and tasks from before boards.
    pub fn first_board(&self) -> String {
        self.boards.first().map_or_else(|| FIRST_BOARD.to_string(), |b| b.id.clone())
    }

    /// `id` when a board has it, else the first board's id.
    pub fn board_or_first(&self, id: &str) -> String {
        self.board(id).id.clone()
    }

    pub fn action(&self, id: &str) -> Option<&CustomAction> {
        self.actions.iter().find(|a| a.id == id)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let dir = app_config_dir();
        std::fs::create_dir_all(&dir)?;
        write_atomic(
            &config_path(),
            serde_json::to_string_pretty(self)?.as_bytes(),
        )
    }
}

pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    // A temp name for each write: two saves at the same time must not share one.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp{}-{n}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

// ---------- token storage ----------

/// Which service a token belongs to.
#[derive(Clone, Copy)]
pub enum Vault {
    Jira,
    GitLab,
    /// The secret header value of a webhook action (by action id).
    Action,
    /// The access token of the web server (Settings → App → Web access).
    Web,
    /// The token of MCP clients (bots and AI agents, see mcp.rs).
    Mcp,
}

impl Vault {
    fn service(self) -> &'static str {
        match self {
            Vault::Jira => "handoff-jira",
            Vault::GitLab => "handoff-gitlab",
            Vault::Action => "handoff-action",
            Vault::Web => "handoff-web",
            Vault::Mcp => "handoff-mcp",
        }
    }
    fn file(self, site: &str) -> PathBuf {
        app_config_dir().join(match self {
            Vault::Jira => "jira-token".to_string(),
            Vault::GitLab => "gitlab-token".to_string(),
            Vault::Web => "web-token".to_string(),
            Vault::Mcp => "mcp-token".to_string(),
            // One file per action; the id is letters, digits and dashes.
            Vault::Action => format!(
                "action-secret-{}",
                site.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>()
            ),
        })
    }
}

fn keyring_user(site: &str) -> String {
    format!("token:{}", site.trim_end_matches('/'))
}

/// Saves the token in the OS keyring. If no keyring is available, it uses a
/// file that only the user can read.
pub fn store_secret(v: Vault, site: &str, token: &str) -> anyhow::Result<()> {
    crate::debug::secret(token);
    let token_file = || v.file(site);
    let keyring_ok = keyring::Entry::new(v.service(), &keyring_user(site))
        .and_then(|e| e.set_password(token))
        .is_ok();
    if keyring_ok {
        let _ = std::fs::remove_file(token_file());
        return Ok(());
    }
    std::fs::create_dir_all(app_config_dir())?;
    std::fs::write(token_file(), token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(token_file(), std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_secret(v: Vault, site: &str) -> Option<String> {
    let token_file = || v.file(site);
    if site.is_empty() {
        return None;
    }
    if let Ok(t) =
        keyring::Entry::new(v.service(), &keyring_user(site)).and_then(|e| e.get_password())
        && !t.is_empty()
    {
        crate::debug::secret(&t);
        return Some(t);
    }
    std::fs::read_to_string(token_file())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn delete_secret(v: Vault, site: &str) {
    let token_file = || v.file(site);
    if let Ok(e) = keyring::Entry::new(v.service(), &keyring_user(site)) {
        let _ = e.delete_credential();
    }
    let _ = std::fs::remove_file(token_file());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_reuses_its_thread_only_where_it_makes_no_worktree() {
        let st = |workspace, new_thread| Stage { workspace, new_thread, ..Default::default() };
        assert!(st(Workspace::None, false).same_thread());
        assert!(st(Workspace::Ticket, false).same_thread());
        assert!(st(Workspace::Repository, false).same_thread());
        assert!(!st(Workspace::Branch, false).same_thread());
        assert!(!st(Workspace::MergeRequest, false).same_thread());
        assert!(!st(Workspace::None, true).same_thread());
    }

    #[test]
    fn moves_change_jira_only_when_the_board_says_so_or_autopilot_is_on() {
        let mut b = Board::default();
        assert_eq!(b.jira_moves, "ask");
        assert!(!b.jira_follows_moves());
        b.autopilot.pick_up = true;
        assert!(b.jira_follows_moves(), "Autopilot on: nobody answers the offer");
        b.autopilot.paused = true;
        assert!(!b.jira_follows_moves(), "paused: the user moves the cards");
        b.jira_moves = "always".into();
        assert!(b.jira_follows_moves());
        // A board saved before the setting asks.
        let old: Board = serde_json::from_str(r#"{"id":"dev","name":"Development"}"#).unwrap();
        assert_eq!(old.jira_moves, "ask");
    }

    #[test]
    fn places_follow_the_lanes() {
        let lane = |id: &str, steps: &[&str]| Lane {
            id: id.into(),
            name: id.into(),
            actions: steps.iter().map(|a| LaneStep { action: (*a).into(), ..Default::default() }).collect(),
            ..Default::default()
        };
        // A board of its own: no QA, and lane ids that mean nothing.
        let mut b = Board { lanes: vec![lane("todo-x", &[]), lane("build", &[step::START_AGENT]), lane("review", &[]), lane("ship", &[])], ..Default::default() };
        b.normalize(&Default::default());
        assert_eq!(b.automation.after_agent, to::NEXT, "the default is kept, not cleared");
        assert_eq!(b.target(&b.automation.after_agent, "build").as_deref(), Some("review"));
        assert_eq!(b.target(to::NEXT, "ship"), None, "the last lane has no next lane");
        assert_eq!(b.target(to::AGENT, "review").as_deref(), Some("build"));
        assert_eq!(b.target("", "build"), None);
        assert_eq!(b.target("gone", "build"), None);
        assert_eq!(b.qa_lane(), "");
        assert_eq!(b.done_lane(), "ship", "with no QA, the last lane is for finished work");
        // QA added to Review: the next lane after the agent starts QA, and a pass goes on to Ship.
        b.lanes[2].actions.push(LaneStep { action: step::START_QA.into(), ..Default::default() });
        assert_eq!(b.qa_lane(), "review");
        // A lane moved: the places follow, with no setting to change.
        b.lanes.swap(2, 3);
        assert_eq!(b.target(&b.automation.after_agent, "build").as_deref(), Some("ship"));
    }

    #[test]
    fn a_numbered_board_id_stays_the_same() {
        let long = "Merge requests of the platform team that wait for review";
        let mut cfg = Config { boards: vec![Board { name: long.into(), ..Default::default() }, Board { name: long.into(), ..Default::default() }], ..Default::default() };
        cfg.normalize();
        let second = cfg.boards[1].id.clone();
        assert!(second.len() <= 40 && second.ends_with("-2"), "{second}");
        assert_ne!(cfg.boards[0].id, second);
        // The first board goes: the second keeps its id, so its runs stay on it.
        cfg.boards.remove(0);
        cfg.normalize();
        assert_eq!(cfg.boards[0].id, second);
    }

    #[test]
    fn effects_stay_valid() {
        let item = |name: &str, kind: FieldKind| ResultField { name: name.into(), kind, ..Default::default() };
        let mut st = Stage {
            fields: vec![ResultField {
                name: "findings".into(),
                kind: FieldKind::List,
                items: vec![item("path", FieldKind::Text), item("at", FieldKind::Number), item("title", FieldKind::Text)],
                ..Default::default()
            }],
            outcomes: vec![Outcome { name: "changes".into(), ..Default::default() }],
            effects: vec![
                // An effect from the UI: only its kind and outcome.
                serde_json::from_str(r#"{"when":"changes","kind":"jiraIssues"}"#).unwrap(),
                Effect { when: "gone".into(), list: "nope".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        st.normalize(&[]);
        let (a, b) = (&st.effects[0], &st.effects[1]);
        assert!(a.ask, "Ask me first is on by default");
        assert_eq!((a.list.as_str(), a.file_field.as_str(), a.line_field.as_str(), a.title_field.as_str()), ("findings", "path", "at", "title"));
        assert_eq!(a.issue_type, "Bug");
        assert_ne!(a.id, b.id);
        // An unknown outcome means any outcome; an unknown list takes the first list.
        assert_eq!((b.when.as_str(), b.list.as_str()), ("", "findings"));
        // With no list field, an effect has nothing to send: it goes.
        st.fields.clear();
        st.normalize(&[]);
        assert!(st.effects.is_empty());
    }

    #[test]
    fn parallel_atomic_writes_all_land() {
        let dir = std::env::temp_dir().join(format!("pf-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("log.json");
        let handles: Vec<_> = (0..16)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || (0..20).all(|_| write_atomic(&path, format!("{i}").as_bytes()).is_ok()))
            })
            .collect();
        assert!(handles.into_iter().all(|h| h.join().unwrap()));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("log.json")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lanes_stay_valid() {
        let mut cfg = Config::default();
        let b = &mut cfg.boards[0];
        b.lanes.retain(|l| l.id != "qa");
        b.lanes.insert(1, Lane { name: "Blocked".into(), statuses: vec!["Blocked".into(), "Done".into()], ..Default::default() });
        b.lanes[3].statuses = vec!["done".into()];
        b.automation.after_pass = "gone".into();
        cfg.normalize();
        let b = &cfg.boards[0];
        let ids: Vec<_> = b.lanes.iter().map(|l| l.id.as_str()).collect();
        // A removed QA lane stays removed.
        assert_eq!(ids, ["todo", "lane-1", "inProgress", "done"]);
        // A status belongs to the first lane that lists it.
        assert_eq!(b.lane("lane-1").unwrap().statuses, ["blocked", "done"]);
        assert!(b.lane("done").unwrap().statuses.is_empty());
        assert_eq!(b.automation.after_pass, "");
        // No lane starts QA: QA moves no card.
        assert_eq!(b.qa_lane(), "");
        assert_eq!(b.agent_lane(), "inProgress");
        // A board keeps at least one lane.
        cfg.boards[0].lanes.clear();
        cfg.normalize();
        assert_eq!(cfg.boards[0].lanes.len(), 4);
    }

    #[test]
    fn lane_steps() {
        let v = r#"{"lanes":[{"id":"todo"},{"id":"inProgress","actions":[{"action":"startAgent"}]},{"id":"qa","actions":[{"action":"startQa"}]},{"id":"done"}],
            "actions":[{"id":"notes","name":"Release notes","kind":"agent"}]}"#;
        let mut cfg: Config = serde_json::from_str(v).unwrap();
        cfg.migrate();
        cfg.normalize();
        assert!(cfg.boards[0].lane("qa").unwrap().has(step::START_QA));
        // A lane with no name gets the name of its id.
        assert_eq!(cfg.boards[0].lane("todo").unwrap().name, "To Do");
        // Steps with an unknown action go; "from" keeps real lanes only.
        let done = cfg.boards[0].lanes.iter_mut().find(|l| l.id == "done").unwrap();
        done.actions = vec![
            LaneStep { action: "notes".into(), from: vec!["qa".into(), "nowhere".into(), "done".into()], ..Default::default() },
            LaneStep { action: "gone".into(), ..Default::default() },
        ];
        cfg.normalize();
        let done = cfg.boards[0].lane("done").unwrap();
        assert_eq!(done.actions.len(), 1);
        assert_eq!(done.actions[0].from, ["qa"]);
        assert_eq!(done.steps_from("qa").len(), 1);
        assert!(done.steps_from("inProgress").is_empty());
    }

    #[test]
    fn merge_switch_becomes_a_lane_step() {
        let board = |after_pass: &str| {
            let v = format!(
                r#"{{"boards":[{{"id":"dev","lanes":[{{"id":"todo"}},{{"id":"work","actions":[{{"action":"startAgent"}}]}},{{"id":"qa","actions":[{{"action":"startQa"}}]}},{{"id":"review"}},{{"id":"done"}}],
                "automation":{{"afterAgent":"@next","afterPass":"{after_pass}"}},"autopilot":{{"mergeAfterApproval":true}}}}]}}"#
            );
            let mut cfg: Config = serde_json::from_str(&v).unwrap();
            cfg.normalize();
            cfg.boards.remove(0)
        };
        let lanes_with_merge = |b: &Board| b.lanes.iter().filter(|l| l.has(step::MERGE)).map(|l| l.id.clone()).collect::<Vec<_>>();
        // The lane where a QA pass lands.
        let b = board("@next");
        assert_eq!(lanes_with_merge(&b), ["review"]);
        assert!(!b.autopilot.merge_after_approval);
        // "Stay in its lane": the QA lane.
        assert_eq!(lanes_with_merge(&board("")), ["qa"]);
        // Once: saved and read again, nothing more.
        let out = serde_json::to_string(&b).unwrap();
        assert!(!out.contains("mergeAfterApproval"));
        let mut again: Board = serde_json::from_str(&out).unwrap();
        again.normalize(&Default::default());
        assert_eq!(again, b);
        // The merge step runs for every card in its lane: no "from".
        let mut b = b;
        b.lanes[3].actions[0].from = vec!["qa".into()];
        b.normalize(&Default::default());
        assert!(b.lanes[3].actions[0].from.is_empty());
    }

    #[test]
    fn one_board_becomes_boards() {
        // A config from before boards: its settings become the Development board.
        let v = r#"{"jql":"project = ABC","lanes":[{"id":"todo"},{"id":"lane-9","name":"Blocked"},{"id":"inProgress","actions":[{"action":"startAgent"}]},{"id":"qa"},{"id":"done"}],
            "automation":{"maxRounds":4},"filter":{"updatedDays":30},"autopilot":{"pickUp":true,"maxAgents":2}}"#;
        let mut cfg: Config = serde_json::from_str(v).unwrap();
        cfg.migrate();
        cfg.normalize();
        assert_eq!(cfg.boards.len(), 1);
        let b = &cfg.boards[0];
        assert_eq!((b.id.as_str(), b.name.as_str()), (FIRST_BOARD, "Development"));
        assert!(b.lane("lane-9").is_some());
        assert_eq!(b.automation.max_rounds, 4);
        assert!(b.autopilot.pick_up);
        assert_eq!(b.autopilot.max_agents, 2);
        let out = serde_json::to_string(&cfg).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        for old in ["jql", "lanes", "automation", "filter", "autopilot"] {
            assert!(v.get(old).is_none(), "{old} is written again");
        }
        assert!(v["boards"][0].get("jql").is_none(), "boards have no query");
        // Read again: the same boards, and the old fields do not come back.
        let mut again: Config = serde_json::from_str(&out).unwrap();
        again.migrate();
        again.normalize();
        assert_eq!(again.boards, cfg.boards);
    }

    #[test]
    fn boards_stay_valid() {
        let mut cfg = Config { boards: vec![], ..Default::default() };
        cfg.normalize();
        assert_eq!(cfg.boards.len(), 1);
        cfg.boards.push(Board { id: "Dev".into(), name: " QA board ".into(), icon: "<b>".into(), lanes: vec![], ..Default::default() });
        cfg.boards.push(Board { id: "".into(), name: "Merge requests: mine!".into(), ..Default::default() });
        cfg.normalize();
        let ids: Vec<_> = cfg.boards.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["dev", "dev-2", "merge-requests-mine"]);
        let qa = &cfg.boards[1];
        assert_eq!((qa.name.as_str(), qa.icon.as_str()), ("QA board", "kanban"));
        // A board with no lanes gets the built-in lanes.
        assert_eq!(qa.lanes.len(), 4);
        assert_eq!(cfg.board("nowhere").id, "dev");
        assert_eq!(cfg.board("dev-2").name, "QA board");
    }
}
