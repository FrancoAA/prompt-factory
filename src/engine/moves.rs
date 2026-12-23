//! Moves a card to a lane: the Jira status follows, and the lane steps start.

use super::lanes::{lane_for, lane_name, no_move_text, pick_transition, status_fits, status_lane, ticket_lane};
use super::model::Phase;
use super::mrs::request_mr;
use super::qa::{send_back_in, start_qa_in};
use super::state::{Hold, S};
use super::sync::refresh_ticket;
use crate::actions;
use crate::config::{Board, LaneStep, step};
use anyhow::{Result, anyhow, bail};
use serde::Serialize;

/// What a move did in Jira. `problem` is set when Jira did not follow the
/// card: the board then holds the card in the lane (see `place`).
pub struct Moved {
    pub text: String,
    pub problem: Option<String>,
}

/// Puts the card in the lane. The ticket also moves in Jira when the board
/// says so (`Board::jira_follows_moves`); else the board holds the card in
/// the lane and offers the Jira move. It runs no lane action (see
/// `enter_lane`).
pub async fn place(sh: &S, board: &str, key: &str, target: &str) -> Result<Moved> {
    let follow = sh.board(board).jira_follows_moves();
    place_as(sh, board, key, target, follow).await
}

/// `place`, with the Jira move chosen by the caller. With `jira` the ticket
/// moves in Jira when Jira can follow. When Jira cannot (no move from the
/// status, a refusal, an error), the board holds the card in the lane and
/// `problem` says why. A ticket with the status sync off moves on the board
/// only.
async fn place_as(sh: &S, board: &str, key: &str, target: &str, jira: bool) -> Result<Moved> {
    let b = sh.board(board);
    if b.lane(target).is_none() {
        bail!("The board has no lane \"{target}\".");
    }
    if sh.is_local(key) {
        // A local task has no status: its lane is where it is.
        crate::tasks::set_lane(sh, key, target)?;
        return Ok(Moved { text: String::new(), problem: None });
    }
    sh.add_to_board(&b.id, key);
    if let Some(h) = sh.hold(&b.id, key).filter(|h| h.unsynced) {
        sh.set_hold(&b.id, key, Some(Hold { lane: target.to_string(), ..h }));
        sh.emit();
        return Ok(Moved { text: String::new(), problem: None });
    }
    // Autopilot's lane ("Up next") has no Jira status: Jira does not change,
    // and the card shows no warning for it. (A move to another board-only
    // lane still asks Jira: it removes the label of the lane it leaves.)
    let up_next = target == b.autopilot.from_lane && b.board_only(target);
    if !jira || up_next {
        match sh.ticket(key) {
            Some(t) if lane_for(&t, &b) == target => sh.set_hold(&b.id, key, None),
            Some(t) => {
                let fits = up_next || status_fits(&b, target, &t.status, &t.status_category);
                sh.set_hold(&b.id, key, Some(Hold { lane: target.to_string(), status: t.status, fits, board_only: true, ..Default::default() }));
            }
            None => {}
        }
        sh.emit();
        return Ok(Moved { text: String::new(), problem: None });
    }
    let moved = match move_jira(sh, &b, key, target).await {
        Ok(m) => m,
        Err(e) => Moved { text: String::new(), problem: Some(e.to_string()) },
    };
    let mine = sh.board_of(key) == b.id;
    match sh.ticket(key) {
        Some(t) if lane_for(&t, &b) == target => {
            sh.set_hold(&b.id, key, None);
            if mine {
                sh.update(key, |r| {
                    r.lane_status.insert(target.to_string(), t.status.clone());
                });
            }
        }
        Some(t) => {
            let fits = moved.problem.is_none() && status_fits(&b, target, &t.status, &t.status_category);
            let reason = match &moved.problem {
                Some(p) => p.clone(),
                None if fits => String::new(),
                None => format!("Jira has no status for {} after the move.", lane_name(&b, target)),
            };
            sh.set_hold(&b.id, key, Some(Hold { lane: target.to_string(), status: t.status, reason, fits, ..Default::default() }));
        }
        None => {}
    }
    sh.emit();
    Ok(moved)
}

/// Moves the ticket in Jira. Jira with no move to the lane or a refused move
/// is a `problem`, not an error: the lane labels are still set, and `place`
/// holds the card in the lane on the board.
async fn move_jira(sh: &S, b: &Board, key: &str, target: &str) -> Result<Moved> {
    let lane = b
        .lane(target)
        .cloned()
        .ok_or_else(|| anyhow!("The board has no lane \"{target}\"."))?;
    let jira = sh.jira()?;
    let ticket = match sh.ticket(key) {
        Some(t) => t,
        None => jira.issue(key).await?,
    };
    let remembered = |lane: &str| {
        sh.get_run(key)
            .filter(|r| r.board == b.id)
            .and_then(|r| r.lane_status.get(lane).cloned())
            .unwrap_or_default()
    };
    let current = status_lane(&ticket.status, &ticket.status_category, b);
    let mut done = Vec::new();
    let mut problem = None;

    if current != target {
        let transitions = jira.transitions(key).await?;
        let pick = pick_transition(&transitions, &lane, &remembered(target)).or_else(|| {
            // QA with no QA status: a ticket before the agent's lane (To Do)
            // reaches the agent's lane first, then the label marks QA. Never
            // from a lane after it: that would move the ticket back in Jira.
            let agent = b.agent_lane();
            let pos = |id: &str| b.lanes.iter().position(|l| l.id == id);
            let before = matches!((pos(&current), pos(&agent)), (Some(c), Some(a)) if c < a);
            if target == b.qa_lane() && !lane.label.is_empty() && before {
                let ip = b.lane(&agent)?;
                pick_transition(&transitions, ip, &remembered(&agent))
            } else {
                None
            }
        });
        match pick {
            Some(t) => match jira.do_transition(key, &t.id).await {
                Ok(()) => done.push(format!("{} → {}", ticket.status, t.to_status)),
                Err(e) => {
                    problem = Some(format!("Jira refused the move from {} to {}: {e}", ticket.status, t.to_status));
                }
            },
            // No status for this lane: the lane label marks it (below).
            None if !lane.label.is_empty() => {}
            // Jira's status already fits the lane: `place` holds the card quietly.
            None if status_fits(b, target, &ticket.status, &ticket.status_category) => {}
            None => problem = Some(no_move_text(&transitions, &lane, &ticket.status)),
        }
    }

    // Lane labels: the target lane's label when Jira has no status for it,
    // and no label of another lane.
    let after = jira.issue(key).await.ok();
    let after_lane = after
        .as_ref()
        .map(|t| status_lane(&t.status, &t.status_category, b))
        .unwrap_or_else(|| target.to_string());
    let labels = after.as_ref().map_or(&ticket.labels, |t| &t.labels);
    for l in b.lanes.iter().filter(|l| !l.label.is_empty()) {
        let has = labels.iter().any(|x| x.eq_ignore_ascii_case(&l.label));
        let want = l.id == target && after_lane != target;
        if want && !has {
            jira.set_label(key, &l.label, true).await?;
            done.push(format!("added label {}", l.label));
        } else if !want && has {
            jira.set_label(key, &l.label, false).await?;
            done.push(format!("removed label {}", l.label));
        }
    }
    refresh_ticket(sh, key).await;
    let text = if done.is_empty() && problem.is_none() {
        format!("already in {}", lane.name)
    } else {
        done.join(", ")
    };
    Ok(Moved { text, problem })
}

/// `place` for the agent pipeline. Records the result as run events and
/// returns the lane the card came from, for `after_steps`.
///
/// When Jira cannot show the lane, the board holds the card in the lane while
/// the Jira status stays as it is: the card shows where the agent works.
pub(super) async fn arrive(sh: &S, key: &str, target: &str) -> String {
    let board = sh.board_of(key);
    let from = ticket_lane(sh, &board, key);
    // No lane for this step on the board (for example, a board without QA): the card stays.
    if target.is_empty() {
        return from;
    }
    let res = place(sh, &board, key, target).await;
    let name = lane_name(&sh.board(&board), target);
    let status = sh.ticket(key).map(|t| t.status).unwrap_or_default();
    sh.update(key, |r| match &res {
        Ok(m) => {
            if !m.text.is_empty() {
                r.event("jira", format!("Jira: {}", m.text));
            }
            // A refused move is not a quiet Jira step: the ticket is not where the board shows it.
            if let Some(p) = &m.problem {
                r.event("warn", format!("Jira stays in {status}; the board shows the card in {name}")).detail = p.clone();
            } else if held_board_only(sh, &board, key, target) {
                r.event("jira", format!("Moved to {name} on the board only; Jira stays in {status}"));
            }
        }
        Err(e) => {
            r.event("error", format!("Could not move the ticket to {name}")).detail = e.to_string();
        }
    });
    from
}

/// True when the board holds the card in `lane` after a board-only move,
/// and Jira's status does not fit that lane.
fn held_board_only(sh: &S, board: &str, key: &str, lane: &str) -> bool {
    sh.hold(board, key).is_some_and(|h| h.board_only && !h.fits && h.lane == lane)
}

/// Autopilot moves a card on its run's board: the board places it and runs the lane's steps.
pub async fn move_by_autopilot(sh: &S, key: &str, lane: &str) {
    let from = arrive(sh, key, lane).await;
    after_steps(sh, &sh.board_of(key), key, lane, &from);
}

fn is_start(s: &LaneStep) -> bool {
    s.action == step::START_AGENT || s.action == step::START_QA
}

/// True when the lane starts the agent or QA (`what`) for a card from `from`.
pub(super) fn lane_starts(b: &Board, lane: &str, from: &str, what: &str) -> bool {
    b.lane(lane).is_some_and(|l| l.steps_from(from).iter().any(|s| s.action == what))
}

/// A card dropped on a lane (or moved with "Move to"): move the ticket in
/// Jira, then run the lane's steps for a card from its lane. The start dialog
/// for "Start agent" is the page's job; here that step only sends waiting QA
/// findings back.
///
/// Returns why Jira did not follow, when it did not: the card stays in the
/// lane on the board all the same.
pub async fn enter_lane(sh: &S, board: &str, key: &str, lane_id: &str) -> Result<Option<String>> {
    let b = sh.board(board);
    if b.lane(lane_id).is_none() {
        bail!("The board has no lane \"{lane_id}\".");
    }
    let from = ticket_lane(sh, &b.id, key);
    // A run on another board is that board's work: this board's lanes do not start or send back its agents.
    let run = sh.get_run(key).filter(|r| r.board == b.id);
    let idle = !sh.is_live(key);
    if idle
        && lane_starts(&b, lane_id, &from, step::START_QA)
        && run.as_ref().is_some_and(|r| {
            r.impl_thread.as_ref().is_some_and(|t| !t.id.is_empty()) && r.phase != Phase::Passed
        })
    {
        start_qa_in(sh, key, lane_id).await?;
        return Ok(None);
    }
    if idle
        && lane_starts(&b, lane_id, &from, step::START_AGENT)
        && run
            .as_ref()
            .is_some_and(|r| !r.findings.is_empty() && r.phase == Phase::NeedsYou)
    {
        send_back_in(sh, key, lane_id).await;
        return Ok(None);
    }
    let moved = place(sh, &b.id, key, lane_id).await?;
    after_steps(sh, &b.id, key, lane_id, &from);
    Ok(moved.problem)
}

/// Runs the lane's other steps (merge request, comment, custom actions) for a
/// card that came from `from`, one after the other, in the background. Each
/// step runs also when the one before it failed. Results go in the action log.
pub fn after_steps(sh: &S, board: &str, key: &str, lane_id: &str, from: &str) {
    if from == lane_id {
        return;
    }
    let b = sh.board(board);
    let Some(lane) = b.lane(lane_id).cloned() else { return };
    let steps: Vec<LaneStep> = lane.steps_from(from).into_iter().filter(|s| !is_start(s)).collect();
    if steps.is_empty() {
        return;
    }
    let mv = actions::Moving {
        board: b.id.clone(),
        by_hand: false,
        message: String::new(),
        lane: lane.name,
        from: if from.is_empty() { String::new() } else { lane_name(&b, from) },
    };
    let (sh, key) = (sh.clone(), key.to_string());
    tauri::async_runtime::spawn(async move {
        for s in steps {
            match s.action.as_str() {
                step::OPEN_MR => {
                    let run = sh.get_run(&key);
                    let open = run.as_ref().is_some_and(|r| r.mr.as_ref().is_some_and(|m| m.state == "opened"));
                    if run.as_ref().is_some_and(|r| r.no_change) {
                        sh.event(&key, "info", "No merge request: the agent changed nothing");
                    } else if run.is_some() && !sh.is_live(&key) && !open {
                        request_mr(&sh, &key).await;
                    }
                }
                step::COMMENT => {
                    if !s.comment.is_empty() {
                        actions::comment(&sh, &key, &s.comment, &mv).await;
                    }
                }
                // The merge itself waits for the approvals and the pipeline (autopilot::merges).
                step::MERGE => {
                    sh.event(&key, "info", "Merges when the merge request is approved and its pipeline passes");
                }
                id => {
                    if let Some(stage) = step::stage_id(id) {
                        crate::stages::run(&sh, &mv.board, &key, stage, &mv).await;
                    } else if let Some(a) = sh.config().action(id).cloned() {
                        actions::run(&sh, &key, &a, &mv).await;
                    }
                }
            }
        }
    });
}

/// "Move in Jira" and "Try Jira again": moves the ticket in Jira to the lane
/// where the board holds the card. The card stays there when Jira still
/// cannot follow.
pub async fn retry_hold(sh: &S, board: &str, key: &str) -> Result<()> {
    let h = sh.hold(board, key).ok_or_else(|| anyhow!("Jira already shows {key} in its lane."))?;
    place_as(sh, board, key, &h.lane, true).await?;
    Ok(())
}

/// A status that Jira allows from the ticket's status, with the lane it puts the card in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusMove {
    pub id: String,
    pub name: String,
    pub to_status: String,
    pub lane: String,
    pub lane_name: String,
}

pub async fn status_moves(sh: &S, board: &str, key: &str) -> Result<Vec<StatusMove>> {
    let b = sh.board(board);
    let list = sh.jira()?.transitions(key).await?;
    Ok(list
        .into_iter()
        .map(|t| {
            let lane = status_lane(&t.to_status, &t.to_category, &b);
            StatusMove { lane_name: lane_name(&b, &lane), lane, id: t.id, name: t.name, to_status: t.to_status }
        })
        .collect())
}

/// "Set a Jira status…": changes the status in Jira only. The card stays in
/// its lane on the board; when the new status is not a status of that lane,
/// the board holds it there.
pub async fn set_jira_status(sh: &S, board: &str, key: &str, transition: &str) -> Result<()> {
    let b = sh.board(board);
    let here = ticket_lane(sh, &b.id, key);
    let before = sh.ticket(key).map(|t| t.status).unwrap_or_default();
    let unsynced = sh.hold(&b.id, key).is_some_and(|h| h.unsynced);
    sh.jira()?.do_transition(key, transition).await?;
    refresh_ticket(sh, key).await;
    let Some(t) = sh.ticket(key) else { return Ok(()) };
    sh.event(key, "jira", format!("Jira: {before} → {} (set by hand)", t.status));
    if unsynced {
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, unsynced, ..Default::default() }));
    } else if lane_for(&t, &b) == here || here.is_empty() {
        sh.set_hold(&b.id, key, None);
    } else if status_fits(&b, &here, &t.status, &t.status_category) {
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, fits: true, ..Default::default() }));
    } else {
        let reason = format!("{} is not a status of {}.", t.status, lane_name(&b, &here));
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, reason, unsynced, ..Default::default() }));
    }
    sh.emit();
    Ok(())
}

/// Turns the status sync of a ticket off or on. Off: the card stays in its
/// lane whatever Jira says, and moves change the board only. On: Jira gets
/// the card's lane again when it can.
pub async fn set_status_sync(sh: &S, board: &str, key: &str, on: bool) -> Result<()> {
    if sh.is_local(key) {
        bail!("A local task has no Jira status.");
    }
    let b = sh.board(board);
    let t = sh.ticket(key).ok_or_else(|| anyhow!("{key} is not on the board."))?;
    let here = ticket_lane(sh, &b.id, key);
    if !on {
        sh.set_hold(&b.id, key, Some(Hold { lane: here, status: t.status, unsynced: true, ..Default::default() }));
        sh.event(key, "jira", "Status sync off: the card stays where you put it".to_string());
        sh.emit();
        return Ok(());
    }
    let Some(h) = sh.hold(&b.id, key) else { return Ok(()) };
    sh.set_hold(&b.id, key, None);
    sh.event(key, "jira", "Status sync on".to_string());
    if lane_for(&t, &b) == h.lane {
        sh.emit();
        return Ok(());
    }
    place_as(sh, &b.id, key, &h.lane, true).await?;
    Ok(())
}
