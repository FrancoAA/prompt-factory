//! The lane of a card, from its Jira status and the holds.

use super::state::{Hold, S, split_hold_key};
use crate::config::{Board, Lane};
use crate::jira::{Ticket, Transition};

/// Where a status that no lane lists shows until the user chooses its lane.
/// Only Jira's category counts (no status names: each company names its
/// statuses in its own way): new → the first lane; done → the done lane;
/// the others → the work lane. A move never sets such a status.
pub fn category_lane(category: &str, b: &Board) -> String {
    match category {
        "new" => b.first_lane(),
        "done" => b.done_lane(),
        _ => b.work_lane(),
    }
}

/// True when the user chose a place for the status: a lane lists it, or it is in "no lane".
pub fn status_placed(b: &Board, status: &str) -> bool {
    let s = status.to_lowercase();
    b.no_lane.contains(&s) || b.lanes.iter().any(|l| l.statuses.contains(&s))
}

/// The lane of a Jira status: the lane that lists it, else the automatic rules.
pub fn status_lane(status: &str, category: &str, b: &Board) -> String {
    b.lanes
        .iter()
        .find(|l| l.statuses.iter().any(|s| s.eq_ignore_ascii_case(status)))
        .map_or_else(|| category_lane(category, b), |l| l.id.clone())
}

/// The lane of a ticket. A lane label wins over the status, but not for a
/// ticket that is done in Jira.
pub fn lane_for(t: &Ticket, b: &Board) -> String {
    if t.local {
        return t.lane.clone();
    }
    if t.status_category != "done"
        && let Some(l) = b.lanes.iter().find(|l| {
            !l.label.is_empty() && t.labels.iter().any(|x| x.eq_ignore_ascii_case(&l.label))
        })
    {
        return l.id.clone();
    }
    status_lane(&t.status, &t.status_category, b)
}

pub fn lane_name(b: &Board, id: &str) -> String {
    b.lane(id).map_or_else(|| id.to_string(), |l| l.name.clone())
}

/// The lane where the board shows a ticket: the held lane while the hold
/// applies (see `Hold`), else `lane_for`.
pub fn board_lane(t: &Ticket, hold: Option<&Hold>, b: &Board) -> String {
    match hold {
        Some(h) if !t.local && h.applies(t, b) => h.lane.clone(),
        _ => lane_for(t, b),
    }
}

/// The lane where `board` shows the ticket now. Empty when the ticket is not on the board.
pub fn ticket_lane(sh: &S, board: &str, key: &str) -> String {
    let b = sh.board(board);
    sh.ticket(key)
        .map(|t| board_lane(&t, sh.hold(&b.id, key).as_ref(), &b))
        .unwrap_or_default()
}

/// Removes the holds that end: Jira changed the status (Jira wins), the
/// ticket is gone from the board, or the board is gone. A run on that board
/// gets an event when Jira moved its card.
pub(super) fn prune_holds(sh: &S) {
    let cfg = sh.config();
    let tickets = sh.tickets.lock().unwrap().clone();
    let holds = sh.holds.lock().unwrap().clone();
    for (hk, h) in holds {
        let (board, key) = split_hold_key(&hk);
        let Some(b) = cfg.boards.iter().find(|b| b.id == board) else {
            sh.set_hold(board, key, None);
            continue;
        };
        match tickets.iter().find(|t| t.key == key) {
            Some(t) if h.applies(t, b) => {}
            Some(t) => {
                sh.set_hold(board, key, None);
                let lane = lane_name(b, &lane_for(t, b));
                if sh.board_of(key) == b.id {
                    sh.event(key, "jira", format!("Jira status changed to {}: the card follows Jira to {lane}", t.status));
                }
            }
            // Gone from the board. "Sync off" is the user's choice: it stays,
            // also when Jira did not answer for the ticket this time.
            None if !h.unsynced && !sh.is_local(key) => sh.set_hold(board, key, None),
            None => {}
        }
    }
}

/// True when a ticket with this Jira status may stay in `lane` with no
/// warning: the lane is between the first and the done lane, it names no
/// status and no label, Jira says the work is under way, and the user put
/// the status in no lane of its own. Jira projects often have one In
/// Progress status for all the middle lanes of a board (plan, test, review).
pub fn status_fits(b: &Board, lane: &str, status: &str, category: &str) -> bool {
    b.lane(lane).is_some_and(|l| {
        l.statuses.is_empty() && l.drop_status.is_empty() && l.label.is_empty()
    }) && category == "indeterminate"
        && !status_placed(b, status)
        && lane != b.first_lane()
        && lane != b.done_lane()
}

/// The Jira transition to put a ticket in `lane`, best first:
/// 1. the lane's drop status, unless the lane only shows it;
/// 2. the status the ticket had the last time the pipeline put it in this lane;
/// 3. the other statuses that the lane lists, in their order.
///
/// Only the statuses that the user put in the lane count, never a guess from
/// a status name or category, and never a status that the lane only shows
/// (`view_only`, for example a status that closes the ticket).
pub(super) fn pick_transition<'a>(transitions: &'a [Transition], lane: &Lane, remembered: &str) -> Option<&'a Transition> {
    let is = |t: &Transition, s: &str| !s.is_empty() && t.to_status.eq_ignore_ascii_case(s);
    let settable = |s: &String| !lane.view_only.iter().any(|v| v.eq_ignore_ascii_case(s));
    let listed = |s: &str| lane.statuses.iter().filter(|x| settable(x)).any(|x| x.eq_ignore_ascii_case(s));
    transitions
        .iter()
        .find(|t| settable(&lane.drop_status) && is(t, &lane.drop_status))
        .or_else(|| transitions.iter().find(|t| listed(remembered) && is(t, remembered)))
        .or_else(|| {
            lane.statuses
                .iter()
                .filter(|s| settable(s))
                .find_map(|s| transitions.iter().find(|t| is(t, s)))
        })
}

/// Why Jira did not move a ticket from `status` to `lane`, with the moves that Jira allows now.
pub(super) fn no_move_text(transitions: &[Transition], lane: &Lane, status: &str) -> String {
    let settable: Vec<&String> = lane.statuses.iter().filter(|s| !lane.view_only.contains(s)).collect();
    let mut text = if settable.is_empty() && lane.drop_status.is_empty() {
        format!("{} lists no Jira status that a move may set. Choose its statuses in Settings → Lanes.", lane.name)
    } else {
        format!("Jira has no move from {status} to a status of {}.", lane.name)
    };
    if !transitions.is_empty() {
        let allowed: Vec<&str> = transitions.iter().map(|t| t.to_status.as_str()).collect();
        text.push_str(&format!(" From {status}, Jira allows: {}.", allowed.join(", ")));
    }
    text
}
