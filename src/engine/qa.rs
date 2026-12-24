//! The QA agent: its start, its result, and the findings that go back.

use super::dispatch::{add_note, ticket_and_comments, ticket_to_decide};
use super::lanes::ticket_lane;
use super::model::{Agent, Phase, Run, ThreadRef};
use super::moves::{after_steps, arrive, lane_starts};
use super::state::S;
use super::turns::{spawn_turn, str_field};
use crate::config::step;
use crate::prompts;
use crate::store::json_list;
use crate::t3::TurnTarget;
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::collections::BTreeMap;

/// Starts QA in the lane that starts QA on the run's board.
pub async fn start_qa(sh: &S, key: &str) -> Result<()> {
    let lane = sh.board(&sh.board_of(key)).qa_lane();
    start_qa_in(sh, key, &lane).await
}

pub(super) async fn start_qa_in(sh: &S, key: &str, lane: &str) -> Result<()> {
    let run = sh.run_of(key)?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    let (ticket, comments) = ticket_and_comments(sh, key).await?;
    let impl_thread = run.impl_thread.clone().unwrap_or_default();
    let impl_branch = run.work_branch();
    if run.auto_repo && run.project_root.is_empty() {
        bail!(
            "The implementation agent did not report its repository, so QA cannot start. Ask the agent for its result."
        );
    }
    let base_branch = if run.base_branch.is_empty() {
        "the default branch".to_string()
    } else {
        run.base_branch.clone()
    };
    let previous = run_findings(&run);
    // From round 2 the QA thread of the last round checks again: it knows its
    // findings. A thread that is gone, busy or on another model gets a new one.
    let reuse = match run.qa_thread.as_ref().filter(|_| run.round > 1) {
        Some(t) => sh.t3.reusable(&t.id, &run.qa).await,
        None => None,
    };
    let ctx = prompts::QaContext {
        ticket: &ticket,
        comments: &comments,
        impl_branch: &impl_branch,
        base_branch: &base_branch,
        impl_worktree: &impl_thread.worktree_path,
        impl_summary: &run.impl_summary,
        round: run.round,
        previous_findings: &previous,
        last_reviewed: &run.qa_commit,
        own_worktree_from: if run.auto_repo {
            &run.project_root
        } else {
            ""
        },
        same_thread: reuse.is_some(),
    };
    let prompt = prompts::qa_prompt(&ctx, &sh.config().prompts.qa);
    let stamp = chrono::Utc::now().format("%H%M%S");
    let qa_branch = format!("{impl_branch}-qa{}-{stamp}", run.round);
    let title = format!("{key} · QA round {} · {}", run.round, ticket.summary);

    let qa_label = sh.t3.harness_label(&run.qa);
    let same = reuse.is_some();
    sh.update(key, |r| {
        if !same {
            r.qa_thread = None;
        }
        r.set_phase(Phase::Qa);
        let e = r.event(
            "qa",
            format!("QA agent started · {qa_label} · round {}", r.round),
        );
        if same {
            e.detail = "In the QA thread of the last round".into();
        }
    });
    let target = if let Some(t) = reuse {
        TurnTarget::Send { thread_id: t.id }
    } else {
        let (worktree_base, branch) = if run.auto_repo {
            (String::new(), String::new())
        } else {
            (impl_branch, qa_branch)
        };
        TurnTarget::Start {
            project_id: run.project_id.clone(),
            title,
            harness: run.qa.clone(),
            worktree_base,
            branch,
        }
    };
    spawn_turn(sh.clone(), key.to_string(), Agent::Qa, target, prompt);
    let from = arrive(sh, key, lane).await;
    after_steps(sh, &run.board, key, lane, &from);
    Ok(())
}

pub(super) async fn on_qa_result(sh: &S, key: &str, out: &Value, reply: &str) {
    let verdict = str_field(out, "verdict");
    let summary = {
        let s = str_field(out, "summary");
        if s.is_empty() {
            reply.trim().to_string()
        } else {
            s
        }
    };
    let commit = str_field(out, "reviewed_commit");
    let found: Vec<prompts::Finding> = json_list(&out["findings"])
        .filter_map(prompts::Finding::from_json)
        .collect();
    let board = sh.board_of(key);
    let b = sh.board(&board);
    let Some(run) = sh.get_run(key) else { return };
    if !commit.is_empty() {
        sh.update(key, |r| r.qa_commit = commit.clone());
    }

    // Prompt Factory decides the verdict: only blockers send the work back.
    let (mut blockers, minors): (Vec<_>, Vec<_>) = found.into_iter().partition(|f| f.is_blocker());
    // The findings that the user dismissed stay on the run until it ends.
    let mut notes: Vec<String> = run
        .notes
        .iter()
        .filter(|n| n.starts_with("You dismissed:"))
        .cloned()
        .chain(minors.iter().map(|f| format!("Minor: {}", f.text)))
        .collect();
    if blockers.is_empty() && minors.is_empty() && verdict != "pass" && verdict != "fail" {
        blockers.push(prompts::Finding {
            text: format!("The QA agent gave no verdict. Its reply: {}", reply.trim()),
            severity: "blocker".into(),
            ..Default::default()
        });
    }
    // The user's decision wins: a repeat of a finding that the user
    // dismissed does not go back.
    let (again, rest): (Vec<_>, Vec<_>) = blockers.into_iter().partition(|f| {
        f.repeat_of > 0
            && run
                .finding_info
                .get(f.repeat_of as usize - 1)
                .is_some_and(|p| !p.dismissed.is_empty())
    });
    blockers = rest;
    if !again.is_empty() {
        let items: Vec<String> = again.iter().map(|f| format!("Dismissed by you before: {}", f.text)).collect();
        sh.update(key, |r| {
            let e = r.event(
                "info",
                format!("QA repeated {} finding{} that you dismissed. They do not go back.", again.len(), if again.len() == 1 { "" } else { "s" }),
            );
            e.items = items;
        });
    }
    if !blockers.is_empty()
        && b.automation.review_findings
        && let Some(decisions) = review_findings(sh, key, &run, &summary, &blockers).await
    {
        let mut keep = Vec::new();
        let (mut noted, mut dropped) = (Vec::new(), Vec::new());
        for (i, f) in blockers.into_iter().enumerate() {
            match decisions.get(&(i + 1)) {
                Some((d, why)) if d == "note" => noted.push(format!("{} (reviewer: {why})", f.text)),
                Some((d, why)) if d == "drop" => dropped.push(format!("{} (reviewer: {why})", f.text)),
                _ => keep.push(f),
            }
        }
        sh.update(key, |r| {
            let e = r.event(
                "info",
                format!("Reviewer: {} go back, {} kept as notes, {} dropped", keep.len(), noted.len(), dropped.len()),
            );
            e.items = noted.iter().map(|n| format!("Note: {n}")).chain(dropped.iter().map(|d| format!("Dropped: {d}"))).collect();
        });
        notes.extend(noted.into_iter().map(|n| format!("Note: {n}")));
        notes.extend(dropped.into_iter().map(|d| format!("Dropped: {d}")));
        blockers = keep;
    }

    if blockers.is_empty() {
        finish_pass(sh, key, &summary, notes, false).await;
        return;
    }

    let round = run.round;
    let here = ticket_lane(sh, &board, key);
    let fail_lane = b.target(&b.automation.after_fail, &here).and_then(|id| b.lane(&id).cloned());
    let sends_back = fail_lane
        .as_ref()
        .is_some_and(|l| lane_starts(&b, &l.id, &here, step::START_AGENT));
    // Stop rules: QA brings back a finding the developer disputed with no
    // change (deadlock), or finds mostly new things instead of checking the
    // last ones (drift). Both need a person.
    let disputed_again: Vec<&prompts::Finding> = blockers
        .iter()
        .filter(|f| {
            f.repeat_of > 0
                && run
                    .finding_info
                    .get(f.repeat_of as usize - 1)
                    .is_some_and(|p| p.reply.starts_with("won't fix"))
        })
        .collect();
    let new = blockers.iter().filter(|f| f.repeat_of == 0).count();
    let drift = round > 1 && new >= 2 && new * 2 > blockers.len();
    let deadlock = !disputed_again.is_empty();
    let can_retry = sends_back && round < b.automation.max_rounds && !drift && !deadlock;
    let texts: Vec<String> = blockers.iter().map(|f| f.text.clone()).collect();
    let n = texts.len();
    sh.update(key, |r| {
        r.qa_summary = summary.clone();
        r.findings = texts.clone();
        r.finding_info = blockers.clone();
        r.notes = notes.clone();
        let e = r.event("fail", format!("QA failed · {n} finding{}", if n == 1 { "" } else { "s" }));
        e.detail = summary.clone();
        e.items = texts.clone();
        if !notes.is_empty() {
            let e = r.event("info", format!("{} note{} that do not go back", notes.len(), if notes.len() == 1 { "" } else { "s" }));
            e.items = notes.clone();
        }
        if !can_retry {
            r.set_phase(Phase::NeedsYou);
            r.question = if deadlock {
                "QA repeats a finding that the developer will not fix. Read both sides, then send the findings back, or mark the ticket done.".into()
            } else if drift {
                format!("In round {round}, QA found {new} new problems instead of checking the last ones. Send them back only if the ticket needs them, or mark the ticket done.")
            } else if sends_back {
                format!("QA failed {round} time(s). Read the findings, then send them back, start QA again, or mark the ticket done.")
            } else {
                "QA failed. Read the findings, then send them back, or mark the ticket done.".into()
            };
        }
    });
    match fail_lane {
        Some(l) if can_retry => send_back_in(sh, key, &l.id).await,
        // A lane that does not start the agent (for example "Needs rework").
        Some(l) if !sends_back => {
            let from = arrive(sh, key, &l.id).await;
            after_steps(sh, &board, key, &l.id, &from);
        }
        _ if !can_retry => crate::autopilot::after_qa_stop(sh, key, round).await,
        _ => {}
    }
}

/// The finding reviewer: a short turn of a small model in "No project", with
/// the ticket and the findings only. Returns the decision and reason for each
/// finding number, or None when the turn fails (then every finding goes back).
async fn review_findings(
    sh: &S,
    key: &str,
    run: &Run,
    summary: &str,
    blockers: &[prompts::Finding],
) -> Option<BTreeMap<usize, (String, String)>> {
    let cfg = sh.config();
    let fail = |why: String| {
        sh.event_detail(key, "error", "The finding reviewer failed, so every finding goes back", why);
        None
    };
    let (ticket, comments) = match ticket_to_decide(sh, key).await {
        Ok(x) => x,
        Err(e) => return fail(e.to_string()),
    };
    let project_id = match sh.t3.no_project_id() {
        Ok(id) => id,
        Err(e) => return fail(e.to_string()),
    };
    let label = sh.t3.harness_label(&cfg.agents.reviewer);
    sh.event(key, "info", format!("The reviewer checks {} finding{} · {label}", blockers.len(), if blockers.len() == 1 { "" } else { "s" }));
    // One reviewer thread for the ticket: each round's check goes to it.
    let reuse = match &run.review_thread {
        Some(t) => sh.t3.reusable(&t.id, &cfg.agents.reviewer).await,
        None => None,
    };
    let target = match reuse {
        Some(t) => TurnTarget::Send { thread_id: t.id },
        None => TurnTarget::scratch(project_id, format!("{key} · check QA findings"), cfg.agents.reviewer.clone()),
    };
    let msg = prompts::review_message(&ticket, &comments, run.round, summary, blockers, &run.finding_info, &cfg.prompts.review);
    sh.live.lock().unwrap().insert(key.to_string());
    let res = sh.t3.run_turn(&target, &msg, &prompts::review_schema()).await;
    sh.live.lock().unwrap().remove(key);
    let res = match res {
        Ok(r) => r,
        Err(e) => return fail(e.to_string()),
    };
    if !res.thread_id.is_empty() {
        sh.update(key, |r| {
            r.review_thread.get_or_insert_with(ThreadRef::default).id = res.thread_id.clone();
        });
    }
    let Some(out) = res.output else {
        return fail(res.why("no answer"));
    };
    let map: BTreeMap<usize, (String, String)> = json_list(&out["decisions"])
        .filter_map(|d| {
            let n = d["finding"].as_u64()? as usize;
            let decision = d["decision"].as_str()?.to_string();
            Some((n, (decision, d["reason"].as_str().unwrap_or_default().trim().to_string())))
        })
        .collect();
    if map.is_empty() {
        return fail("The reviewer returned no decisions.".into());
    }
    Some(map)
}

/// The end of the QA rounds: QA passed, or the user said the ticket is done.
/// The run passes, a draft merge request becomes ready, and the ticket goes
/// to the lane after a pass (Done when that is "stay" and the user decided).
async fn finish_pass(sh: &S, key: &str, summary: &str, notes: Vec<String>, by_user: bool) {
    let cfg = sh.config();
    let Some(run) = sh.get_run(key) else { return };
    sh.update(key, |r| {
        if !by_user {
            r.qa_summary = summary.to_string();
        }
        r.findings.clear();
        r.finding_info.clear();
        r.notes = notes.clone();
        r.question.clear();
        // The user can end a fix of the merge request that failed.
        r.fixing.clear();
        r.fix_from = None;
        r.set_phase(Phase::Passed);
        let e = if by_user && r.no_change {
            r.event("pass", "Marked done by you: no code change needed")
        } else if by_user {
            r.event("pass", format!("Marked done by you after {} QA round{}", r.round, if r.round == 1 { "" } else { "s" }))
        } else {
            r.event("pass", format!("QA passed · round {}", r.round))
        };
        e.detail = if by_user { String::new() } else { summary.to_string() };
        e.items = notes.clone();
    });
    mark_mr_ready(sh, key).await;
    let b = sh.board(&run.board);
    let here = ticket_lane(sh, &b.id, key);
    let target = match b.automation.after_pass.as_str() {
        // A board with no QA step: "after a pass" is not a place of its own.
        _ if by_user && b.qa_lane().is_empty() => b.done_lane(),
        "" if by_user => b.done_lane(),
        // "Stay in its lane": the ticket stays in the QA status, for a QA team.
        "" => here.clone(),
        // The next lane of the last lane: the card stays.
        to => b.target(to, &here).unwrap_or_else(|| here.clone()),
    };
    let Some(lane) = b.lane(&target).cloned() else { return };
    // A card held in its lane (Jira refused the move to the lane before)
    // tries the move again.
    let from = if lane.id == here && sh.hold(&b.id, key).is_none() {
        here
    } else {
        arrive(sh, key, &lane.id).await
    };
    if sh.jira().is_ok() || sh.is_local(key) {
        let impl_link = run.impl_thread.as_ref().map(|t| t.link.clone()).unwrap_or_default();
        let branch = run.work_branch();
        let text = if by_user && run.no_change {
            prompts::jira_no_change_comment(cfg.git.attribution, &run.impl_summary, &impl_link)
        } else if by_user {
            prompts::jira_done_comment(cfg.git.attribution, run.round, &branch, &notes, &impl_link)
        } else {
            let qa_link = sh.get_run(key).and_then(|r| r.qa_thread.map(|t| t.link)).unwrap_or_default();
            prompts::jira_pass_comment(cfg.git.attribution, run.round, &branch, summary, &impl_link, &qa_link)
        };
        if let Err(e) = add_note(sh, key, &text).await {
            sh.event_detail(key, "error", "Could not add the Jira comment", e.to_string());
        }
    }
    after_steps(sh, &b.id, key, &lane.id, &from);
}

/// The user says the ticket is done: no more QA rounds. Open findings stay
/// on the run as notes.
pub async fn mark_done(sh: &S, key: &str) -> Result<()> {
    let run = sh.run_of(key)?;
    if sh.is_live(key) {
        bail!("An agent is at work on {key}. Wait until it stops, then mark the ticket done.");
    }
    let mut notes = run.notes.clone();
    notes.extend(run_findings(&run).iter().map(|f| {
        if f.dismissed.is_empty() {
            format!("Open finding: {}", f.text)
        } else {
            dismissed_note(f)
        }
    }));
    finish_pass(sh, key, &run.qa_summary, notes, true).await;
    Ok(())
}

/// A draft merge request (opened before QA) becomes ready for review.
pub(super) async fn mark_mr_ready(sh: &S, key: &str) {
    let Some(mr) = sh.get_run(key).and_then(|r| r.mr).filter(|m| m.state == "opened" && m.draft) else {
        return;
    };
    let Ok(gl) = sh.gitlab() else { return };
    match gl.mark_ready(&mr).await {
        Ok(m) => {
            sh.update(key, |r| {
                r.event("pr", format!("Merge request !{} is ready for review", m.iid)).detail = m.web_url.clone();
                r.mr = Some(m);
            });
        }
        Err(e) => sh.event_detail(key, "error", "Could not mark the merge request ready", e.to_string()),
    }
}

/// The run's open findings with their proof. Older runs keep only the texts.
pub(super) fn run_findings(run: &Run) -> Vec<prompts::Finding> {
    if run.finding_info.is_empty() {
        run.findings
            .iter()
            .map(|t| prompts::Finding { text: t.clone(), severity: "blocker".into(), ..Default::default() })
            .collect()
    } else {
        run.finding_info.clone()
    }
}

fn dismissed_note(f: &prompts::Finding) -> String {
    format!("You dismissed: {} (your reason: {})", f.text, f.dismissed)
}

/// The user dismisses a finding (with a reason) or takes the dismissal back
/// (`reason` is None). A dismissed finding does not go back to the developer,
/// and QA must not report it again.
pub fn dismiss_finding(sh: &S, key: &str, index: usize, reason: Option<String>) -> Result<()> {
    let run = sh.run_of(key)?;
    if run.phase != Phase::NeedsYou {
        bail!("You can dismiss a finding only when QA failed and the ticket waits for you.");
    }
    let mut list = run_findings(&run);
    let f = list
        .get_mut(index)
        .ok_or_else(|| anyhow!("{key} has no finding {}.", index + 1))?;
    f.dismissed = match reason {
        None => String::new(),
        Some(r) if r.trim().is_empty() => "no reason given".into(),
        Some(r) => r.trim().to_string(),
    };
    sh.update(key, |r| {
        r.findings = list.iter().map(|f| f.text.clone()).collect();
        r.finding_info = list;
    });
    Ok(())
}

/// Sends the QA findings to the implementation thread for a new round.
pub async fn send_back(sh: &S, key: &str) {
    let lane = sh.board(&sh.board_of(key)).agent_lane();
    send_back_in(sh, key, &lane).await
}

pub(super) async fn send_back_in(sh: &S, key: &str, lane: &str) {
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
    let branch = run.work_branch();
    // The findings that the user dismissed stay out. They go last, so that
    // the developer's numbers (1..n of the kept ones) match the run's list.
    let (findings, dismissed): (Vec<_>, Vec<_>) = run_findings(&run).into_iter().partition(|f| f.dismissed.is_empty());
    // With a merge request open, the fixes go to it.
    let push = run.mr_early || run.mr.as_ref().is_some_and(|m| m.state == "opened");
    let msg = prompts::findings_message(key, run.round, &branch, &findings, &run.qa_summary, push);
    sh.update(key, |r| {
        r.round = next;
        r.question.clear();
        r.notes.extend(dismissed.iter().map(dismissed_note));
        r.finding_info = findings.iter().chain(dismissed.iter()).cloned().collect();
        r.findings = r.finding_info.iter().map(|f| f.text.clone()).collect();
        let e = r.event(
            "start",
            format!("Findings sent to the implementation agent · round {next}"),
        );
        if !dismissed.is_empty() {
            e.detail = format!(
                "{} sent, {} dismissed by you",
                findings.len(),
                dismissed.len()
            );
            e.items = dismissed.iter().map(dismissed_note).collect();
        }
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
    let from = arrive(sh, key, lane).await;
    after_steps(sh, &run.board, key, lane, &from);
}
