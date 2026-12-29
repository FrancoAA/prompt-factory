//! What a drop or a button on a card does. The agents get their orders as
//! messages, through the T3 Code CLI. The card moves when T3 Code shows the
//! new state (board.rs).

use crate::app::A;
use crate::board::{self, Lane, State};
use crate::jira::Transition;
use crate::prompts;
use crate::starts::jira_project;
use anyhow::{Result, bail};
use serde::Serialize;

async fn send(app: &A, thread: &str, text: &str, line: &str) -> Result<()> {
    app.t3.send(thread, text).await?;
    board::ordered(app, thread, line);
    app.wake.notify_one();
    Ok(())
}

/// A message to the agent of a card that does not work now, or the answer to its question.
pub async fn message(app: &A, thread: &str, text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Write a message first.");
    }
    let asked = app.card(thread)?.state == State::Asks;
    send(app, thread, text, if asked { "Reads your answer" } else { "Reads your message" }).await
}

pub async fn ask_mr(app: &A, thread: &str) -> Result<()> {
    let c = app.card(thread)?;
    if c.lane != Lane::Check {
        bail!("Only a card in Ready to check can get a merge request.");
    }
    send(app, thread, &prompts::open_mr(&c.key, &c.url), "Opens the merge request").await
}

/// Where a ticket can go in Jira, with the app's proposals.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moves {
    /// The status now.
    pub status: String,
    /// The statuses that Jira allows from here.
    pub to: Vec<String>,
    /// The status after a start, and after the end of the work. The last
    /// choice of this Jira project, else the first one of the category.
    pub start: String,
    pub done: String,
    /// The user chose what Done does for this Jira project ("" = no move).
    pub done_choice: Option<String>,
}

pub async fn moves(app: &A, key: &str) -> Result<Moves> {
    let jira = app.jira()?;
    let (ticket, list) = futures_util::future::try_join(jira.issue(key), jira.transitions(key)).await?;
    let c = app.config();
    let project = jira_project(key);
    Ok(plan(ticket.status, &list, c.start_status.get(project), c.done_status.get(project)))
}

fn plan(status: String, list: &[Transition], start: Option<&String>, done: Option<&String>) -> Moves {
    let mut to: Vec<String> = Vec::new();
    for t in list {
        if !to.contains(&t.to_status) {
            to.push(t.to_status.clone());
        }
    }
    let first = |category: &str| list.iter().find(|t| t.to_category == category && t.to_status != status).map(|t| t.to_status.clone()).unwrap_or_default();
    // The last choice wins, also when Jira does not allow it from here: the ticket can be there already.
    let pick = |last: Option<&String>, category: &str| last.filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| first(category));
    Moves { start: pick(start, "indeterminate"), done: pick(done, "done"), done_choice: done.cloned(), status, to }
}

/// Moves the ticket to the status. False: it is there already.
pub async fn move_ticket(app: &A, key: &str, status: &str) -> Result<bool> {
    let jira = app.jira()?;
    let ticket = jira.issue(key).await?;
    if ticket.status.eq_ignore_ascii_case(status) {
        return Ok(false);
    }
    let list = jira.transitions(key).await?;
    match list.iter().find(|t| t.to_status.eq_ignore_ascii_case(status)) {
        Some(t) => jira.do_transition(key, &t.id).await.map(|_| true),
        None => bail!("Jira has no step from \"{}\" to \"{status}\".", ticket.status),
    }
}

/// What the end of the work changed, for Undo.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ended {
    /// The ticket's status before. Empty: the ticket did not move.
    pub before: String,
    /// Why Jira did not follow.
    pub problem: String,
}

/// The user dropped the card on Done: the thread settles, and the ticket moves
/// to `status` (empty: it stays). `remember`: do the same for this Jira project next time.
pub async fn done(app: &A, thread: &str, status: &str, remember: bool) -> Result<Ended> {
    let c = app.card(thread)?;
    if matches!(c.lane, Lane::Working | Lane::Done) {
        bail!("The agent works now. Wait until it stops, or stop it in T3 Code.");
    }
    app.t3.settle(thread).await?;
    app.change(|d| {
        if let Some(l) = d.links.get_mut(thread) {
            l.closed = true;
        }
    });
    if remember && !c.key.is_empty() {
        app.set_config(|x| {
            x.done_status.insert(jira_project(&c.key).to_string(), status.to_string());
        });
    }
    let mut out = Ended::default();
    if !c.key.is_empty() && !status.is_empty() {
        let before = app.jira()?.issue(&c.key).await.map(|t| t.status).unwrap_or_default();
        match move_ticket(app, &c.key, status).await {
            Ok(true) => out.before = before,
            Ok(false) => {}
            Err(e) => out.problem = format!("{e:#}"),
        }
    }
    board::read_done(app);
    app.wake.notify_one();
    Ok(out)
}

/// Takes the card out of Done, and the ticket back to its status.
pub async fn undo(app: &A, thread: &str, key: &str, before: &str) -> Result<()> {
    app.t3.unsettle(thread).await?;
    app.change(|d| {
        if let Some(l) = d.links.get_mut(thread) {
            l.closed = false;
        }
    });
    board::read_done(app);
    app.wake.notify_one();
    if !key.is_empty() && !before.is_empty() {
        move_ticket(app, key, before).await?;
    }
    Ok(())
}

/// Settings → "When the merge request is merged": T3 Code settles the thread
/// by itself, and the app moves the ticket of its own threads, one time.
pub fn close_merged(app: &A) {
    let c = app.config();
    let site = c.jira.site.clone();
    let ready: Vec<(String, String)> = {
        let live = app.live.lock().unwrap();
        app.data(|d| {
            let open = |id: &str| d.links.get(id).is_some_and(|l| !l.closed && !l.key.is_empty());
            live.cards(d, &site).into_iter().filter(|x| x.merged && open(&x.id)).map(|x| (x.id, x.key)).collect()
        })
    };
    if ready.is_empty() {
        return;
    }
    app.change(|d| ready.iter().for_each(|(id, _)| d.links.get_mut(id).into_iter().for_each(|l| l.closed = true)));
    if !c.done_on_merge {
        return;
    }
    for (_, key) in ready {
        let Some(status) = c.done_status.get(jira_project(&key)).filter(|s| !s.is_empty()).cloned() else { continue };
        let app = app.clone();
        tokio::spawn(async move {
            match move_ticket(&app, &key, &status).await {
                Ok(true) => app.toast("good", format!("{key} is {status} in Jira"), "Its merge request is merged."),
                Ok(false) => {}
                Err(e) => app.toast("warn", format!("{key} did not move in Jira"), format!("{e:#}")),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposals_come_from_the_category_not_from_a_name() {
        let t = |to: &str, cat: &str| Transition { id: "1".into(), name: String::new(), to_status: to.into(), to_category: cat.into() };
        let list = [t("Backlog", "new"), t("Doing", "indeterminate"), t("In Review", "indeterminate"), t("Doing", "indeterminate"), t("Finalizada", "done")];
        let m = plan("To Do".into(), &list, None, None);
        assert_eq!((m.start.as_str(), m.done.as_str(), m.done_choice), ("Doing", "Finalizada", None));
        assert_eq!(m.to, ["Backlog", "Doing", "In Review", "Finalizada"]);
        // The user's choice wins. An empty Done choice is "do not move".
        let m = plan("To Do".into(), &list, Some(&"In Review".into()), Some(&String::new()));
        assert_eq!((m.start.as_str(), m.done_choice.as_deref()), ("In Review", Some("")));
        // No status of the category: no proposal.
        assert_eq!(plan("X".into(), &[t("Y", "new")], None, None).start, "");
    }
}
