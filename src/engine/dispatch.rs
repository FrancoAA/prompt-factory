//! Starts the implementation agent on a ticket.

use super::model::{Agent, DispatchRequest, Draft, Phase, Run};
use super::moves::{after_steps, arrive};
use super::state::S;
use super::turns::spawn_turn;
use crate::actions;
use crate::jira::Ticket;
use crate::prompts;
use crate::t3::TurnTarget;
use anyhow::{Result, anyhow, bail};
use std::collections::HashSet;
use std::sync::Mutex;

/// The newest finished result of each agent action for the ticket, oldest
/// first: what a triage (or another agent) found before the developer starts.
/// Only readiness checks and actions of lanes before the agent's lane count: the
/// steps after the work (for example release notes) are not about the plan.
fn earlier_findings(sh: &S, board: &str, key: &str) -> Vec<(String, String, String)> {
    let b = sh.board(board);
    let first = sh.config().first_board();
    let agent = b.agent_lane();
    let start = b.lanes.iter().position(|l| l.id == agent).unwrap_or(usize::MAX);
    let before = |name: &str| b.lanes.iter().position(|l| l.name == name).is_some_and(|i| i < start);
    let log = sh.action_runs.lock().unwrap();
    let mut seen = HashSet::new();
    let mut out: Vec<(String, String, String)> = log
        .iter()
        .rev()
        .filter(|r| {
            r.key == key
                // Runs of this board only. Old runs have no board: they belong
                // to the first board, which got the settings from before boards.
                && (r.board == b.id || (r.kind == "agent" && r.board.is_empty() && b.id == first))
                && (r.kind == "agent" || r.kind == "stage")
                && (r.state == "ok" || r.state == "waits")
                && !r.detail.trim().is_empty()
        })
        .filter(|r| r.ready.is_some() || before(&r.lane))
        .filter(|r| seen.insert(r.action.clone()))
        .map(|r| {
            let mut detail = r.detail.clone();
            if r.already_done {
                detail.push_str(
                    "\n\nIt found that the code already does what the ticket asks. Check that first. \
If it is true, commit nothing and report `no_change` with the evidence.",
                );
            }
            // Answered questions go in "Answers from the user"; here only the open ones.
            let open: Vec<&String> = r
                .missing
                .iter()
                .enumerate()
                .filter(|(i, _)| r.answers.get(*i).is_none_or(|a| a.trim().is_empty()))
                .map(|(_, m)| m)
                .collect();
            if !open.is_empty() {
                detail.push_str("\n\nIt found these open questions:\n");
                detail.push_str(&open.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n"));
            }
            (r.name.clone(), r.finished.get(..10).unwrap_or(&r.finished).to_string(), detail)
        })
        .collect();
    out.reverse();
    out
}

/// The ticket with its newest comments: from Jira, or from a local task.
pub async fn ticket_and_comments(sh: &S, key: &str) -> Result<(Ticket, Vec<crate::jira::Comment>)> {
    if let Some(t) = crate::tasks::ticket(sh, key) {
        return Ok((t, crate::tasks::comments(sh, key, 5)));
    }
    let jira = sh.jira()?;
    let ticket = jira.issue(key).await?;
    let comments = jira.comments(key, 5).await.unwrap_or_default();
    Ok((ticket, comments))
}

/// The same for an agent that decides for the user: when Jira does not
/// answer, the ticket on the board is enough.
pub async fn ticket_to_decide(sh: &S, key: &str) -> Result<(Ticket, Vec<crate::jira::Comment>)> {
    match ticket_and_comments(sh, key).await {
        Err(e) => sh.ticket(key).map(|t| (t, vec![])).ok_or(e),
        found => found,
    }
}

/// Adds a comment to the ticket: in Jira, or on the local task.
pub async fn add_note(sh: &S, key: &str, text: &str) -> Result<()> {
    if sh.is_local(key) {
        crate::tasks::add_comment(sh, key, text)?;
        return Ok(());
    }
    sh.jira()?.add_comment(key, text).await
}

pub async fn draft(sh: &S, board: &str, key: &str) -> Result<Draft> {
    let (ticket, comments) = ticket_and_comments(sh, key).await?;
    let branch = prompts::branch_name(&sh.config().git.branch_prefix, &ticket.key, &ticket.summary);
    Ok(Draft {
        prompt: prompts::implement_brief(&ticket, &comments, &sh.config().prompts.implement)
            + &prompts::earlier_findings(&earlier_findings(sh, board, key))
            + &prompts::answers_block(&actions::user_answers(sh, key)),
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

/// The tickets whose implementation run is starting. The start awaits Git and
/// T3 Code before the run exists, so two starts of one ticket (two boards, two
/// viewers) could both pass the "already at work" check without it.
static STARTING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A claim on a key in a list: one claim of a key at a time. The key leaves
/// the list when the claim drops.
pub(crate) struct Claim<K: PartialEq + Clone + 'static> {
    list: &'static Mutex<Vec<K>>,
    key: K,
}

impl<K: PartialEq + Clone + 'static> Claim<K> {
    /// None when the key has a claim already.
    pub(crate) fn take(list: &'static Mutex<Vec<K>>, key: K) -> Option<Self> {
        let mut keys = list.lock().unwrap();
        if keys.contains(&key) {
            return None;
        }
        keys.push(key.clone());
        Some(Claim { list, key })
    }
}

impl<K: PartialEq + Clone + 'static> Drop for Claim<K> {
    fn drop(&mut self) {
        self.list.lock().unwrap().retain(|k| *k != self.key);
    }
}

/// Starts the agent with no start dialog: the agents of Settings → Agents, and
/// the agent finds the repository. `lane`: see `DispatchRequest`.
pub async fn dispatch_default(sh: &S, board: &str, key: &str, lane: Option<String>) -> Result<()> {
    let d = draft(sh, board, key).await?;
    let cfg = sh.config();
    // The start dialog remembers the user's last choices: keep them.
    let keep = (cfg.last_project_id.clone(), cfg.last_mr_early);
    let req = DispatchRequest {
        key: key.to_string(),
        project_id: None,
        base_branch: String::new(),
        branch: d.branch,
        implement: cfg.agents.implement,
        qa: cfg.agents.qa,
        qa_enabled: true,
        mr_early: cfg.last_mr_early,
        prompt: d.prompt,
        lane,
        board: Some(board.to_string()),
    };
    let res = dispatch(sh, req).await;
    let mut c = sh.config.lock().unwrap();
    (c.last_project_id, c.last_mr_early) = keep;
    let _ = c.save();
    res
}

pub async fn dispatch(sh: &S, req: DispatchRequest) -> Result<()> {
    let board = match req.board.as_deref().map(str::trim) {
        Some(b) if !b.is_empty() => sh.config().board_or_first(b),
        _ => sh.board_of(&req.key),
    };
    // Kept until the start ends; then the run exists, and the check below sees it.
    let _starting = Claim::take(&STARTING, req.key.clone()).ok_or_else(|| anyhow!("{} has an agent that starts now.", req.key))?;
    if let Some(r) = sh.get_run(&req.key) {
        let there = if r.board == board { String::new() } else { format!(" on the board {}", sh.board(&r.board).name) };
        if matches!(r.phase, Phase::Implementing | Phase::Qa) || sh.is_live(&req.key) {
            bail!("{} already has an agent at work{there}.", req.key);
        }
        if r.phase == Phase::NeedsInput && r.board != board {
            bail!("{} has an agent that waits for your answer{there}. Answer it or stop it there first.", req.key);
        }
    }
    if req.implement.provider.is_empty() || req.implement.model.is_empty() {
        bail!("Choose a harness and a model.");
    }
    let wanted = if req.branch.trim().is_empty() {
        format!("factory/{}", req.key.to_lowercase())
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
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.last_mr_early = req.mr_early;
        let _ = cfg.save();
    }
    // A local task has no project to match the repositories against.
    let (pkey, pname) = ticket
        .as_ref()
        .filter(|t| !t.local)
        .map(|t| (t.project_key.clone(), t.project_name.clone()))
        .unwrap_or_default();

    // The run's fields that do not depend on where the agent works.
    let new_run = |project_id: String, branch: &str| Run {
        key: req.key.clone(),
        summary: summary.clone(),
        project_id,
        branch: branch.to_string(),
        implement: req.implement.clone(),
        qa: req.qa.clone(),
        qa_enabled: req.qa_enabled,
        mr_early: req.mr_early,
        board: board.clone(),
        ..Default::default()
    };
    let (run, target, prompt) = if let Some(id) = pinned {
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
            project_title: project.title.clone(),
            project_root: project.root.clone(),
            base_branch: req.base_branch.clone(),
            ..new_run(project.id.clone(), &branch)
        };
        run.event("start", format!("Implementation agent started · {}", sh.t3.harness_label(&req.implement)))
            .detail = format!("{} · branch {branch} from {}", project.title, req.base_branch);
        let prompt = format!(
            "{}{}",
            req.prompt.trim_end(),
            prompts::workflow_in_project(&req.key, &branch, sh.config().git.attribution)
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
        let mut run = Run { auto_repo: true, ..new_run(no_project.clone(), &wanted) };
        run.event("start", format!("Implementation agent started · {}", sh.t3.harness_label(&req.implement)))
            .detail = format!("The agent finds the repository · branch {wanted}");
        let prompt = format!(
            "{}{}",
            req.prompt.trim_end(),
            prompts::workflow_find_repo(&req.key, &pkey, &pname, &wanted, sh.config().git.attribution)
        );
        (run, TurnTarget::scratch(no_project, title, req.implement.clone()), prompt)
    };
    sh.insert_run(run);
    spawn_turn(sh.clone(), req.key.clone(), Agent::Implement, target, prompt);

    let sh2 = sh.clone();
    let key = req.key.clone();
    let b = sh.board(&board);
    let lane = req.lane.clone().filter(|l| b.lane(l).is_some()).unwrap_or_else(|| b.agent_lane());
    tauri::async_runtime::spawn(async move {
        let from = arrive(&sh2, &key, &lane).await;
        after_steps(&sh2, &board, &key, &lane, &from);
    });
    Ok(())
}
