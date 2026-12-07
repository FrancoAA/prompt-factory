//! New board → Describe it: an agent writes a board file from the user's
//! description. The file goes through the same import as "From a file", so
//! the user sees the same preview, and nothing on the new board runs by
//! itself. The agent gets the board guide (docs/board-guide.md), the Jira
//! statuses of the projects, and what is connected.

use crate::boardfile::{self, Imported, Note};
use crate::config::{Board, Config};
use crate::engine::S;
use crate::jira::StatusInfo;
use crate::t3::TurnTarget;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Mutex;

/// The board guide. The app sends it to the agent; `prompt-factory board guide` prints it.
pub const GUIDE: &str = include_str!("../docs/board-guide.md");

/// Tries for one request: the first answer, and one fix of a file that is not valid.
const TRIES: usize = 2;

/// The draft of this app: one at a time.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    /// "" (none) | running | done | failed
    pub state: String,
    pub description: String,
    /// The changes the user asked for after the first draft, oldest first.
    pub changes: Vec<String>,
    /// The Jira project keys whose statuses the agent got.
    pub projects: Vec<String>,
    pub started: String,
    /// The agent: its model, or "the default model".
    pub agent: String,
    pub thread_id: String,
    /// The T3 Code link of the agent's thread.
    pub link: String,
    /// What the agent made, in its words.
    pub summary: String,
    /// What the agent chose where the description did not say.
    pub assumptions: Vec<String>,
    /// The board file, as the agent wrote it.
    pub file: String,
    /// The board as the import makes it, with the preview notes.
    pub imported: Option<Imported>,
    pub error: String,
}

/// The draft, and whether an agent works on it now. One lock for both, so a
/// read never sees a draft that runs with no agent at work.
struct Slot {
    draft: Option<Draft>,
    running: bool,
}
static SLOT: Mutex<Slot> = Mutex::new(Slot { draft: None, running: false });

pub fn state() -> Draft {
    let slot = SLOT.lock().unwrap();
    let mut d = slot.draft.clone().unwrap_or_default();
    if d.state == "running" && !slot.running {
        d.state = "failed".into();
        d.error = "Prompt Factory stopped while the agent worked. Try again.".into();
    }
    d
}

pub fn discard() -> Result<()> {
    let mut slot = SLOT.lock().unwrap();
    if slot.running {
        bail!("The agent still works on the board. Wait until it ends.");
    }
    slot.draft = None;
    Ok(())
}

/// Starts a draft. `change`: a change to the last draft, in the same agent thread.
pub fn start(sh: &S, description: String, projects: Vec<String>, change: bool) -> Result<Draft> {
    let text = description.trim().to_string();
    if text.is_empty() {
        bail!(if change { "Write what to change." } else { "Describe the board." });
    }
    if text.chars().count() > 8000 {
        bail!("The description is too long. Keep it under 8000 characters.");
    }
    if !sh.t3.server_running() {
        bail!("T3 Code is not running. Start it, then try again.");
    }
    let mut slot = SLOT.lock().unwrap();
    if slot.running {
        bail!("The agent already works on a board. Wait until it ends.");
    }
    let before = slot.draft.clone();
    if change && before.as_ref().is_none_or(|d| d.thread_id.is_empty() || d.state != "done") {
        bail!("There is no draft to change. Describe the board first.");
    }
    let cfg = sh.config();
    let harness = cfg.agents.implement.clone();
    let mut d = if change { before.unwrap_or_default() } else { Draft::default() };
    if change {
        d.changes.push(text.clone());
        d.error.clear();
    } else {
        d.description = text.clone();
        d.projects = projects.iter().map(|p| p.trim().to_uppercase()).filter(|p| !p.is_empty()).collect();
    }
    d.state = "running".into();
    d.started = chrono::Utc::now().to_rfc3339();
    d.agent = if harness.model.is_empty() { "the default model".into() } else { harness.model.clone() };
    slot.draft = Some(d.clone());
    slot.running = true;
    drop(slot);
    let sh2 = sh.clone();
    tauri::async_runtime::spawn(async move {
        let res = run(&sh2, &text, change, harness).await;
        let mut slot = SLOT.lock().unwrap();
        let d = slot.draft.get_or_insert_with(Draft::default);
        match res {
            Ok(r) => {
                d.state = "done".into();
                d.error.clear();
                d.thread_id = r.thread_id;
                d.link = r.link;
                d.summary = r.summary;
                d.assumptions = r.assumptions;
                d.file = r.file;
                d.imported = Some(r.imported);
            }
            // A change that failed keeps the last good draft: the user can
            // try another change or make the board as it was.
            Err(e) if change && d.imported.is_some() => {
                d.state = "done".into();
                d.changes.pop();
                d.error = e.to_string();
            }
            Err(e) => {
                d.state = "failed".into();
                d.error = e.to_string();
            }
        }
        slot.running = false;
        drop(slot);
        crate::debug::log("board-draft", "finished");
        sh2.emit();
    });
    Ok(d)
}

struct Done {
    thread_id: String,
    link: String,
    summary: String,
    assumptions: Vec<String>,
    file: String,
    imported: Imported,
}

async fn run(sh: &S, text: &str, change: bool, harness: crate::config::Harness) -> Result<Done> {
    let cfg = sh.config();
    let d = SLOT.lock().unwrap().draft.clone().unwrap_or_default();
    let statuses = jira_statuses(sh, &d.projects).await;
    let mut message = if change {
        format!(
            "Change the board file that you wrote. The user asks:\n\n{text}\n\nKeep all that the user did not ask to change. Return the whole file in `board` again, with `summary` and `assumptions` for the whole board."
        )
    } else {
        first_message(&cfg, sh, text, &d.projects, &statuses)
    };
    let mut target = if change {
        TurnTarget::Send { thread_id: d.thread_id.clone() }
    } else {
        TurnTarget::Start {
            project_id: sh.t3.no_project_id()?,
            title: format!("New board: {}", head(text, 60)),
            harness,
            worktree_base: String::new(),
            branch: String::new(),
        }
    };
    let mut thread_id = d.thread_id.clone();
    for attempt in 1..=TRIES {
        let res = sh.t3.run_turn(&target, &message, &schema()).await?;
        if !res.thread_id.is_empty() {
            thread_id = res.thread_id.clone();
        }
        if res.exit_code != 0 {
            let why = if res.error.trim().is_empty() { res.reply.trim().to_string() } else { res.error.trim().to_string() };
            bail!("The agent did not finish: {}", head(&why, 400));
        }
        let out = res.output.ok_or_else(|| anyhow!("The agent gave no board."))?;
        let file = out["board"].as_str().unwrap_or_default().trim().to_string();
        match check(&cfg, &file, &statuses) {
            Ok(imported) => {
                let link = sh.t3.thread_show(&thread_id).await.map(|t| t.link).unwrap_or_default();
                return Ok(Done {
                    thread_id,
                    link,
                    summary: out["summary"].as_str().unwrap_or_default().trim().to_string(),
                    assumptions: strings(&out["assumptions"]),
                    file,
                    imported,
                });
            }
            Err(e) if attempt < TRIES && !thread_id.is_empty() => {
                crate::debug::log("board-draft", &format!("not valid, try {}: {e}", attempt + 1));
                target = TurnTarget::Send { thread_id: thread_id.clone() };
                message = format!("Prompt Factory cannot import the file: {e}\n\nFix it and return the whole file in `board` again.");
            }
            Err(e) => bail!("The agent's board is not valid: {e}"),
        }
    }
    bail!("The agent's board is not valid.")
}

/// The statuses of the projects (else of the projects of the synced tickets). Empty without Jira.
async fn jira_statuses(sh: &S, projects: &[String]) -> Vec<StatusInfo> {
    let Ok(jira) = sh.jira() else { return vec![] };
    let mut keys: Vec<String> = if projects.is_empty() {
        sh.tickets.lock().unwrap().iter().map(|t| t.project_key.clone()).collect()
    } else {
        projects.to_vec()
    };
    keys.sort();
    keys.dedup();
    if keys.is_empty() {
        return vec![];
    }
    jira.statuses(&keys).await.unwrap_or_default()
}

fn first_message(cfg: &Config, sh: &S, text: &str, projects: &[String], statuses: &[StatusInfo]) -> String {
    let mut ctx = Vec::new();
    match sh.jira() {
        Ok(_) => {
            let keys = if projects.is_empty() { "the projects of the user's tickets".to_string() } else { projects.join(", ") };
            if statuses.is_empty() {
                ctx.push(format!("Jira is connected, but Prompt Factory could not read the statuses of {keys}. Leave `statuses` and `noLane` empty, and say so in `assumptions`."));
            } else {
                let list: Vec<String> = statuses.iter().map(|s| format!("- {} (category: {})", s.name, s.category)).collect();
                ctx.push(format!("Jira is connected. The statuses of {keys} (use only these names, in lower case):\n{}", list.join("\n")));
            }
        }
        Err(_) => ctx.push("Jira is not connected: write `\"jql\": \"\"`, and leave `statuses` and `noLane` empty.".into()),
    }
    ctx.push(if sh.gitlab().is_ok() { "GitLab is connected: sources and merge request effects work.".into() } else { "GitLab is not connected. Add a GitLab source only when the user asks for merge requests, and say in `assumptions` that GitLab must be connected.".into() });
    let names: Vec<&str> = cfg.boards.iter().map(|b| b.name.as_str()).collect();
    ctx.push(format!("The user's boards now: {}. Give the new board a different name.", names.join(", ")));
    if !cfg.actions.is_empty() {
        let list: Vec<String> = cfg.actions.iter().map(|a| format!("- `{}`: {} ({:?})", a.id, a.name, a.kind)).collect();
        ctx.push(format!("The user's custom actions. A lane step can use one by its id; then copy it into the file's `actions` unchanged:\n{}", list.join("\n")));
    }
    format!(
        "Write a Prompt Factory board file for the user. Do not change files, and do not run commands: write the file only.\n\n\
         # The user's description\n\n{text}\n\n\
         # What Prompt Factory knows\n\n{}\n\n\
         # Your answer\n\n\
         - `board`: the whole board file as JSON text (`{{\"promptFactory\": \"board\", \"version\": 1, \"board\": {{...}}, \"actions\": [...]}}`).\n\
         - `summary`: two or three sentences for the user: the lanes and what happens in them.\n\
         - `assumptions`: each choice that the description did not make for you, in one short sentence. Empty when there is none.\n\
         The user reads `summary` and `assumptions` in the app: use the names that the app shows (lane, stage and status names; \"no lane\"), never the field names of the file.\n\n\
         # The board guide\n\n{GUIDE}",
        ctx.join("\n\n")
    )
}

/// Reads the file as the import does, and adds notes about its Jira statuses.
pub fn check(cfg: &Config, file: &str, statuses: &[StatusInfo]) -> Result<Imported> {
    if file.is_empty() {
        bail!("The board file is empty.");
    }
    let mut imported = boardfile::import(cfg, file)?;
    imported.notes.extend(status_notes(&imported.board, statuses));
    Ok(imported)
}

/// Statuses that Jira does not have, and statuses that the board does not place.
fn status_notes(b: &Board, statuses: &[StatusInfo]) -> Vec<Note> {
    if statuses.is_empty() {
        return vec![];
    }
    let known = |s: &str| statuses.iter().any(|x| x.name.eq_ignore_ascii_case(s));
    let mut notes = Vec::new();
    let named: Vec<&String> = b.lanes.iter().flat_map(|l| l.statuses.iter()).chain(b.no_lane.iter()).collect();
    let drops = b.lanes.iter().map(|l| &l.drop_status).filter(|s| !s.is_empty());
    let mut unknown: Vec<&str> = named.iter().copied().chain(drops).filter(|s| !known(s)).map(|s| s.as_str()).collect();
    unknown.sort_unstable_by_key(|s| s.to_lowercase());
    unknown.dedup_by_key(|s| s.to_lowercase());
    if !unknown.is_empty() {
        notes.push(Note { warn: true, text: format!("Jira has no status {}. Fix the lanes in Settings → Lanes after you make the board.", quoted(&unknown)), code: String::new() });
    }
    let open: Vec<&str> = statuses
        .iter()
        .filter(|s| !named.iter().any(|n| n.eq_ignore_ascii_case(&s.name)))
        .map(|s| s.name.as_str())
        .collect();
    if !open.is_empty() {
        notes.push(Note { warn: false, text: format!("No lane has {}. Choose their lanes in Settings → Lanes.", quoted(&open)), code: String::new() });
    }
    let mut closing: Vec<&str> = b
        .lanes
        .iter()
        .flat_map(|l| {
            let settable = |s: &&String| !l.view_only.iter().any(|v| v.eq_ignore_ascii_case(s));
            l.statuses.iter().chain(std::iter::once(&l.drop_status)).filter(|s| !s.is_empty()).filter(settable)
        })
        .filter(|s| statuses.iter().any(|x| x.name.eq_ignore_ascii_case(s) && x.category == "done"))
        .map(|s| s.as_str())
        .collect();
    closing.sort_unstable_by_key(|s| s.to_lowercase());
    closing.dedup_by_key(|s| s.to_lowercase());
    if !closing.is_empty() {
        notes.push(Note { warn: true, text: format!("A move on this board can close a ticket: {}.", quoted(&closing)), code: String::new() });
    }
    notes
}

fn quoted(list: &[&str]) -> String {
    list.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", ")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn head(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out.replace('\n', " ")
}

fn schema() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["board", "summary", "assumptions"],
        "properties": {
            "board": s("The whole board file as JSON text."),
            "summary": s("Two or three sentences for the user: the lanes and what happens in them."),
            "assumptions": { "type": "array", "items": s("A choice that the description did not make, in one short sentence.") }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, cat: &str) -> StatusInfo {
        StatusInfo { name: name.into(), category: cat.into() }
    }

    #[test]
    fn the_guide_example_files_import() {
        let cfg = Config::default();
        for t in [include_str!("../templates/mr-review.json"), include_str!("../templates/exploratory-testing.json")] {
            assert!(check(&cfg, t, &[]).is_ok());
        }
        assert!(check(&cfg, "", &[]).is_err());
        assert!(check(&cfg, "{\"board\": {}}", &[]).is_err());
    }

    #[test]
    fn notes_name_wrong_open_and_closing_statuses() {
        let cfg = Config::default();
        let file = r#"{"promptFactory":"board","version":1,"board":{"name":"Triage","jql":"project = AP",
            "lanes":[{"id":"new","name":"New","statuses":["to do","in triage"]},
                     {"id":"done","name":"Done","statuses":["done","closed"],"viewOnly":["closed"]}]}}"#;
        let statuses = [st("To Do", "new"), st("In Triage", "indeterminate"), st("Done", "done"), st("Closed", "done"), st("Blocked", "indeterminate")];
        let notes = check(&cfg, file, &statuses).unwrap().notes;
        let text: Vec<&str> = notes.iter().map(|n| n.text.as_str()).collect();
        assert!(text.iter().any(|t| t.starts_with("No lane has \"Blocked\"")), "{text:?}");
        assert!(text.iter().any(|t| t == &"A move on this board can close a ticket: \"done\"."), "{text:?}");
        // A drop status closes a ticket too, unless the lane only shows it.
        let drop = r#"{"promptFactory":"board","version":1,"board":{"name":"D","lanes":[{"id":"a","name":"A","statuses":["to do"],"dropStatus":"Closed"},
            {"id":"b","name":"B","statuses":["done"],"viewOnly":["done"],"dropStatus":"Done"}]}}"#;
        let notes = check(&cfg, drop, &statuses).unwrap().notes;
        let text: Vec<&str> = notes.iter().map(|n| n.text.as_str()).collect();
        assert!(text.iter().any(|t| t == &"A move on this board can close a ticket: \"Closed\"."), "{text:?}");
        let wrong = r#"{"promptFactory":"board","version":1,"board":{"name":"X","lanes":[{"id":"a","name":"A","statuses":["in qa"]}]}}"#;
        let notes = check(&cfg, wrong, &statuses).unwrap().notes;
        assert!(notes.iter().any(|n| n.warn && n.text.starts_with("Jira has no status \"in qa\"")));
    }

    #[test]
    fn the_message_has_the_statuses_and_the_guide() {
        assert!(GUIDE.contains("\"promptFactory\": \"board\""));
        assert!(schema()["required"].as_array().unwrap().len() == 3);
    }
}
