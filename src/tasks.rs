//! Local tasks: tasks that live only in Prompt Factory, with no Jira ticket.
//!
//! A local task works like a Jira ticket on the board: agents, QA, merge
//! requests and stats use it by its key (PF-1, PF-2). Its lane is the lane
//! where the user (or the agent pipeline) put it; there is no status to map.
//! Each task is on one board (a task from before boards: the first board).
//! The tasks are kept in `tasks.json` in the app data folder.

use crate::actions::now;
use crate::config::{Config, app_data_dir, write_atomic};
use crate::engine::S;
use crate::jira::{Comment, Details, Ticket};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Task {
    pub key: String,
    pub summary: String,
    /// Markdown. The agents read it as the ticket's description.
    pub description: String,
    pub issue_type: String,
    pub priority: String,
    pub labels: Vec<String>,
    /// The board id. Empty or gone: the first board.
    pub board: String,
    /// The lane id on that board.
    pub lane: String,
    pub created: String,
    pub updated: String,
    pub comments: Vec<Comment>,
    /// The board source that made the card (see sources.rs). Empty: the user made it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// The merge request of a card from a GitLab source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mr: Option<crate::gitlab::MergeRequest>,
    /// The bot that made the task over MCP (its client name, see mcp.rs).
    /// Empty: a person made it. A bot can change only the tasks of bots.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Store {
    /// The number of the last task made. Numbers are never used again.
    pub last: u32,
    pub tasks: Vec<Task>,
    /// Merge request cards that the user removed: their sources do not add them again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dismissed: Vec<Dismissed>,
}

/// A merge request card that the user took off its board. It goes from the
/// list when no source of the board finds the merge request (see sources.rs).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Dismissed {
    pub board: String,
    pub key: String,
}

impl Store {
    pub fn is_dismissed(&self, board: &str, key: &str) -> bool {
        self.dismissed.iter().any(|d| d.board == board && d.key == key)
    }
}

/// The fields of a new task, or the new fields of a task.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskFields {
    pub summary: String,
    pub description: String,
    pub issue_type: String,
    pub priority: String,
    pub labels: Vec<String>,
    /// The lane of a new task. Empty: the first lane.
    pub lane: String,
    /// The board of a new task. Empty: the first board.
    pub board: String,
}

/// The issue types and priorities a local task can have.
pub const TYPES: [&str; 3] = ["Task", "Bug", "Story"];
pub const PRIORITIES: [&str; 5] = ["Highest", "High", "Medium", "Low", "Lowest"];

fn path() -> std::path::PathBuf {
    app_data_dir().join("tasks.json")
}

pub fn load() -> Store {
    crate::store::load_json(&path())
}

fn save(store: &Store) -> Result<()> {
    std::fs::create_dir_all(app_data_dir())?;
    write_atomic(&path(), serde_json::to_string_pretty(store)?.as_bytes())
}

/// The board ticket of a task. Its status is its lane's name; the status
/// category comes from the lane, so the rules for "done" work the same.
pub fn ticket_of(t: &Task, cfg: &Config) -> Ticket {
    let b = cfg.board(&t.board);
    let lane = b.lane(&t.lane).or_else(|| b.lanes.first());
    let (lane_id, status) = lane.map_or((String::new(), String::new()), |l| (l.id.clone(), l.name.clone()));
    let first = b.lanes.first().is_some_and(|l| l.id == lane_id);
    // Done: the board's done lane (after a QA pass, else the last lane).
    let category = if b.lanes.len() > 1 && lane_id == b.done_lane() {
        "done"
    } else if first {
        "new"
    } else {
        "indeterminate"
    };
    Ticket {
        key: t.key.clone(),
        summary: t.summary.clone(),
        status,
        status_category: category.into(),
        issue_type: t.issue_type.clone(),
        priority: t.priority.clone(),
        // An MR card's key is `group/app!12`; its path can hold a dash.
        project_key: t.mr.as_ref().map_or_else(|| t.key.split('-').next().unwrap_or_default().to_string(), |m| m.project_path.clone()),
        project_name: t.mr.as_ref().map_or_else(|| "Prompt Factory".into(), |m| m.project_path.clone()),
        labels: t.labels.clone(),
        components: vec![],
        reporter: t.mr.as_ref().map_or_else(|| if t.bot.is_empty() { String::new() } else { format!("{} (bot)", t.bot) }, |m| m.author.clone()),
        assignee: String::new(),
        created: t.created.clone(),
        updated: t.updated.clone(),
        url: t.mr.as_ref().map(|m| m.web_url.clone()).unwrap_or_default(),
        description: t.description.clone(),
        local: true,
        lane: lane_id,
        source: t.source.clone(),
    }
}

pub fn ticket(sh: &S, key: &str) -> Option<Ticket> {
    let cfg = sh.config();
    sh.tasks.lock().unwrap().tasks.iter().find(|t| t.key == key).map(|t| ticket_of(t, &cfg))
}

pub fn is_local(sh: &S, key: &str) -> bool {
    sh.tasks.lock().unwrap().tasks.iter().any(|t| t.key == key)
}

/// The board of a local task. None: no task has this key.
pub fn board_of(sh: &S, key: &str) -> Option<String> {
    let cfg = sh.config();
    sh.tasks.lock().unwrap().tasks.iter().find(|t| t.key == key).map(|t| cfg.board(&t.board).id.clone())
}

/// Changes the store, saves it, and tells the UI.
/// Cards in a lane that their board no longer has go to the nearest lane
/// that is left: the one before it in `old` (the board's lane ids before the
/// change), else the one after it, else the first lane.
pub(crate) fn fit_lanes(sh: &S, old: &[(String, Vec<String>)]) {
    let cfg = sh.config();
    let lost = |t: &Task| {
        let b = cfg.board(&t.board);
        b.lane(&t.lane).is_none() && !b.lanes.is_empty()
    };
    if !sh.tasks.lock().unwrap().tasks.iter().any(lost) {
        return;
    }
    let res = change(sh, |store| {
        for t in store.tasks.iter_mut().filter(|t| lost(t)) {
            let b = cfg.board(&t.board);
            t.lane = nearest_lane(b, old.iter().find(|(id, _)| *id == b.id).map(|(_, l)| l.as_slice()).unwrap_or_default(), &t.lane);
        }
        Ok(())
    });
    if let Err(e) = res {
        crate::debug::error("tasks", &format!("Could not move the cards of a deleted lane: {e:#}"));
    }
}

/// The lane left on `b` that is nearest to the deleted lane `gone` in the old order.
fn nearest_lane(b: &crate::config::Board, old: &[String], gone: &str) -> String {
    let kept = |id: &&String| b.lane(id).is_some();
    old.iter()
        .position(|id| id == gone)
        .and_then(|i| old[..i].iter().rev().find(kept).or_else(|| old[i + 1..].iter().find(kept)))
        .cloned()
        .unwrap_or_else(|| b.first_lane())
}

pub(crate) fn change<R>(sh: &S, f: impl FnOnce(&mut Store) -> Result<R>) -> Result<R> {
    let out = {
        let mut store = sh.tasks.lock().unwrap();
        let mut next = store.clone();
        let out = f(&mut next)?;
        save(&next)?;
        *store = next;
        out
    };
    sh.emit();
    Ok(out)
}

fn clean(f: &TaskFields) -> Result<TaskFields> {
    let summary = f.summary.trim().to_string();
    if summary.is_empty() {
        bail!("Write a title.");
    }
    let pick = |v: &str, list: &[&str], default: &str| {
        list.iter().find(|x| x.eq_ignore_ascii_case(v.trim())).map_or(default.to_string(), |x| x.to_string())
    };
    let mut labels: Vec<String> = Vec::new();
    for l in f.labels.iter().flat_map(|l| l.split([',', ' '])) {
        let l = l.trim();
        if !l.is_empty() && !labels.iter().any(|x| x.eq_ignore_ascii_case(l)) {
            labels.push(l.to_string());
        }
    }
    Ok(TaskFields {
        summary,
        description: f.description.trim_end().to_string(),
        issue_type: pick(&f.issue_type, &TYPES, "Task"),
        priority: pick(&f.priority, &PRIORITIES, "Medium"),
        labels,
        lane: f.lane.clone(),
        board: f.board.clone(),
    })
}

/// Makes a task. Returns its key.
pub fn create(sh: &S, fields: &TaskFields) -> Result<String> {
    create_by(sh, fields, "")
}

/// Makes a task for a bot (`bot`: its name; empty: a person). Returns its key.
pub fn create_by(sh: &S, fields: &TaskFields, bot: &str) -> Result<String> {
    let f = clean(fields)?;
    let cfg = sh.config();
    let b = cfg.board(&f.board);
    let board = b.id.clone();
    let lane = match b.lane(&f.lane) {
        Some(l) => l.id.clone(),
        None => b.lanes.first().map(|l| l.id.clone()).ok_or_else(|| anyhow!("The board has no lanes."))?,
    };
    let prefix = cfg.tasks.prefix();
    change(sh, |store| {
        // A number that no task (or Jira ticket on the board) has yet.
        let mut n = store.last + 1;
        while store.tasks.iter().any(|t| t.key == format!("{prefix}-{n}")) || sh.jira_ticket_exists(&format!("{prefix}-{n}")) {
            n += 1;
        }
        store.last = n;
        let key = format!("{prefix}-{n}");
        let at = now();
        store.tasks.push(Task {
            key: key.clone(),
            summary: f.summary,
            description: f.description,
            issue_type: f.issue_type,
            priority: f.priority,
            labels: f.labels,
            board,
            lane,
            created: at.clone(),
            updated: at,
            comments: vec![],
            bot: bot.to_string(),
            ..Default::default()
        });
        Ok(key)
    })
}

/// Changes the title, description, type, priority and labels of a task.
pub fn edit(sh: &S, key: &str, fields: &TaskFields) -> Result<()> {
    let f = clean(fields)?;
    change(sh, |store| {
        let t = find(store, key)?;
        t.summary = f.summary;
        t.description = f.description;
        t.issue_type = f.issue_type;
        t.priority = f.priority;
        t.labels = f.labels;
        t.updated = now();
        Ok(())
    })
}

fn find<'a>(store: &'a mut Store, key: &str) -> Result<&'a mut Task> {
    store
        .tasks
        .iter_mut()
        .find(|t| t.key == key)
        .ok_or_else(|| anyhow!("There is no local task {key}."))
}

pub fn set_lane(sh: &S, key: &str, lane: &str) -> Result<()> {
    change(sh, |store| {
        let t = find(store, key)?;
        if t.lane != lane {
            t.lane = lane.to_string();
            t.updated = now();
        }
        Ok(())
    })
}

/// Takes a task out of the store (when it becomes a Jira ticket).
pub fn take(sh: &S, key: &str) -> Result<Task> {
    change(sh, |store| {
        let i = store
            .tasks
            .iter()
            .position(|t| t.key == key)
            .ok_or_else(|| anyhow!("There is no local task {key}."))?;
        Ok(store.tasks.remove(i))
    })
}

/// Who writes a local comment: the Jira user when Jira is connected, else "You".
fn author(sh: &S) -> (String, String) {
    match sh.me.lock().unwrap().as_ref() {
        Some(m) => (m.display_name.clone(), m.account_id.clone()),
        None => ("You".into(), "local:me".into()),
    }
}

pub fn add_comment(sh: &S, key: &str, text: &str) -> Result<Comment> {
    let (name, id) = author(sh);
    add_comment_by(sh, key, text, name, id)
}

/// A comment with this author name and author id (a bot's comment, see mcp.rs).
pub fn add_comment_by(sh: &S, key: &str, text: &str, name: String, id: String) -> Result<Comment> {
    change(sh, |store| {
        let t = find(store, key)?;
        let at = now();
        let n = t.comments.iter().filter_map(|c| c.id.strip_prefix('c')?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
        let c = Comment {
            id: format!("c{n}"),
            author: name,
            author_id: id,
            created: at.clone(),
            updated: at.clone(),
            body: text.trim().to_string(),
        };
        t.comments.push(c.clone());
        t.updated = at;
        Ok(c)
    })
}

pub fn delete_comment(sh: &S, key: &str, id: &str) -> Result<()> {
    change(sh, |store| {
        let t = find(store, key)?;
        let before = t.comments.len();
        t.comments.retain(|c| c.id != id);
        if t.comments.len() == before {
            bail!("The comment is gone.");
        }
        Ok(())
    })
}

/// The newest comments, newest last, at most `n`.
pub fn comments(sh: &S, key: &str, n: usize) -> Vec<Comment> {
    let store = sh.tasks.lock().unwrap();
    let all = store.tasks.iter().find(|t| t.key == key).map(|t| t.comments.clone()).unwrap_or_default();
    let skip = all.len().saturating_sub(n);
    all.into_iter().skip(skip).collect()
}

pub fn details(sh: &S, key: &str) -> Result<Details> {
    let store = sh.tasks.lock().unwrap();
    let t = store.tasks.iter().find(|t| t.key == key).ok_or_else(|| anyhow!("There is no local task {key}."))?;
    Ok(Details { description: t.description.clone(), comments: t.comments.clone(), attachments: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_takes_the_lane_and_its_category() {
        let cfg = Config::default();
        let t = Task { key: "PF-3".into(), summary: "Do it".into(), lane: "done".into(), ..Default::default() };
        let tk = ticket_of(&t, &cfg);
        assert_eq!((tk.lane.as_str(), tk.status_category.as_str(), tk.project_key.as_str(), tk.local), ("done", "done", "PF", true));
        let t = Task { lane: "gone".into(), ..t };
        let tk = ticket_of(&t, &cfg);
        assert_eq!((tk.lane.as_str(), tk.status_category.as_str()), (cfg.boards[0].lanes[0].id.as_str(), "new"));
        let t = Task { lane: "inProgress".into(), ..t };
        assert_eq!(ticket_of(&t, &cfg).status_category, "indeterminate");
    }

    #[test]
    fn cards_of_a_deleted_lane_go_to_the_nearest_lane() {
        let mut cfg = Config::default();
        let old: Vec<String> = cfg.boards[0].lanes.iter().map(|l| l.id.clone()).collect();
        cfg.boards[0].lanes.retain(|l| l.id != "qa" && l.id != "done");
        let b = &cfg.boards[0];
        assert_eq!(nearest_lane(b, &old, "done"), "inProgress");
        assert_eq!(nearest_lane(b, &old, "qa"), "inProgress");
        cfg.boards[0].lanes.retain(|l| l.id != "todo");
        // Nothing before it: the lane after it.
        assert_eq!(nearest_lane(&cfg.boards[0], &old, "todo"), "inProgress");
        // Not in the old order: the first lane.
        assert_eq!(nearest_lane(&cfg.boards[0], &old, "lane-9"), "inProgress");
    }

    #[test]
    fn last_lane_is_done_on_a_board_without_done() {
        let mut cfg = Config::default();
        cfg.boards[0].lanes.retain(|l| l.id != "done" && l.id != "qa");
        let t = Task { key: "PF-1".into(), lane: "inProgress".into(), ..Default::default() };
        assert_eq!(ticket_of(&t, &cfg).status_category, "done");
        let t = Task { lane: "todo".into(), ..t };
        assert_eq!(ticket_of(&t, &cfg).status_category, "new");
    }

    #[test]
    fn mr_cards_group_by_their_gitlab_project() {
        let cfg = Config::default();
        let mr = |path: &str| crate::gitlab::MergeRequest { project_path: path.into(), iid: 7, ..Default::default() };
        let ui = Task { key: "acme/platform-ui!7".into(), mr: Some(mr("acme/platform-ui")), ..Default::default() };
        let api = Task { key: "acme/platform-api!7".into(), mr: Some(mr("acme/platform-api")), ..Default::default() };
        assert_eq!(ticket_of(&ui, &cfg).project_key, "acme/platform-ui");
        assert_eq!(ticket_of(&api, &cfg).project_key, "acme/platform-api");
    }

    #[test]
    fn clean_checks_the_fields() {
        assert!(clean(&TaskFields::default()).is_err());
        let f = clean(&TaskFields {
            summary: "  Fix it ".into(),
            issue_type: "bug".into(),
            priority: "nope".into(),
            labels: vec!["a, b".into(), "A".into(), " c ".into()],
            ..Default::default()
        })
        .unwrap();
        assert_eq!((f.summary.as_str(), f.issue_type.as_str(), f.priority.as_str()), ("Fix it", "Bug", "Medium"));
        assert_eq!(f.labels, vec!["a", "b", "c"]);
    }

    #[test]
    fn prefix_is_clean() {
        let mut s = crate::config::TaskSettings::default();
        assert_eq!(s.prefix(), "PF");
        s.key_prefix = "my-app".into();
        assert_eq!(s.prefix(), "MYAPP");
        s.key_prefix = "9x".into();
        assert_eq!(s.prefix(), "PF");
    }
}
