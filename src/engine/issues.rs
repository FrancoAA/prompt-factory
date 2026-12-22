//! New Jira issues, also from a local task.

use super::lanes::{lane_name, ticket_lane};
use super::moves::{Moved, place};
use super::state::S;
use super::sync::refresh_ticket;
use crate::actions;
use anyhow::{Result, anyhow, bail};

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
