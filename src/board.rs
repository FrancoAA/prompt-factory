//! The board: T3 Code's threads as cards.
//!
//! A lane is a fact, the state of the thread (`lane`). The app never stores a
//! lane. A drag is an order to the agent or to T3 Code (orders.rs), and the
//! card moves when T3 Code says that the state changed.

use crate::app::{A, Data, Link};
use crate::gitlab::MrInfo;
use crate::starts;
use crate::store::json_list;
use crate::t3::Mcp;
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Between two reads of the thread list.
const EVERY: Duration = Duration::from_secs(3);
/// The token lasts 30 minutes (`t3::TTL`): a new session before that.
const SESSION: Duration = Duration::from_secs(25 * 60);
/// A settled thread stays in Done for this long.
const DONE_DAYS: i64 = 7;
const DONE_CARDS: usize = 30;
/// The settled threads change only with an order or in T3 Code itself.
const DONE_EVERY: Duration = Duration::from_secs(120);
const MR_EVERY: Duration = Duration::from_secs(60);
/// How long an order shows on the card before T3 Code tells the new state.
const ORDER: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Working,
    Needs,
    Check,
    Mr,
    Done,
}

/// What the thread waits for, or how it ended. It chooses the lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// A start that waits for a free agent.
    Queued,
    Running,
    /// The agent waits for a background task or another thread.
    Waiting,
    /// It waits for the user: an answer or an approval.
    Asks,
    Failed,
    Stopped,
    Finished,
    Open,
    Settled,
}

impl State {
    pub fn lane(self) -> Lane {
        match self {
            State::Queued | State::Running | State::Waiting => Lane::Working,
            State::Asks | State::Failed => Lane::Needs,
            State::Stopped | State::Finished => Lane::Check,
            State::Open => Lane::Mr,
            State::Settled => Lane::Done,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub title: String,
    pub root: String,
    pub is_git: bool,
    /// T3 Code's "No project": each thread gets its own empty folder.
    pub scratch: bool,
}

/// An open pull or merge request of a thread.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    pub repository: String,
    pub number: u64,
    pub url: String,
    pub state: String,
}

/// One thread of T3 Code's list.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub id: String,
    pub project: String,
    pub title: String,
    pub link: String,
    pub status: String,
    pub provider: String,
    pub run: String,
    pub prs: Vec<Pr>,
    pub pr_count: u64,
    pub settled_at: String,
    pub asks: bool,
    pub blocked: bool,
    pub items: u64,
    pub created: String,
    pub updated: String,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn prs(v: &Value) -> Vec<Pr> {
    json_list(v)
        .map(|p| Pr { repository: text(&p["repository"]), number: p["number"].as_u64().unwrap_or(0), url: text(&p["url"]), state: text(&p["state"]) })
        .filter(|p| p.number > 0)
        .collect()
}

impl Row {
    /// None: not a card. Subagents are part of their parent's work.
    pub fn from(v: &Value) -> Option<Row> {
        let yes = |k: &str| v[k].as_bool() == Some(true);
        if v["relationshipToParent"].as_str() == Some("subagent") || yes("readOnly") || yes("archived") || yes("snoozed") {
            return None;
        }
        Some(Row {
            id: text(&v["threadId"]),
            project: text(&v["projectId"]),
            title: text(&v["title"]),
            link: text(&v["link"]),
            status: text(&v["status"]),
            provider: text(&v["providerInstanceId"]),
            run: text(&v["latestRunId"]),
            prs: prs(&v["pullRequests"]).into_iter().filter(|p| p.state != "merged" && p.state != "closed").collect(),
            pr_count: v["pullRequestCount"].as_u64().unwrap_or(0),
            settled_at: text(&v["settledAt"]),
            asks: yes("waitingForInput"),
            blocked: yes("blockedOnThreadWait") || json_list(&v["pendingBackgroundTasks"]).next().is_some(),
            items: v["itemCount"].as_u64().unwrap_or(0),
            created: text(&v["createdAt"]),
            updated: text(&v["updatedAt"]),
        })
    }

    pub fn state(&self) -> State {
        if !self.settled_at.is_empty() {
            return State::Settled;
        }
        match self.status.as_str() {
            _ if self.asks => State::Asks,
            "waiting" => State::Asks,
            "preparing" | "queued" | "starting" | "running" => State::Running,
            _ if self.blocked => State::Waiting,
            "failed" => State::Failed,
            _ if !self.prs.is_empty() => State::Open,
            "interrupted" | "cancelled" => State::Stopped,
            _ => State::Finished,
        }
    }

    /// Changes when the card must be read again.
    fn stamp(&self) -> String {
        format!("{:?} {} {} {}", self.state(), self.updated, self.items, self.settled_at)
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Opt {
    pub label: String,
    pub description: String,
}

/// The question that a thread waits on. With no text: T3 Code asks for
/// something that only its own window can answer (an approval, or many questions).
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub text: String,
    pub options: Vec<Opt>,
    /// How many questions it asks at the same time.
    pub count: usize,
}

/// What the list does not have, read for each card when it changes.
#[derive(Debug, Clone, Default)]
pub struct Detail {
    stamp: String,
    /// The last step, the last message or the error.
    line: String,
    /// When the run started (Working) or ended.
    since: String,
    question: Option<Question>,
    /// Done: all merge requests of the thread, with their state.
    prs: Vec<Pr>,
}

/// One card of the page.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    /// The thread id. For a start that has no thread yet: the start's id.
    pub id: String,
    /// The same from the queue to Done.
    pub uid: String,
    pub lane: Lane,
    pub state: State,
    /// The Jira ticket. Empty: none.
    pub key: String,
    pub url: String,
    pub kind: String,
    pub title: String,
    pub project: String,
    pub provider: String,
    pub link: String,
    pub since: String,
    pub line: String,
    pub question: Option<Question>,
    pub prs: Vec<CardPr>,
    /// Done: every merge request is merged.
    pub merged: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPr {
    #[serde(flatten)]
    pub pr: Pr,
    pub info: Option<MrInfo>,
}

/// What T3 Code and GitLab said last.
#[derive(Default)]
pub struct Live {
    pub ready: bool,
    pub error: String,
    pub projects: Vec<Project>,
    pub jira_projects: Vec<String>,
    pub open: Vec<Row>,
    pub done: Vec<Row>,
    done_at: Option<Instant>,
    details: HashMap<String, Detail>,
    /// GitLab's state of a merge request, by its link.
    pub mrs: HashMap<String, (Instant, Option<MrInfo>)>,
    /// Orders that T3 Code did not show yet: the text, when, and the row's stamp at that time.
    orders: HashMap<String, (String, Instant, String)>,
}

/// The ticket key at the start of a title, and the rest. Only for the known
/// Jira projects: "UTF-8 bug" is not a ticket.
pub fn split_title<'a>(title: &'a str, projects: &[String]) -> (String, &'a str) {
    let end = title.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).unwrap_or(title.len());
    let (head, rest) = title.split_at(end);
    let known = head.rsplit_once('-').is_some_and(|(p, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && projects.iter().any(|x| x == p));
    let rest = rest.trim_start_matches([':', ' ', '-', '–', '—', '·']);
    if known { (head.to_string(), if rest.is_empty() { title } else { rest }) } else { (String::new(), title) }
}

impl Live {
    /// All cards, the newest change first. The queue is after them, in its own order.
    pub fn cards(&self, data: &Data, site: &str) -> Vec<Card> {
        let known: HashSet<&str> = self.open.iter().chain(&self.done).map(|r| r.id.as_str()).collect();
        let mut out: Vec<Card> = self.open.iter().chain(&self.done).map(|r| self.card(r, data.links.get(&r.id), site)).collect();
        out.extend(data.starts.iter().filter(|s| s.thread.is_empty() || !known.contains(s.thread.as_str())).map(starts::Start::card));
        out.sort_by(|a, b| {
            let queued = |c: &Card| c.state == State::Queued;
            queued(a).cmp(&queued(b)).then_with(|| if queued(a) { std::cmp::Ordering::Equal } else { b.since.cmp(&a.since) })
        });
        out
    }

    fn card(&self, r: &Row, link: Option<&Link>, site: &str) -> Card {
        let none = Detail::default();
        let d = self.details.get(&r.id).unwrap_or(&none);
        let mut state = r.state();
        let mut line = d.line.clone();
        let mut since = if d.since.is_empty() { r.updated.clone() } else { d.since.clone() };
        if let Some((text, at, stamp)) = self.orders.get(&r.id)
            && at.elapsed() < ORDER
            && *stamp == r.stamp()
        {
            (state, line, since) = (State::Running, text.clone(), crate::app::now());
        }
        let (key, title) = split_title(&r.title, &self.jira_projects);
        let (key, url) = match link {
            Some(l) => (l.key.clone(), l.url.clone()),
            None if key.is_empty() || site.is_empty() => (key, String::new()),
            None => (key.clone(), format!("{site}/browse/{key}")),
        };
        // T3 Code can give the thread another title: then its title says more than the ticket's.
        let title = match link {
            Some(l) if !l.key.is_empty() => r.title.strip_prefix(&l.key).map_or(r.title.as_str(), |t| t.trim_start_matches([':', ' '])).to_string(),
            _ => title.to_string(),
        };
        let all = if state == State::Settled { &d.prs } else { &r.prs };
        Card {
            id: r.id.clone(),
            uid: link.map(|l| l.start.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| r.id.clone()),
            lane: state.lane(),
            state,
            key,
            url,
            kind: link.map(|l| l.kind.clone()).unwrap_or_default(),
            title,
            project: r.project.clone(),
            provider: r.provider.clone(),
            link: r.link.clone(),
            since,
            line,
            question: if state == State::Asks { d.question.clone().or_else(|| Some(Question::default())) } else { None },
            merged: state == State::Settled && !all.is_empty() && all.iter().all(|p| p.state == "merged"),
            prs: all.iter().map(|p| CardPr { pr: p.clone(), info: self.mrs.get(&p.url).and_then(|m| m.1.clone()) }).collect(),
        }
    }

    /// The agents of this app that work now: its threads in Working, and the starts on their way.
    pub fn busy(&self, data: &Data) -> u32 {
        let threads = self.open.iter().filter(|r| data.links.contains_key(&r.id) && r.state().lane() == Lane::Working).count();
        let known = |id: &str| self.open.iter().any(|r| r.id == id);
        let starting = data.starts.iter().filter(|s| s.state == starts::Phase::Starting && !known(&s.thread)).count();
        (threads + starting) as u32
    }
}

// ---------------------------------------------------------------- reading T3 Code

/// The MCP session for all reads. Only one call at a time.
#[derive(Default)]
pub struct Reader(tokio::sync::Mutex<Option<(Mcp, Instant)>>);

impl Reader {
    async fn lock(&self, app: &A) -> Result<Session<'_>> {
        let mut slot = self.0.lock().await;
        if slot.as_ref().is_none_or(|(_, at)| at.elapsed() > SESSION) {
            if let Some((old, _)) = slot.take() {
                tokio::spawn(old.close());
            }
            *slot = Some((app.t3.mcp().await?, Instant::now()));
        }
        Ok(Session(slot))
    }

    /// Ends the session, when the app closes or T3 Code restarted.
    pub async fn close(&self) {
        if let Some((m, _)) = self.0.lock().await.take() {
            m.close().await;
        }
    }
}

struct Session<'a>(tokio::sync::MutexGuard<'a, Option<(Mcp, Instant)>>);

impl Session<'_> {
    async fn tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let (mcp, _) = self.0.as_mut().context("No session with T3 Code")?;
        mcp.tool(name, args).await
    }

    /// All pages of a list.
    async fn pages(&mut self, name: &str, args: Value, field: &str) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut args = args;
        for _ in 0..20 {
            let v = self.tool(name, args.clone()).await?;
            out.extend(json_list(&v[field]).cloned());
            if v["nextCursor"].is_null() {
                break;
            }
            args["cursor"] = v["nextCursor"].clone();
        }
        Ok(out)
    }
}

/// Reads T3 Code again and again, for as long as the app runs.
pub async fn watch(app: A) {
    let mut first = true;
    loop {
        let wait = match refresh(&app).await {
            Ok(()) => {
                if first {
                    starts::recover(&app);
                    first = false;
                }
                starts::sweep(&app);
                starts::pump(&app);
                EVERY
            }
            Err(e) => {
                let offline = !app.t3.server_running();
                app.live.lock().unwrap().error = if offline { "T3 Code is not running. Start it, and the board comes back.".into() } else { format!("{e:#}") };
                app.emit();
                app.reader.close().await;
                EVERY * 2
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = app.wake.notified() => {}
        }
    }
}

/// Reads the threads, then what is new on their cards.
pub async fn refresh(app: &A) -> Result<()> {
    let mut t3 = app.reader.lock(app).await?;
    let open = t3.pages("t3_thread_list", json!({ "allProjects": true, "settled": false, "snoozed": false, "limit": 100 }), "threads").await?;
    let open: Vec<Row> = open.iter().filter_map(Row::from).collect();
    let (gone, no_projects) = {
        let live = app.live.lock().unwrap();
        let ids: HashSet<&str> = open.iter().map(|r| r.id.as_str()).collect();
        let gone = live.open.iter().any(|r| !ids.contains(r.id.as_str()));
        (gone || live.done_at.is_none_or(|t| t.elapsed() > DONE_EVERY), open.iter().any(|r| !live.projects.iter().any(|p| p.id == r.project)) || live.done_at.is_none())
    };
    if no_projects || gone {
        let list = t3.pages("t3_project_list", json!({}), "projects").await?;
        app.live.lock().unwrap().projects = projects(&list, &app.t3.scratch());
    }
    let done = if gone { Some(t3.pages("t3_thread_list", json!({ "allProjects": true, "settled": true, "limit": 100 }), "threads").await?) } else { None };
    {
        let mut live = app.live.lock().unwrap();
        live.open = open;
        if let Some(d) = done {
            live.done = recent(d.iter().filter_map(Row::from).collect(), chrono::Utc::now());
            live.done_at = Some(Instant::now());
        }
        // A thread that the user took out of Done is in the open list now.
        let ids: HashSet<String> = live.open.iter().map(|r| r.id.clone()).collect();
        live.done.retain(|r| !ids.contains(&r.id));
        live.ready = true;
        live.error.clear();
    }
    app.emit();

    let mut changed: Vec<Row> = {
        let live = app.live.lock().unwrap();
        live.open.iter().chain(&live.done).filter(|r| live.details.get(&r.id).is_none_or(|d| d.stamp != r.stamp())).cloned().collect()
    };
    // With many threads this takes some seconds: first the ones that work or wait for the user.
    changed.sort_by_key(|r| r.state().lane());
    for (n, r) in changed.into_iter().enumerate() {
        if n > 0 && n % 10 == 0 {
            app.emit();
        }
        match detail(app, &mut t3, &r).await {
            Ok(d) => {
                app.live.lock().unwrap().details.insert(r.id.clone(), d);
            }
            Err(e) => crate::debug::error("board", &format!("Cannot read \"{}\": {e:#}", r.title)),
        }
    }
    drop(t3);
    {
        let mut live = app.live.lock().unwrap();
        let ids: HashSet<String> = live.open.iter().chain(&live.done).map(|r| r.id.clone()).collect();
        live.details.retain(|id, _| ids.contains(id));
        live.orders.retain(|_, (_, at, _)| at.elapsed() < ORDER);
    }
    app.emit();
    read_mrs(app);
    crate::orders::close_merged(app);
    Ok(())
}

/// The next refresh reads the settled threads too.
pub fn read_done(app: &A) {
    app.live.lock().unwrap().done_at = None;
}

/// Shows an order on the card until T3 Code shows the new state.
pub fn ordered(app: &A, thread: &str, text: &str) {
    let mut live = app.live.lock().unwrap();
    if let Some(stamp) = live.open.iter().chain(&live.done).find(|r| r.id == thread).map(Row::stamp) {
        live.orders.insert(thread.to_string(), (text.to_string(), Instant::now(), stamp));
    }
    drop(live);
    app.emit();
}

fn projects(list: &[Value], scratch: &std::path::Path) -> Vec<Project> {
    list.iter()
        .filter(|p| p["archivedAt"].is_null() && p["deletedAt"].is_null())
        .map(|p| {
            let root = text(&p["workspaceRoot"]);
            Project { id: text(&p["id"]), title: text(&p["title"]), is_git: std::path::Path::new(&root).join(".git").exists(), scratch: std::path::Path::new(&root) == scratch, root }
        })
        .collect()
}

/// The threads that were settled in the last days, the newest first.
fn recent(mut rows: Vec<Row>, now: chrono::DateTime<chrono::Utc>) -> Vec<Row> {
    let old = now - chrono::Duration::days(DONE_DAYS);
    rows.retain(|r| chrono::DateTime::parse_from_rfc3339(&r.settled_at).is_ok_and(|t| t > old));
    rows.sort_by(|a, b| b.settled_at.cmp(&a.settled_at));
    rows.truncate(DONE_CARDS);
    rows
}

/// Reads what the card shows for the thread's state.
async fn detail(app: &A, t3: &mut Session<'_>, r: &Row) -> Result<Detail> {
    let state = r.state();
    let mut d = Detail { stamp: r.stamp(), ..Default::default() };
    if state == State::Settled {
        d.since = r.settled_at.clone();
        if r.pr_count > 0 {
            d.prs = prs(&app.t3.show(&r.id).await?["thread"]["pullRequests"]);
        }
        return Ok(d);
    }
    let view = if state.lane() == Lane::Working { "activity" } else { "messages" };
    let v = t3.tool("t3_thread_read", json!({ "threadId": r.id, "view": view, "limit": 4, "maxCharsPerItem": 2000 })).await?;
    let run = json_list(&v["recentRuns"]).find(|x| x["runId"].as_str() == Some(&r.run)).unwrap_or(&Value::Null);
    let root = v["thread"]["worktreePath"].as_str().unwrap_or_default();
    let mut items = json_list(&v["items"]).rev();
    if state.lane() == Lane::Working {
        d.since = text(if run["startedAt"].is_string() { &run["startedAt"] } else { &run["requestedAt"] });
        d.line = items.find_map(|i| step(i, root)).unwrap_or_default();
        return Ok(d);
    }
    d.since = text(&run["completedAt"]);
    let last = items.find(|i| i["type"].as_str() == Some("assistant_message")).map(|i| plain(i["text"].as_str().unwrap_or_default())).unwrap_or_default();
    match state {
        State::Asks => {
            let list = t3.tool("t3_pending_request", json!({ "action": "list", "threadId": r.id })).await?;
            if let Some(id) = json_list(&list["requestIds"]).find_map(Value::as_str) {
                d.question = Some(question(&t3.tool("t3_pending_request", json!({ "action": "read", "threadId": r.id, "requestId": id })).await?));
            }
            d.since.clear();
        }
        State::Failed => {
            let error = app.t3.show(&r.id).await.map(|v| text(&v["error"])).unwrap_or_default();
            d.line = [plain(&error), last].into_iter().find(|s| !s.is_empty()).unwrap_or_else(|| "The run failed.".into());
        }
        _ => d.line = last,
    }
    Ok(d)
}

fn question(v: &Value) -> Question {
    let list: Vec<&Value> = json_list(&v["questions"]).collect();
    let [q] = list[..] else { return Question { count: list.len(), ..Default::default() } };
    let words = [&q["question"], &q["header"]].into_iter().find_map(|x| x.as_str().filter(|s| !s.trim().is_empty())).unwrap_or("The agent asks a question.");
    // Many choices at the same time: T3 Code's own form does that.
    let many = q["multiSelect"].as_bool() == Some(true);
    let options = json_list(&q["options"]).filter(|_| !many).map(|o| Opt { label: text(&o["label"]), description: text(&o["description"]) }).filter(|o| !o.label.is_empty()).collect();
    Question { text: words.trim().to_string(), options, count: 1 }
}

/// Asks GitLab for the state of the open merge requests, each about once a minute.
fn read_mrs(app: &A) {
    let Some(gl) = app.gitlab() else { return };
    let due: Vec<Pr> = {
        let mut live = app.live.lock().unwrap();
        let urls: Vec<Pr> = live.open.iter().flat_map(|r| r.prs.clone()).filter(|p| gl.has(&p.url)).collect();
        live.mrs.retain(|u, _| urls.iter().any(|p| p.url == *u));
        let due: Vec<Pr> = urls.into_iter().filter(|p| live.mrs.get(&p.url).is_none_or(|(at, _)| at.elapsed() > MR_EVERY)).collect();
        for p in &due {
            let old = live.mrs.get(&p.url).and_then(|m| m.1.clone());
            live.mrs.insert(p.url.clone(), (Instant::now(), old));
        }
        due
    };
    if due.is_empty() {
        return;
    }
    let app = app.clone();
    tokio::spawn(async move {
        for p in due {
            if let Ok(info) = gl.mr(&p.repository, p.number).await
                && let Some(m) = app.live.lock().unwrap().mrs.get_mut(&p.url)
            {
                m.1 = Some(info);
            }
        }
        app.emit();
    });
}

// ---------------------------------------------------------------- texts

/// One step of the agent as a line: "Ran cargo test". None: not a step to show.
fn step(it: &Value, root: &str) -> Option<String> {
    let s = |k: &str| it[k].as_str().unwrap_or_default();
    let first = s("text").lines().next().unwrap_or_default();
    match s("type") {
        "user_message" => Some("Reads the message".into()),
        "assistant_message" => Some(plain(s("text"))).filter(|t| !t.is_empty()),
        "reasoning" => None,
        "command_execution" if !s("title").is_empty() => Some(s("title").to_string()),
        "command_execution" => Some(join("Ran", first.trim_start_matches("$ "), root)),
        "file_change" => Some(join("Changed", first, root)),
        "dynamic_tool" => tool(s("text"), root),
        // Data for T3 Code itself, for example a checkpoint.
        _ if s("title").is_empty() && first.starts_with(['[', '{']) => None,
        other => Some(join(if s("title").is_empty() { other } else { s("title") }, first, root)),
    }
}

/// A tool call: `{"toolName": …, "input": {…}}`. T3 Code cuts a long one, so this reads the fields that are there.
fn tool(text: &str, root: &str) -> Option<String> {
    let arg = |k: &str| field(text, k).unwrap_or_default();
    let name = field(text, "toolName")?;
    let (verb, target) = match name.as_str() {
        "ToolSearch" | "TodoWrite" => return None,
        "Read" => ("Read", arg("file_path")),
        "Edit" | "MultiEdit" | "NotebookEdit" => ("Edited", arg("file_path")),
        "Write" => ("Wrote", arg("file_path")),
        // The agent's own words for the command.
        "Bash" => match arg("description") {
            d if d.is_empty() => ("Ran", arg("command")),
            d => return Some(cut(&d, 120)),
        },
        "Grep" | "Glob" => ("Searched", arg("pattern")),
        "WebSearch" => ("Searched the web:", arg("query")),
        "WebFetch" => ("Read", arg("url")),
        "Agent" | "Task" => ("Started a subagent:", arg("description")),
        n => (n.rsplit("__").next().unwrap_or(n), String::new()),
    };
    Some(join(verb, &target, root))
}

/// The text value of a JSON field, also when the JSON ends in the middle.
fn field(json: &str, name: &str) -> Option<String> {
    let rest = json.split_once(&format!("\"{name}\""))?.1.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut escaped = false;
    let end = rest.find(|c| {
        let end = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        end
    });
    let raw = &rest[..end.unwrap_or(rest.len())];
    // A cut can leave half of an escape at the end.
    (0..=6).filter_map(|n| raw.get(..raw.len().checked_sub(n)?)).find_map(|x| serde_json::from_str(&format!("\"{x}\"")).ok())
}

/// The verb and its target on one line, with paths in the worktree relative to it.
fn join(verb: &str, target: &str, root: &str) -> String {
    let mut t = target.lines().next().unwrap_or_default().trim().to_string();
    if !root.is_empty() {
        t = t.replace(&format!("{}/", root.trim_end_matches('/')), "");
    }
    if let Some(home) = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).filter(|h| h.len() > 1) {
        t = t.replace(&home, "~");
    }
    cut(&format!("{verb} {t}"), 120)
}

/// The first text of a Markdown message, with no marks, for the card. A
/// heading counts only when there is no other text.
fn plain(md: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut heading = "";
    let mut code = false;
    for l in md.lines() {
        let l = l.trim();
        if l.starts_with("```") {
            code = !code;
            continue;
        }
        if code || l.is_empty() || l.chars().all(|c| "-=|: *_".contains(c)) {
            if !out.is_empty() && !code {
                break;
            }
            continue;
        }
        if l.starts_with('#') && out.is_empty() {
            heading = if heading.is_empty() { l.trim_start_matches(['#', ' ']) } else { heading };
            continue;
        }
        out.push(l.trim_start_matches(['>', ' ']).trim_start_matches("- ").trim_start_matches("* ").replace(['`', '*'], ""));
    }
    cut(&if out.is_empty() { links(heading) } else { links(&out.join(" ")) }, 220)
}

/// `[words](link)` becomes `words`.
fn links(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let words = after.split_once("](").and_then(|(w, tail)| Some((w, tail.split_once(')')?.1)));
        match words {
            Some((w, tail)) if !w.contains('[') => {
                out.push_str(&rest[..i]);
                out.push_str(w);
                rest = tail;
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = after;
            }
        }
    }
    out + rest
}

fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max - 1).collect::<String>().trim_end().to_string() + "…" }
}

/// By thread id, for the tests of other modules.
#[cfg(test)]
pub fn live(rows: Vec<Row>) -> Live {
    Live { ready: true, open: rows, ..Default::default() }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn row(v: Value) -> Row {
        let mut base = json!({ "threadId": "t1", "projectId": "p1", "title": "PAY-7: Fix the total", "status": "completed", "itemCount": 3, "updatedAt": "2026-12-01T10:00:00Z", "settledAt": null });
        for (k, x) in v.as_object().unwrap() {
            base[k] = x.clone();
        }
        Row::from(&base).unwrap()
    }
    fn lane(v: Value) -> Lane {
        row(v).state().lane()
    }

    #[test]
    fn the_state_of_the_thread_chooses_the_lane() {
        let pr = json!([{ "host": "h", "repository": "g/a", "number": 4, "url": "u", "state": "open" }]);
        for s in ["preparing", "queued", "starting", "running"] {
            assert_eq!(lane(json!({ "status": s })), Lane::Working);
            assert_eq!(lane(json!({ "status": s, "pullRequests": pr })), Lane::Working, "it works on its merge request");
        }
        assert_eq!(lane(json!({ "status": "waiting" })), Lane::Needs);
        assert_eq!(lane(json!({ "status": "running", "waitingForInput": true })), Lane::Needs, "a question stops the run");
        assert_eq!(lane(json!({ "status": "failed" })), Lane::Needs);
        assert_eq!(lane(json!({ "status": "failed", "pullRequests": pr })), Lane::Needs);
        assert_eq!(lane(json!({ "status": "completed" })), Lane::Check);
        assert_eq!(lane(json!({ "status": "idle" })), Lane::Check);
        assert_eq!(row(json!({ "status": "interrupted" })).state(), State::Stopped);
        assert_eq!(lane(json!({ "status": "completed", "pullRequests": pr })), Lane::Mr);
        assert_eq!(lane(json!({ "status": "completed", "pullRequests": [{ "number": 4, "state": "merged" }] })), Lane::Check, "a merged one is not open");
        assert_eq!(row(json!({ "pendingBackgroundTasks": [{ "id": 1 }] })).state(), State::Waiting);
        assert_eq!(row(json!({ "blockedOnThreadWait": true })).state(), State::Waiting);
        assert_eq!(lane(json!({ "status": "running", "settledAt": "2026-12-01T10:00:00Z" })), Lane::Done);
    }

    #[test]
    fn some_threads_are_not_cards() {
        for x in [json!({ "relationshipToParent": "subagent" }), json!({ "readOnly": true }), json!({ "archived": true }), json!({ "snoozed": true })] {
            assert!(Row::from(&x).is_none(), "{x}");
        }
        assert!(Row::from(&json!({ "threadId": "a", "parentThreadId": "b", "relationshipToParent": "fork" })).is_some());
    }

    #[test]
    fn done_has_only_the_last_days() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-29T12:00:00Z").unwrap().to_utc();
        let at = |id: &str, t: &str| Row { id: id.into(), settled_at: t.into(), ..Default::default() };
        let r = recent(vec![at("old", "2026-12-20T12:00:00Z"), at("a", "2026-12-27T12:00:00Z"), at("b", "2026-12-29T09:00:00Z"), at("bad", "")], now);
        assert_eq!(r.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }

    #[test]
    fn a_title_can_name_a_ticket() {
        let p = ["PAY".to_string()];
        assert_eq!(split_title("PAY-7: Fix the total", &p), ("PAY-7".into(), "Fix the total"));
        assert_eq!(split_title("PAY-7 Fix", &p), ("PAY-7".into(), "Fix"));
        assert_eq!(split_title("PAY-7", &p), ("PAY-7".into(), "PAY-7"));
        for t in ["UTF-8 bug", "PAY-x", "Fix PAY-7", "PAY-7a b", ""] {
            assert_eq!(split_title(t, &p), (String::new(), t));
        }
    }

    #[test]
    fn cards_know_their_ticket() {
        let mut l = live(vec![row(json!({})), row(json!({ "threadId": "t2", "title": "PAY-9 Other", "updatedAt": "2026-12-02T10:00:00Z" })), row(json!({ "threadId": "t3", "title": "Why is it slow?" }))]);
        l.jira_projects = vec!["PAY".into()];
        let mut data = Data::default();
        data.links.insert("t1".into(), Link { key: "PAY-7".into(), title: "Fix the total".into(), url: "https://j/browse/PAY-7".into(), kind: "Bug".into(), start: "s1".into(), ..Default::default() });
        let c = l.cards(&data, "https://j");
        let get = |id: &str| c.iter().find(|x| x.id == id).unwrap();
        assert_eq!(c[0].id, "t2", "the newest change first");
        assert_eq!((get("t1").uid.as_str(), get("t1").title.as_str(), get("t1").kind.as_str()), ("s1", "Fix the total", "Bug"));
        assert_eq!((get("t2").key.as_str(), get("t2").title.as_str(), get("t2").url.as_str()), ("PAY-9", "Other", "https://j/browse/PAY-9"));
        assert_eq!((get("t3").key.as_str(), get("t3").title.as_str()), ("", "Why is it slow?"));
    }

    #[test]
    fn an_order_shows_until_t3_code_answers() {
        let mut l = live(vec![row(json!({}))]);
        let data = Data::default();
        l.orders.insert("t1".into(), ("Reads your message".into(), Instant::now(), l.open[0].stamp()));
        let c = &l.cards(&data, "")[0];
        assert_eq!((c.lane, c.line.as_str()), (Lane::Working, "Reads your message"));
        l.open[0].updated = "later".into();
        assert_eq!(l.cards(&data, "")[0].lane, Lane::Check, "T3 Code has a newer state");
    }

    #[test]
    fn questions() {
        let q = json!({ "id": "q", "header": "Sessions", "question": "Can I sign everybody out?", "options": [{ "label": "Sign out", "description": "Simple." }, { "label": "Keep" }] });
        let one = question(&json!({ "questions": [q] }));
        assert_eq!((one.text.as_str(), one.count, one.options.len(), one.options[0].label.as_str()), ("Can I sign everybody out?", 1, 2, "Sign out"));
        let two = question(&json!({ "questions": [q, q] }));
        assert_eq!((two.text.as_str(), two.count), ("", 2), "T3 Code's window answers more than one");
        let mut many = q.clone();
        many["multiSelect"] = json!(true);
        assert!(question(&json!({ "questions": [many] })).options.is_empty());
    }

    #[test]
    fn steps_are_one_line() {
        let s = |v: Value| step(&v, "/w/app");
        assert_eq!(s(json!({ "type": "command_execution", "text": "$ cargo test\nok" })).unwrap(), "Ran cargo test");
        assert_eq!(s(json!({ "type": "file_change", "text": "/w/app/src/a.rs\nChanged." })).unwrap(), "Changed src/a.rs");
        assert_eq!(s(json!({ "type": "dynamic_tool", "text": "{\"toolName\":\"Edit\",\"input\":{\"file_path\":\"/w/app/src/b.rs\"}}" })).unwrap(), "Edited src/b.rs");
        assert_eq!(s(json!({ "type": "dynamic_tool", "text": "{\"toolName\": \"mcp__t3__t3_thread_read\", \"input\": {\"threadId\": \"abc\", \"x\": " })).unwrap(), "t3_thread_read");
        let bash = r#"{"toolName":"Bash","input":{"command":"cd /w/app && rg \"a b\" src\nls","description":"Find the callers"#;
        assert_eq!(s(json!({ "type": "dynamic_tool", "text": bash })).unwrap(), "Find the callers");
        assert_eq!(s(json!({ "type": "dynamic_tool", "text": bash.split("\\nls").next().unwrap() })).unwrap(), "Ran cd /w/app && rg \"a b\" src", "cut in the command");
        assert!(s(json!({ "type": "reasoning", "text": "Hmm" })).is_none());
        assert!(s(json!({ "type": "checkpoint", "text": "[]" })).is_none());
        assert!(s(json!({ "type": "dynamic_tool", "text": "{\"toolName\":\"TodoWrite\"}" })).is_none());
    }

    #[test]
    fn a_message_loses_its_marks() {
        assert_eq!((plain("## Result\n\nFixed it."), plain("## Done")), ("Fixed it.".into(), "Done".into()));
        assert_eq!(plain("**Fixed** the `total` in [a.rs](/x/a.rs:1).\nTests pass.\n\n- more"), "Fixed the total in a.rs. Tests pass.");
        assert_eq!(plain("```\ncode\n```\nText"), "Text");
        assert_eq!(plain("a [b] c"), "a [b] c");
        assert!(plain(&"word ".repeat(100)).ends_with('…'));
    }
}
