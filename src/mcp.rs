//! MCP for bots and AI agents (Settings → App → Web access).
//!
//! `POST /mcp` on the web server (web.rs) speaks MCP: JSON-RPC 2.0 over the
//! Streamable HTTP transport, with JSON answers only (no server-sent stream,
//! so `GET /mcp` is 405). Each request needs the MCP token as
//! `Authorization: Bearer …`. It is not the browsers' access token: it opens
//! only the tools below, not the board, the settings or the agents.
//!
//! A bot adds local tasks and Jira tickets, and reads the state of any card.
//! It moves a card, and answers its agent, only when a bot made the task
//! (`Task::bot`) or added the Jira ticket (`Shared::added_by`). It comments only
//! on tasks. A Jira ticket that is on the board already stays where it is.
//! A card that a bot puts in Autopilot's lane starts an agent, as a card
//! that a person puts there does.
//!
//! `initialize` gives a session id (`Mcp-Session-Id`). It only names the bot
//! (the client's name) in the tasks, comments and Settings. A request with no
//! or an unknown session id still works: the bot is then "bot".

use crate::config::{self, Board, Config, Vault};
use crate::engine::{BoardTicket, Phase, Run, S, Snapshot};
use crate::web::{is_json, random_hex};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The keyring entry of the token.
const TOKEN_ID: &str = "mcp";
static TOKEN: Mutex<String> = Mutex::new(String::new());

/// The MCP versions this server speaks, newest first.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const SESSION: &str = "mcp-session-id";
/// The name of a bot with no session.
const NO_NAME: &str = "bot";
/// At most this many sessions are kept; the oldest go first.
const MAX_SESSIONS: usize = 200;
const DAY: Duration = Duration::from_secs(24 * 3600);

struct Session {
    bot: String,
    seen: Instant,
}

/// Session id → the bot. In memory only: a restart forgets them.
static SESSIONS: Mutex<Option<HashMap<String, Session>>> = Mutex::new(None);
/// The last tool call: when (RFC 3339), and the bot.
static LAST: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn token() -> String {
    TOKEN.lock().unwrap().clone()
}

pub fn load_or_make_token() -> anyhow::Result<()> {
    if let Some(t) = config::load_secret(Vault::Mcp, TOKEN_ID) {
        *TOKEN.lock().unwrap() = t;
        return Ok(());
    }
    new_token()
}

/// Makes a new MCP token. Bots with the old one stop until they get the new one.
pub fn new_token() -> anyhow::Result<()> {
    let t = format!("pfm_{}", random_hex(32)?);
    config::store_secret(Vault::Mcp, TOKEN_ID, &t)?;
    *TOKEN.lock().unwrap() = t;
    SESSIONS.lock().unwrap().take();
    Ok(())
}

/// What Settings shows: the bots that called in the last 24 hours, and the last call.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calls {
    pub bots: Vec<String>,
    /// RFC 3339. Empty: no call since the app started.
    pub last: String,
    pub last_bot: String,
}

pub fn calls() -> Calls {
    let mut bots: Vec<String> = SESSIONS
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.values().filter(|s| s.seen.elapsed() < DAY).map(|s| s.bot.clone()).collect())
        .unwrap_or_default();
    bots.sort();
    bots.dedup();
    let (last, last_bot) = LAST.lock().unwrap().clone().unwrap_or_default();
    Calls { bots, last, last_bot }
}

/// The bot of the request's session, and a new "last seen" for it.
fn bot_of(h: &HeaderMap) -> String {
    let id = h.get(SESSION).and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut all = SESSIONS.lock().unwrap();
    match all.as_mut().and_then(|m| m.get_mut(id)) {
        Some(s) => {
            s.seen = Instant::now();
            s.bot.clone()
        }
        None => NO_NAME.into(),
    }
}

fn new_session(bot: &str) -> Option<String> {
    let id = random_hex(16).ok()?;
    let mut all = SESSIONS.lock().unwrap();
    let m = all.get_or_insert_with(HashMap::new);
    while m.len() >= MAX_SESSIONS {
        let Some(old) = m.iter().min_by_key(|(_, s)| s.seen).map(|(k, _)| k.clone()) else { break };
        m.remove(&old);
    }
    m.insert(id.clone(), Session { bot: bot.to_string(), seen: Instant::now() });
    Some(id)
}

/// A client name for tasks and comments: short, one line, no marks.
fn clean_name(name: &str) -> String {
    let s: String = name.chars().filter(|c| c.is_alphanumeric() || " ._-".contains(*c)).take(40).collect();
    let s = s.trim();
    if s.is_empty() { NO_NAME.into() } else { s.to_string() }
}

/// `Authorization: Bearer <MCP token>`.
fn allowed(h: &HeaderMap) -> bool {
    let t = token();
    !t.is_empty()
        && h.get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|v| v.len() == t.len() && v.bytes().zip(t.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0)
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        "Send the MCP token of Prompt Factory as Authorization: Bearer <token>.",
    )
        .into_response()
}

pub async fn no_stream() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST, DELETE")], "This server sends no event stream.").into_response()
}

pub async fn end_session(headers: HeaderMap) -> Response {
    if !allowed(&headers) {
        return unauthorized();
    }
    if let Some(id) = headers.get(SESSION).and_then(|v| v.to_str().ok())
        && let Some(m) = SESSIONS.lock().unwrap().as_mut()
    {
        m.remove(id);
    }
    StatusCode::OK.into_response()
}

pub async fn post(State(sh): State<S>, headers: HeaderMap, body: Bytes) -> Response {
    if !allowed(&headers) {
        return unauthorized();
    }
    if !is_json(&headers) {
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "Send JSON.").into_response();
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return Json(error(Value::Null, -32700, &format!("Bad JSON: {e}"))).into_response(),
    };
    let bot = bot_of(&headers);
    let mut session = None;
    let out = match msg {
        Value::Array(list) if !list.is_empty() => {
            let mut outs = Vec::new();
            for m in list {
                if let Some(o) = one(&sh, &bot, m, &mut session).await {
                    outs.push(o);
                }
            }
            (!outs.is_empty()).then_some(Value::Array(outs))
        }
        m => one(&sh, &bot, m, &mut session).await,
    };
    let mut res = match out {
        Some(v) => Json(v).into_response(),
        // Only notifications and responses: nothing to answer.
        None => StatusCode::ACCEPTED.into_response(),
    };
    if let Some(id) = session
        && let Ok(v) = HeaderValue::from_str(&id)
    {
        res.headers_mut().insert(SESSION, v);
    }
    res
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn result(id: Value, r: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": r })
}

/// One JSON-RPC message. None: a notification or a response (no answer).
async fn one(sh: &S, bot: &str, m: Value, session: &mut Option<String>) -> Option<Value> {
    let Some(method) = m.get("method").and_then(Value::as_str) else {
        // A response to a request of ours (we send none), or not JSON-RPC.
        return (m.get("result").is_none() && m.get("error").is_none())
            .then(|| error(m.get("id").cloned().unwrap_or(Value::Null), -32600, "Not a JSON-RPC request."));
    };
    let id = m.get("id").cloned()?;
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let name = params.pointer("/clientInfo/name").and_then(Value::as_str).unwrap_or(NO_NAME);
            *session = new_session(&clean_name(name));
            result(id, initialize(&params))
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            if !TOOLS.iter().any(|t| t.0 == name) {
                return Some(error(id, -32602, &format!("There is no tool \"{name}\".")));
            }
            *LAST.lock().unwrap() = Some((crate::actions::now(), bot.to_string()));
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            result(id, call(sh, bot, name, &args).await)
        }
        // Optional MCP features that this server does not have: empty lists.
        "resources/list" => result(id, json!({ "resources": [] })),
        "resources/templates/list" => result(id, json!({ "resourceTemplates": [] })),
        "prompts/list" => result(id, json!({ "prompts": [] })),
        _ => error(id, -32601, &format!("There is no method \"{method}\".")),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
    let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "prompt-factory", "title": "Prompt Factory", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Prompt Factory is a kanban board that hands tasks to coding agents. Use list_boards to see the boards and lanes, \
add_jira_tickets to add tickets that are in Jira, create_task to add a task that is not in Jira, and get_task or list_tasks to follow them. \
A card in a lane with \"autopilot\": true starts an agent. \
You can move a card and answer its agent only when a bot made the task or added the Jira ticket.",
    })
}

// ---------- tools ----------

/// Name, description, input schema, read only.
const TOOLS: [(&str, &str, &str, bool); 8] = [
    (
        "list_boards",
        "The boards and their lanes, and where a new task goes when you name no board or lane. A lane with \"autopilot\": true starts an agent on each task in it.",
        r#"{"type":"object","properties":{}}"#,
        true,
    ),
    (
        "create_task",
        "Adds a new local task to a board. Not for a ticket that is in Jira: use add_jira_tickets for that. The description is Markdown; the agent reads it as the task. Returns the task, with its key (for example PF-12).",
        r#"{"type":"object","properties":{
            "title":{"type":"string","description":"One line."},
            "description":{"type":"string","description":"Markdown: what to do, and how to know that it is done."},
            "type":{"type":"string","enum":["Task","Bug","Story"]},
            "priority":{"type":"string","enum":["Highest","High","Medium","Low","Lowest"]},
            "labels":{"type":"array","items":{"type":"string"}},
            "board":{"type":"string","description":"Board id or name. Empty: the default board."},
            "lane":{"type":"string","description":"Lane id or name. Empty: the default lane."}
        },"required":["title"]}"#,
        false,
    ),
    (
        "add_jira_tickets",
        "Adds tickets that are in Jira to a board, by key or link. The card is the Jira ticket itself, not a copy. You can then move the card and answer its agent. A ticket that the board has already stays in its lane. Returns the cards.",
        r#"{"type":"object","properties":{
            "tickets":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":50,"description":"Jira keys or links, for example ABC-123."},
            "board":{"type":"string","description":"Board id or name. Empty: the default board."},
            "lane":{"type":"string","description":"Lane id or name. Empty: the lane of the ticket's Jira status. With a lane, the ticket's status in Jira can change too, as for a move by a person."}
        },"required":["tickets"]}"#,
        false,
    ),
    (
        "get_task",
        "A card on a board (a task, or a Jira ticket): its lane, the state of its agent, its question, its merge request and, for a task, its comments. \"madeBy\" is the bot that made the task or added the Jira ticket; empty: a person did.",
        r#"{"type":"object","properties":{
            "key":{"type":"string","description":"For example PF-12."},
            "board":{"type":"string","description":"Board id or name, for a ticket on two boards. Empty: the first board that has it."}
        },"required":["key"]}"#,
        true,
    ),
    (
        "list_tasks",
        "The tasks that bots made and the Jira tickets that bots added, newest first, with their lane and agent state.",
        r#"{"type":"object","properties":{
            "board":{"type":"string","description":"Board id or name. Empty: all boards."},
            "lane":{"type":"string","description":"Lane id or name. Empty: all lanes."}
        }}"#,
        true,
    ),
    (
        "move_task",
        "Moves a task that a bot made, or a Jira ticket that a bot added, to a different lane of its board. A move to a lane with \"autopilot\": true starts an agent. The lane's steps run, and the ticket's status in Jira can change, as for a move by a person. \"problem\" in the answer says why Jira did not follow.",
        r#"{"type":"object","properties":{
            "key":{"type":"string"},
            "lane":{"type":"string","description":"Lane id or name."},
            "board":{"type":"string","description":"Board id or name, for a ticket on two boards."}
        },"required":["key","lane"]}"#,
        false,
    ),
    (
        "comment_task",
        "Adds a comment to a task that a bot made (not to a Jira ticket). Comments do not go to the agent.",
        r#"{"type":"object","properties":{
            "key":{"type":"string"},
            "text":{"type":"string","description":"Markdown."}
        },"required":["key","text"]}"#,
        false,
    ),
    (
        "answer_question",
        "Answers the question of the agent of a task that a bot made, or of a Jira ticket that a bot added. get_task shows the question.",
        r#"{"type":"object","properties":{
            "key":{"type":"string"},
            "text":{"type":"string","description":"The answer."}
        },"required":["key","text"]}"#,
        false,
    ),
];

fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, description, schema, read_only)| {
            json!({
                "name": name,
                "description": description,
                "inputSchema": serde_json::from_str::<Value>(schema).expect("tool schema"),
                "annotations": { "readOnlyHint": read_only, "destructiveHint": false, "openWorldHint": false },
            })
        })
        .collect()
}

/// A tool's result: its JSON as text and as structured content, or an error text.
async fn call(sh: &S, bot: &str, name: &str, args: &Value) -> Value {
    let out = match name {
        "list_boards" => Ok(list_boards(&sh.config())),
        "create_task" => create_task(sh, bot, args),
        "add_jira_tickets" => add_jira_tickets(sh, bot, args).await,
        "get_task" => get_task(sh, args),
        "list_tasks" => list_tasks(sh, args),
        "move_task" => move_task(sh, args).await,
        "comment_task" => comment_task(sh, bot, args),
        "answer_question" => answer_question(sh, bot, args).await,
        _ => Err(format!("There is no tool \"{name}\".")),
    };
    match out {
        Ok(v) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
            "structuredContent": v,
            "isError": false,
        }),
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    }
}

fn arg(args: &Value, name: &str) -> String {
    args.get(name).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn need(args: &Value, name: &str) -> Result<String, String> {
    let v = arg(args, name);
    if v.is_empty() { Err(format!("Give \"{name}\".")) } else { Ok(v) }
}

/// The board of this id or name. Empty: the default board of bots.
fn find_board<'a>(cfg: &'a Config, want: &str) -> Result<&'a Board, String> {
    if want.is_empty() {
        return cfg.boards.first().map(|_| cfg.board(&cfg.web.mcp_board)).ok_or_else(|| "There is no board.".to_string());
    }
    cfg.boards
        .iter()
        .find(|b| b.id == want)
        .or_else(|| cfg.boards.iter().find(|b| b.name.trim().eq_ignore_ascii_case(want)))
        .ok_or_else(|| format!("There is no board \"{want}\". The boards: {}.", cfg.boards.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ")))
}

/// The lane id of this id or name. Empty: the default lane of bots (on the
/// default board), else the board's first lane.
fn find_lane(cfg: &Config, b: &Board, want: &str) -> Result<String, String> {
    if want.is_empty() {
        let default = (b.id == cfg.board(&cfg.web.mcp_board).id).then(|| b.lane(&cfg.web.mcp_lane)).flatten();
        return default.or(b.lanes.first()).map(|l| l.id.clone()).ok_or_else(|| "The board has no lanes.".to_string());
    }
    b.lanes
        .iter()
        .find(|l| l.id == want)
        .or_else(|| b.lanes.iter().find(|l| l.name.trim().eq_ignore_ascii_case(want)))
        .map(|l| l.id.clone())
        .ok_or_else(|| format!("{} has no lane \"{want}\". Its lanes: {}.", b.name, b.lanes.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", ")))
}

/// The lane that Autopilot starts agents from, when it does.
fn autopilot_lane(b: &Board) -> String {
    let a = &b.autopilot;
    if a.pick_up && !a.paused { crate::autopilot::from_lane(b) } else { String::new() }
}

fn list_boards(cfg: &Config) -> Value {
    let default = cfg.boards.first().map(|_| cfg.board(&cfg.web.mcp_board));
    let boards: Vec<Value> = cfg
        .boards
        .iter()
        .map(|b| {
            let ap = autopilot_lane(b);
            json!({
                "id": b.id,
                "name": b.name,
                "lanes": b.lanes.iter().map(|l| json!({ "id": l.id, "name": l.name, "autopilot": !ap.is_empty() && l.id == ap })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let lane = default.and_then(|b| find_lane(cfg, b, "").ok()).unwrap_or_default();
    json!({ "boards": boards, "defaultBoard": default.map(|b| b.id.clone()).unwrap_or_default(), "defaultLane": lane })
}

fn create_task(sh: &S, bot: &str, args: &Value) -> Result<Value, String> {
    let title = need(args, "title")?;
    let cfg = sh.config();
    let b = find_board(&cfg, &arg(args, "board"))?;
    let lane = find_lane(&cfg, b, &arg(args, "lane"))?;
    let labels = args
        .get("labels")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let fields = crate::tasks::TaskFields {
        summary: title,
        description: args.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
        issue_type: arg(args, "type"),
        priority: arg(args, "priority"),
        labels,
        lane: lane.clone(),
        board: b.id.clone(),
    };
    let key = crate::tasks::create_by(sh, &fields, bot).map_err(|e| e.to_string())?;
    // As for a card that a person puts in Autopilot's lane: Autopilot looks at once.
    crate::autopilot::moved_by_hand(sh, &b.id, &key, &lane, "");
    get_task(sh, &json!({ "key": key }))
}

/// The keys and links of `tickets`: a list, or one text.
fn tickets_text(args: &Value) -> String {
    match args.get("tickets") {
        Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

async fn add_jira_tickets(sh: &S, bot: &str, args: &Value) -> Result<Value, String> {
    let text = tickets_text(args);
    if text.trim().is_empty() {
        return Err("Give \"tickets\": Jira keys or links.".into());
    }
    let cfg = sh.config();
    let b = find_board(&cfg, &arg(args, "board"))?;
    // No lane: the lane of the Jira status, so Jira does not change.
    let lane = match arg(args, "lane") {
        l if l.is_empty() => l,
        l => find_lane(&cfg, b, &l)?,
    };
    let out = crate::adding::add(sh, &b.id, &text, &lane, Some(bot)).await.map_err(|e| format!("{e:#}"))?;
    if out.added.is_empty() && out.already.is_empty() {
        return Err(format!("Jira did not give {}. The key is wrong, the user of Prompt Factory cannot see the ticket, or Jira does not answer.", out.missing.join(", ")));
    }
    if !lane.is_empty() {
        // As for a new task: Autopilot looks at once.
        for key in &out.added {
            crate::autopilot::moved_by_hand(sh, &b.id, key, &lane, "");
        }
    }
    let cards = |keys: &[String]| -> Vec<Value> { keys.iter().filter_map(|k| get_task(sh, &json!({ "key": k, "board": b.id })).ok()).collect() };
    Ok(json!({ "added": cards(&out.added), "alreadyOnBoard": cards(&out.already), "notFound": out.missing, "problems": out.problems }))
}

fn phase_text(p: Phase) -> &'static str {
    match p {
        Phase::Implementing => "The agent works.",
        Phase::NeedsInput => "The agent asks a question.",
        Phase::ImplDone => "The agent finished.",
        Phase::Qa => "The QA agent checks the work.",
        Phase::Passed => "QA passed.",
        Phase::NeedsYou => "QA failed too many times. A person must decide.",
        Phase::Failed => "The agent run failed.",
        Phase::Stopped => "A person stopped the agent.",
    }
}

fn agent_json(r: &Run) -> Value {
    let asks = r.phase == Phase::NeedsInput;
    let summary = if r.qa_summary.is_empty() { &r.impl_summary } else { &r.qa_summary };
    json!({
        "state": r.phase,
        "text": phase_text(r.phase),
        "since": r.phase_since,
        "question": if asks { r.question.as_str() } else { "" },
        "branch": r.branch,
        "summary": summary,
        "findings": r.findings,
    })
}

/// A card for a bot. `full`: also the comments of a task.
fn card_json(sh: &S, snap: &Snapshot, cfg: &Config, t: &BoardTicket, full: bool) -> Value {
    let b = cfg.board(&t.board);
    let lane = b.lane(&t.column).map(|l| l.name.as_str()).unwrap_or("");
    let mr = snap.mrs.get(&t.ticket.key).map(|m| {
        json!({ "url": m.web_url, "title": m.title, "state": m.state, "draft": m.draft, "pipeline": m.pipeline_status })
    });
    let mut v = json!({
        "key": t.ticket.key,
        "title": t.ticket.summary,
        "board": { "id": b.id, "name": b.name },
        "lane": { "id": t.column, "name": lane },
        "type": t.ticket.issue_type,
        "priority": t.ticket.priority,
        "labels": t.ticket.labels,
        "jira": !t.ticket.local,
        "url": t.ticket.url,
        "madeBy": card_bot(sh, &t.board, &t.ticket.key).unwrap_or_default(),
        "created": t.ticket.created,
        "updated": t.ticket.updated,
        "agent": snap.runs.get(&t.ticket.key).map(agent_json),
        "mergeRequest": mr,
    });
    if full && t.ticket.local {
        v["description"] = json!(t.ticket.description);
        v["comments"] = crate::tasks::comments(sh, &t.ticket.key, 20)
            .iter()
            .map(|c| json!({ "author": c.author, "created": c.created, "text": c.body }))
            .collect();
    }
    v
}

/// The bot that made the task, or added the Jira ticket to the board. None: a person did.
fn card_bot(sh: &S, board: &str, key: &str) -> Option<String> {
    let task = sh.tasks.lock().unwrap().tasks.iter().find(|t| t.key == key).map(|t| t.bot.clone());
    match task {
        Some(bot) => Some(bot).filter(|b| !b.is_empty()),
        None => sh.added_by(board, key),
    }
}

fn get_task(sh: &S, args: &Value) -> Result<Value, String> {
    let key = need(args, "key")?;
    let cfg = sh.config();
    let board = arg(args, "board");
    let board = if board.is_empty() { None } else { Some(find_board(&cfg, &board)?.id.clone()) };
    let snap = sh.snapshot();
    let t = snap
        .tickets
        .iter()
        .find(|t| t.ticket.key.eq_ignore_ascii_case(&key) && board.as_ref().is_none_or(|b| *b == t.board))
        .ok_or_else(|| format!("No board has {key}."))?;
    Ok(card_json(sh, &snap, &cfg, t, true))
}

fn list_tasks(sh: &S, args: &Value) -> Result<Value, String> {
    let cfg = sh.config();
    let board = arg(args, "board");
    let board = if board.is_empty() { None } else { Some(find_board(&cfg, &board)?) };
    let lane = match (board, arg(args, "lane")) {
        (_, l) if l.is_empty() => None,
        (Some(b), l) => Some(find_lane(&cfg, b, &l)?),
        (None, _) => return Err("Give \"board\" with \"lane\".".into()),
    };
    let snap = sh.snapshot();
    let mut list: Vec<&BoardTicket> = snap
        .tickets
        .iter()
        .filter(|t| card_bot(sh, &t.board, &t.ticket.key).is_some())
        .filter(|t| board.is_none_or(|b| b.id == t.board) && lane.as_ref().is_none_or(|l| *l == t.column))
        .collect();
    list.sort_by(|a, b| b.ticket.created.cmp(&a.ticket.created));
    let tasks: Vec<Value> = list.into_iter().map(|t| card_json(sh, &snap, &cfg, t, false)).collect();
    Ok(json!({ "tasks": tasks }))
}

const BOT_CARDS: &str = "A bot can change only the tasks that a bot made and the Jira tickets that a bot added.";

/// The board and the key of a card that a bot can change. `board`: an id or a
/// name; empty: the only board where the card is a bot's.
fn bot_card(sh: &S, key: &str, board: &str) -> Result<(Board, String), String> {
    let cfg = sh.config();
    let on = if board.is_empty() { None } else { Some(find_board(&cfg, board)?) };
    let cards: Vec<(String, String)> = sh
        .snapshot()
        .tickets
        .into_iter()
        .filter(|t| t.ticket.key.eq_ignore_ascii_case(key) && on.is_none_or(|b| b.id == t.board))
        .map(|t| (t.board, t.ticket.key))
        .collect();
    if cards.is_empty() {
        return Err(on.map_or_else(|| format!("No board has {key}."), |b| format!("{} does not have {key}.", b.name)));
    }
    let mine: Vec<&(String, String)> = cards.iter().filter(|(b, k)| card_bot(sh, b, k).is_some()).collect();
    match mine[..] {
        [] => Err(format!("A person put {} on the board. {BOT_CARDS}", cards[0].1)),
        [(b, k)] => Ok((cfg.board(b).clone(), k.clone())),
        _ => Err(format!("Give \"board\": {} is on {}.", cards[0].1, mine.iter().map(|(b, _)| cfg.board(b).name.as_str()).collect::<Vec<_>>().join(" and "))),
    }
}

async fn move_task(sh: &S, args: &Value) -> Result<Value, String> {
    let (b, key) = bot_card(sh, &need(args, "key")?, &arg(args, "board"))?;
    let lane = find_lane(&sh.config(), &b, &need(args, "lane")?)?;
    let problem = crate::engine::enter_lane(sh, &b.id, &key, &lane).await.map_err(|e| format!("{e:#}"))?;
    crate::autopilot::moved_by_hand(sh, &b.id, &key, &lane, "");
    sh.emit();
    let mut card = get_task(sh, &json!({ "key": key, "board": b.id }))?;
    // Why Jira did not follow the card.
    if let Some(p) = problem {
        card["problem"] = json!(p);
    }
    Ok(card)
}

fn comment_task(sh: &S, bot: &str, args: &Value) -> Result<Value, String> {
    let (_, key) = bot_card(sh, &need(args, "key")?, "")?;
    if !sh.is_local(&key) {
        return Err(format!("{key} is a Jira ticket. A bot can comment only on the tasks that a bot made."));
    }
    let text = need(args, "text")?;
    let c = crate::tasks::add_comment_by(sh, &key, &text, format!("{bot} (bot)"), format!("bot:{bot}")).map_err(|e| e.to_string())?;
    Ok(json!({ "key": key, "comment": { "author": c.author, "created": c.created, "text": c.body } }))
}

async fn answer_question(sh: &S, bot: &str, args: &Value) -> Result<Value, String> {
    let key = need(args, "key")?;
    // The agent of a Jira ticket works for one board: there, the card must be a bot's.
    let run = sh.get_run(&key.to_ascii_uppercase()).filter(|r| !sh.is_local(&r.key));
    let on = run.map(|r| sh.config().board_or_first(&r.board)).unwrap_or_default();
    let (b, key) = bot_card(sh, &key, &on)?;
    let text = need(args, "text")?;
    if !sh.get_run(&key).is_some_and(|r| r.phase == Phase::NeedsInput) {
        return Err(format!("The agent of {key} asks no question now."));
    }
    crate::engine::send_answer(sh, &key, &text, &format!("{bot} (bot) answered"), &text)
        .await
        .map_err(|e| format!("{e:#}"))?;
    sh.emit();
    get_task(sh, &json!({ "key": key, "board": b.id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c: Config = serde_json::from_value(json!({})).unwrap();
        c.normalize();
        c
    }

    #[test]
    fn the_version_is_the_clients_when_known() {
        let r = initialize(&json!({ "protocolVersion": "2025-03-26" }));
        assert_eq!(r["protocolVersion"], "2025-03-26");
        let r = initialize(&json!({ "protocolVersion": "1999-01-01" }));
        assert_eq!(r["protocolVersion"], VERSIONS[0]);
        assert_eq!(r["serverInfo"]["name"], "prompt-factory");
    }

    #[test]
    fn each_tool_has_a_good_schema() {
        let t = tools();
        assert_eq!(t.len(), TOOLS.len());
        for x in &t {
            assert_eq!(x["inputSchema"]["type"], "object", "{}", x["name"]);
        }
    }

    #[test]
    fn tickets_are_a_list_or_one_text() {
        assert_eq!(tickets_text(&json!({ "tickets": ["AP-1", "https://acme.atlassian.net/browse/AP-2", 3] })), "AP-1 https://acme.atlassian.net/browse/AP-2");
        assert_eq!(tickets_text(&json!({ "tickets": "AP-1, AP-2" })), "AP-1, AP-2");
        assert_eq!(tickets_text(&json!({})), "");
    }

    #[test]
    fn names_are_short_and_plain() {
        assert_eq!(clean_name("claude-code"), "claude-code");
        assert_eq!(clean_name("<b>evil</b>\nname"), "bevilbname");
        assert_eq!(clean_name("  "), "bot");
        assert_eq!(clean_name(&"x".repeat(99)).len(), 40);
    }

    #[test]
    fn boards_and_lanes_by_id_or_name() {
        let mut c = cfg();
        let b = c.boards[0].clone();
        let (first, second) = (b.lanes[0].clone(), b.lanes[1].clone());
        assert_eq!(find_board(&c, "").unwrap().id, b.id);
        assert_eq!(find_board(&c, &b.name.to_uppercase()).unwrap().id, b.id);
        assert!(find_board(&c, "nope").unwrap_err().contains(&b.name));
        assert_eq!(find_lane(&c, &b, "").unwrap(), first.id);
        assert_eq!(find_lane(&c, &b, &second.name.to_lowercase()).unwrap(), second.id);
        assert!(find_lane(&c, &b, "nope").is_err());
        // The default lane of bots.
        c.web.mcp_board = b.id.clone();
        c.web.mcp_lane = second.id.clone();
        assert_eq!(find_lane(&c, &b, "").unwrap(), second.id);
        // A lane that is gone: the first lane.
        c.web.mcp_lane = "gone".into();
        assert_eq!(find_lane(&c, &b, "").unwrap(), first.id);
        let l = list_boards(&c);
        assert_eq!(l["defaultBoard"], json!(b.id));
        assert_eq!(l["defaultLane"], json!(first.id));
    }

    #[test]
    fn autopilot_marks_its_lane() {
        let mut c = cfg();
        let b = &mut c.boards[0];
        let lane = b.add_up_next();
        assert!(b.board_only(&lane));
        b.autopilot.from_lane = lane.clone();
        b.autopilot.pick_up = true;
        b.autopilot.paused = false;
        let l = list_boards(&c);
        let marked: Vec<&Value> = l["boards"][0]["lanes"].as_array().unwrap().iter().filter(|x| x["autopilot"] == true).collect();
        assert_eq!(marked.len(), 1);
        assert_eq!(marked[0]["id"], json!(lane));
        c.boards[0].autopilot.paused = true;
        assert!(list_boards(&c)["boards"][0]["lanes"].as_array().unwrap().iter().all(|x| x["autopilot"] == false));
    }
}
