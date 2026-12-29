//! The starts: one for each ticket or task that the user sends to Working.
//! A start waits until an agent is free. Then it becomes a thread in T3 Code,
//! and the board shows that thread.

use crate::app::{A, Link};
use crate::board::{Card, Project, State};
use crate::config::Harness;
use crate::prompts::{self, Place};
use crate::t3::NewThread;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    #[default]
    Waiting,
    Starting,
    Failed,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Start {
    pub id: String,
    pub state: Phase,
    pub error: String,
    pub created: String,
    /// The ticket. Empty key: a written task.
    pub key: String,
    pub title: String,
    pub url: String,
    pub kind: String,
    /// The text of a written task.
    pub task: String,
    /// The T3 Code project. Empty: the agent finds the repository.
    pub project: String,
    /// The base branch. Empty: the default branch.
    pub base: String,
    pub agent: Harness,
    /// The prompt for this start.
    pub prompt: String,
    /// The Jira status after the start. Empty: do not move.
    pub move_to: String,
    /// The new thread, for the short time until the board shows it.
    pub thread: String,
}

/// What the start dialog sends.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub tickets: Vec<TicketStart>,
    pub task: String,
    /// The T3 Code project of a written task.
    pub project: String,
    pub agent: Harness,
    pub base: String,
    /// Empty: the default prompt.
    pub prompt: String,
    pub move_tickets: bool,
    /// The Jira status after the start, by Jira project key.
    pub move_to: BTreeMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TicketStart {
    pub key: String,
    pub summary: String,
    pub url: String,
    pub issue_type: String,
    pub project: String,
}

/// The project part of a ticket key.
pub fn jira_project(key: &str) -> &str {
    key.rsplit_once('-').map_or(key, |(p, _)| p)
}

impl Start {
    /// The title of the thread: the ticket key first.
    fn thread_title(&self) -> String {
        if self.key.is_empty() { self.title.clone() } else { format!("{}: {}", self.key, self.title) }
    }

    pub fn card(&self) -> Card {
        let state = match self.state {
            Phase::Waiting => State::Queued,
            Phase::Starting => State::Running,
            Phase::Failed => State::Failed,
        };
        Card {
            id: self.id.clone(),
            uid: self.id.clone(),
            lane: state.lane(),
            state,
            key: self.key.clone(),
            url: self.url.clone(),
            kind: self.kind.clone(),
            title: self.title.clone(),
            project: self.project.clone(),
            provider: self.agent.provider.clone(),
            link: String::new(),
            since: self.created.clone(),
            line: match self.state {
                Phase::Waiting => "Waits for a free agent".into(),
                Phase::Starting => "Starts the agent".into(),
                Phase::Failed => self.error.clone(),
            },
            question: None,
            prs: Vec::new(),
            merged: false,
        }
    }
}

/// Puts the request in the queue, one start for each ticket, and remembers
/// its choices for the next one.
pub fn add(app: &A, r: Request) -> Result<usize> {
    let task = r.task.trim();
    if r.tickets.is_empty() && task.is_empty() {
        bail!("Write what the agent must do.");
    }
    let created = crate::app::now();
    let id = |n: usize| format!("start:{created}:{n}");
    let common = Start { created: created.clone(), base: r.base.clone(), agent: r.agent.clone(), prompt: r.prompt.clone(), ..Default::default() };
    let new: Vec<Start> = if r.tickets.is_empty() {
        let title = task.lines().next().unwrap_or_default().trim_start_matches(['#', ' ']);
        vec![Start { id: id(0), title: title.chars().take(100).collect(), task: task.into(), project: r.project.clone(), ..common }]
    } else {
        let to = |key: &str| if r.move_tickets { r.move_to.get(jira_project(key)).cloned().unwrap_or_default() } else { String::new() };
        r.tickets
            .iter()
            .enumerate()
            .map(|(n, t)| Start { id: id(n), key: t.key.clone(), title: t.summary.clone(), url: t.url.clone(), kind: t.issue_type.clone(), project: t.project.clone(), move_to: to(&t.key), ..common.clone() })
            .collect()
    };
    app.set_config(|c| {
        c.agent = r.agent.clone();
        for s in &new {
            c.projects.insert(jira_project(&s.key).to_string(), s.project.clone());
            if !s.project.is_empty() {
                c.bases.insert(s.project.clone(), s.base.clone());
            }
        }
        if !r.tickets.is_empty() {
            c.move_on_start = r.move_tickets;
            c.start_status.extend(r.move_to.clone());
        }
    });
    let n = new.len();
    app.change(|d| d.starts.extend(new));
    app.wake.notify_one();
    Ok(n)
}

/// Takes a start out of the queue. One that starts now cannot stop.
pub fn cancel(app: &A, id: &str) -> Result<()> {
    app.change(|d| {
        let n = d.starts.len();
        d.starts.retain(|s| s.id != id || s.state == Phase::Starting);
        if d.starts.len() == n { Err(anyhow!("This start is not in the queue now.")) } else { Ok(()) }
    })
}

pub fn retry(app: &A, id: &str) {
    app.change(|d| {
        if let Some(s) = d.starts.iter_mut().find(|s| s.id == id && s.state == Phase::Failed) {
            s.state = Phase::Waiting;
            s.error.clear();
        }
    });
    app.wake.notify_one();
}

/// Starts the threads that have a free agent.
pub fn pump(app: &A) {
    let max = app.config().max_agents.max(1);
    loop {
        let next = {
            let live = app.live.lock().unwrap();
            if !live.ready || !live.error.is_empty() {
                return;
            }
            app.data(|d| if live.busy(d) < max { d.starts.iter().find(|s| s.state == Phase::Waiting).cloned() } else { None })
        };
        let Some(start) = next else { return };
        let id = start.id.clone();
        app.change(|d| {
            if let Some(s) = d.starts.iter_mut().find(|s| s.id == id) {
                s.state = Phase::Starting;
            }
        });
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(e) = run(&app, start).await {
                app.change(|d| {
                    if let Some(s) = d.starts.iter_mut().find(|s| s.id == id) {
                        s.state = Phase::Failed;
                        s.error = format!("{e:#}");
                    }
                });
            }
        });
    }
}

async fn run(app: &A, start: Start) -> Result<()> {
    let config = app.config();
    let projects = app.live.lock().unwrap().projects.clone();
    let project = projects.iter().find(|p| p.id == start.project).cloned();
    if !start.project.is_empty() && project.is_none() {
        bail!("T3 Code does not have the project of this start any more.");
    }
    let mut about = String::new();
    let brief = if start.key.is_empty() {
        format!("{}\n", start.task)
    } else {
        let jira = app.jira()?;
        let ticket = jira.issue(&start.key).await.with_context(|| format!("Cannot read {} from Jira", start.key))?;
        let comments = jira.comments(&start.key, 5).await.unwrap_or_default();
        about = format!("the Jira project ({}, \"{}\"), ", ticket.project_key, ticket.project_name);
        let prompt = [&start.prompt, &config.prompt].into_iter().find(|p| !p.trim().is_empty()).map_or(prompts::DEFAULT, |p| p.as_str());
        prompts::for_ticket(prompt, &ticket, &comments)
    };
    let mut new = NewThread { title: start.thread_title(), agent: start.agent.clone(), ..Default::default() };
    new.branch = prompts::branch_name(&config.branch_prefix, &start.key, &start.title);
    let place = match &project {
        Some(p) if p.is_git => {
            let known = app.t3.branches(&p.root).await?;
            new.branch = prompts::free_name(&new.branch, |n| known.branches.iter().any(|b| b == n));
            new.base = if start.base.is_empty() { known.default } else { start.base.clone() };
            Place::Worktree { branch: &new.branch }
        }
        Some(_) => Place::Folder,
        None => Place::Find { branch: &new.branch, about: &about },
    };
    let message = format!("{brief}{}", prompts::rules(place, &start.key, config.attribution));
    new.project = match project {
        Some(p) => p.id,
        None => scratch(&projects)?.id,
    };
    let thread = app.t3.start(&new, &message).await?;
    link(app, &start, &thread);
    if !start.move_to.is_empty()
        && let Err(e) = crate::orders::move_ticket(app, &start.key, &start.move_to).await
    {
        app.toast("warn", format!("{} did not move in Jira", start.key), format!("{e:#}"));
    }
    app.wake.notify_one();
    Ok(())
}

fn scratch(projects: &[Project]) -> Result<Project> {
    projects.iter().find(|p| p.scratch).cloned().ok_or_else(|| anyhow!("T3 Code has no \"No project\" folder yet. Start one thread without a project in T3 Code, then try again."))
}

/// The start has its thread: the board shows the thread with the start's ticket.
fn link(app: &A, start: &Start, thread: &str) {
    app.change(|d| {
        let link = Link { key: start.key.clone(), title: start.title.clone(), url: start.url.clone(), kind: start.kind.clone(), start: start.id.clone(), started: crate::app::now(), closed: false };
        d.links.insert(thread.to_string(), link);
        if let Some(s) = d.starts.iter_mut().find(|s| s.id == start.id) {
            s.thread = thread.to_string();
        }
    });
}

/// Removes the starts whose thread the board has now.
pub fn sweep(app: &A) {
    let ids: Vec<String> = app.live.lock().unwrap().open.iter().map(|r| r.id.clone()).collect();
    if app.data(|d| d.starts.iter().any(|s| ids.contains(&s.thread))) {
        app.change(|d| d.starts.retain(|s| !ids.contains(&s.thread)));
    }
}

/// After a start of the app: a start that was on its way when the app closed
/// may have its thread already. Then it gets that thread. Else it waits again.
pub fn recover(app: &A) {
    let lost: Vec<Start> = app.data(|d| d.starts.iter().filter(|s| s.state == Phase::Starting).cloned().collect());
    for s in lost {
        let title = s.thread_title();
        let found = app.live.lock().unwrap().open.iter().find(|r| r.title == title && r.created >= s.created).map(|r| r.id.clone());
        match found {
            Some(thread) => link(app, &s, &thread),
            None => app.change(|d| {
                if let Some(x) = d.starts.iter_mut().find(|x| x.id == s.id) {
                    x.state = Phase::Waiting;
                }
            }),
        }
    }
    sweep(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Data;
    use crate::board::{self, Lane, Row};

    #[test]
    fn the_queue_counts_only_this_apps_threads() {
        let row = |id: &str, status: &str| Row { id: id.into(), status: status.into(), ..Default::default() };
        let live = board::live(vec![row("a", "running"), row("b", "completed"), row("c", "running"), row("d", "running")]);
        let mut d = Data::default();
        for id in ["a", "b", "d"] {
            d.links.insert(id.into(), Link::default());
        }
        // One has its thread on the board already, one does not, one waits.
        d.starts = vec![
            Start { state: Phase::Starting, thread: "d".into(), ..Default::default() },
            Start { state: Phase::Starting, ..Default::default() },
            Start::default(),
        ];
        assert_eq!(live.busy(&d), 3, "a and d work, one is on its way; c is not ours and b is finished");
        assert_eq!(live.cards(&d, "").len(), 6, "the start with a thread shows once");
    }

    #[test]
    fn a_start_is_a_card() {
        let mut s = Start { id: "s".into(), key: "PAY-7".into(), title: "Fix".into(), ..Default::default() };
        assert_eq!((s.card().lane, s.card().state), (Lane::Working, State::Queued));
        assert_eq!(s.thread_title(), "PAY-7: Fix");
        s.state = Phase::Failed;
        s.error = "No space".into();
        assert_eq!((s.card().lane, s.card().line.as_str()), (Lane::Needs, "No space"));
        assert_eq!((jira_project("PAY-7"), jira_project("")), ("PAY", ""));
    }
}
