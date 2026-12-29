//! Takes cards off a board: the × of a card, the Delete key, and Clear done
//! cards. One action for all cards: a Jira ticket leaves the board (Jira does
//! not change), a local task is deleted, and the source of a merge request
//! card does not add it again. The card's agent run goes to the stats. The
//! user gets no question first, so each removal can be undone while Prompt
//! Factory runs (the last `MAX_UNDO` ones).

use crate::engine::{self, Hold, Phase, Run, S};
use crate::jira::Ticket;
use crate::tasks::{Dismissed, Task};
use anyhow::{Result, anyhow, bail};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_UNDO: usize = 20;

/// What a removed card had, to put it back.
struct Gone {
    board: String,
    key: String,
    /// A local task or a merge request card, with its place in the store.
    task: Option<(usize, Task)>,
    /// A Jira ticket: its last copy, and its place on the board.
    ticket: Option<(usize, Ticket)>,
    /// The user added the ticket: the time (empty: not known).
    added: Option<String>,
    hold: Option<Hold>,
    run: Option<Run>,
}

static UNDO: Mutex<VecDeque<(u64, Vec<Gone>)>> = Mutex::new(VecDeque::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

/// The result of `remove`.
pub struct Removed {
    /// The number for `undo`.
    pub id: u64,
    pub keys: Vec<String>,
    /// Cards that stay, because an agent works on them.
    pub busy: Vec<String>,
}

/// True when an agent, a stage or an action works on the card now.
fn busy(sh: &S, board: &str, key: &str) -> bool {
    let cfg = sh.config();
    let run = sh.get_run(key).filter(|r| cfg.board_or_first(&r.board) == board);
    run.is_some_and(|r| sh.is_live(key) || sh.is_settling(key) || matches!(r.phase, Phase::Implementing | Phase::Qa))
        || sh.action_runs.lock().unwrap().iter().any(|r| r.key == key && r.state == "running" && (r.board.is_empty() || r.board == board))
}

/// Takes the cards off the board. Cards with a working agent stay.
pub fn remove(sh: &S, board: &str, keys: &[String]) -> Result<Removed> {
    let cfg = sh.config();
    let board = cfg.board_or_first(board);
    let (stay, go): (Vec<&String>, Vec<&String>) = keys.iter().partition(|k| busy(sh, &board, k));
    let stay: Vec<String> = stay.into_iter().cloned().collect();

    // What each card has now. A key with no card on this board is left out.
    let mut gone: Vec<Gone> = Vec::new();
    {
        let on_board = sh.board_keys.lock().unwrap().get(&board).cloned().unwrap_or_default();
        let added = sh.added_keys.lock().unwrap().get(&board).cloned().unwrap_or_default();
        let times = sh.added_at.lock().unwrap().clone();
        let tickets = sh.tickets.lock().unwrap().clone();
        let tasks = sh.tasks.lock().unwrap().tasks.clone();
        for key in go {
            if gone.iter().any(|g| &g.key == key) {
                continue;
            }
            let task = tasks.iter().position(|t| &t.key == key && cfg.board(&t.board).id == board).map(|i| (i, tasks[i].clone()));
            let place = on_board.iter().position(|k| k == key);
            let run = sh.get_run(key).filter(|r| cfg.board_or_first(&r.board) == board);
            let was_added = added.contains(key);
            if task.is_none() && place.is_none() && !was_added && run.is_none() {
                continue;
            }
            gone.push(Gone {
                board: board.clone(),
                key: key.clone(),
                ticket: if task.is_some() { None } else { tickets.iter().find(|t| &t.key == key).map(|t| (place.unwrap_or(on_board.len()), t.clone())) },
                task,
                added: was_added.then(|| times.get(&engine::hold_key(&board, key)).cloned().unwrap_or_default()),
                hold: sh.hold(&board, key),
                run,
            });
        }
    }
    if gone.is_empty() {
        match stay.first() {
            Some(key) => bail!("An agent is at work on {key}. Stop it in T3 Code first."),
            None => bail!("The card is not on the board."),
        }
    }
    let has = |key: &str| gone.iter().any(|g| g.key == key);

    // The tasks first: only this step can fail.
    if gone.iter().any(|g| g.task.is_some()) {
        crate::tasks::change(sh, |store| {
            for g in &gone {
                if let Some((_, t)) = &g.task {
                    store.tasks.retain(|x| x.key != g.key);
                    // A source of the board must not add it again.
                    if t.mr.is_some() {
                        store.dismissed.push(Dismissed { board: board.clone(), key: g.key.clone() });
                    }
                }
            }
            Ok(())
        })?;
    }
    {
        let mut runs = sh.runs.lock().unwrap();
        for g in gone.iter().filter(|g| g.run.is_some()) {
            if let Some(r) = runs.remove(&g.key) {
                crate::stats::archive(&r);
            }
        }
    }
    sh.save_runs();
    sh.change_added(|added, times| {
        if let Some(list) = added.get_mut(&board) {
            list.retain(|k| !has(k));
        }
        for g in &gone {
            times.remove(&engine::hold_key(&board, &g.key));
        }
    });
    if let Some(list) = sh.board_keys.lock().unwrap().get_mut(&board) {
        list.retain(|k| !has(k));
    }
    for g in &gone {
        sh.set_hold(&board, &g.key, None);
    }
    let out: Vec<String> = gone.iter().map(|g| g.key.clone()).collect();
    crate::debug::log("board", &format!("Removed from {board}: {}", out.join(", ")));
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    {
        let mut undo = UNDO.lock().unwrap();
        undo.push_back((id, gone));
        while undo.len() > MAX_UNDO {
            undo.pop_front();
        }
    }
    sh.emit();
    Ok(Removed { id, keys: out, busy: stay })
}

/// Puts `item` at its old place, or at the end of a list that is shorter now.
fn put_back<T>(list: &mut Vec<T>, place: usize, item: T) {
    list.insert(place.min(list.len()), item);
}

/// Puts the cards of a removal back, with their runs. A card that came back
/// by itself (the user added the ticket again) keeps what it has now.
pub fn undo(sh: &S, id: u64) -> Result<()> {
    let gone = {
        let mut undo = UNDO.lock().unwrap();
        let i = undo.iter().position(|(n, _)| *n == id).ok_or_else(|| anyhow!("It is too late to undo this."))?;
        undo.remove(i).map(|(_, g)| g).unwrap_or_default()
    };
    if gone.iter().any(|g| g.task.is_some()) {
        let res = crate::tasks::change(sh, |store| {
            // In the old order, so that each place is right again.
            let mut tasks: Vec<&(usize, Task)> = gone.iter().filter_map(|g| g.task.as_ref()).collect();
            tasks.sort_by_key(|(i, _)| *i);
            for (i, t) in tasks {
                if !store.tasks.iter().any(|x| x.key == t.key) {
                    put_back(&mut store.tasks, *i, t.clone());
                }
            }
            store.dismissed.retain(|d| !gone.iter().any(|g| g.key == d.key && g.board == d.board));
            Ok(())
        });
        if let Err(e) = res {
            // Not saved: the user can try again.
            UNDO.lock().unwrap().push_back((id, gone));
            return Err(e);
        }
    }
    {
        let mut runs = sh.runs.lock().unwrap();
        for r in gone.iter().filter_map(|g| g.run.as_ref()) {
            runs.entry(r.key.clone()).or_insert_with(|| r.clone());
        }
    }
    sh.save_runs();
    sh.change_added(|added, times| {
        for g in &gone {
            let Some(at) = &g.added else { continue };
            let list = added.entry(g.board.clone()).or_default();
            if !list.contains(&g.key) {
                list.push(g.key.clone());
                if !at.is_empty() {
                    times.insert(engine::hold_key(&g.board, &g.key), at.clone());
                }
            }
        }
    });
    let mut tickets: Vec<(&Gone, &(usize, Ticket))> = gone.iter().filter_map(|g| g.ticket.as_ref().map(|t| (g, t))).collect();
    tickets.sort_by_key(|(_, (i, _))| *i);
    for (g, (i, t)) in tickets {
        {
            // A sync after the removal dropped the copy.
            let mut cur = sh.tickets.lock().unwrap();
            if !cur.iter().any(|x| x.key == t.key) {
                cur.push(t.clone());
            }
        }
        let mut keys = sh.board_keys.lock().unwrap();
        let list = keys.entry(g.board.clone()).or_default();
        if !list.contains(&g.key) {
            put_back(list, *i, g.key.clone());
        }
    }
    for g in &gone {
        if g.hold.is_some() {
            sh.set_hold(&g.board, &g.key, g.hold.clone());
        }
    }
    sh.emit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_go_back_to_their_places() {
        let all = ["a", "b", "c", "d", "e"];
        let mut list = vec!["b", "d"];
        for (i, k) in all.iter().enumerate().filter(|(_, k)| !["b", "d"].contains(k)) {
            put_back(&mut list, i, *k);
        }
        assert_eq!(list, all);
        // Shorter now: the end.
        let mut list = vec!["a"];
        put_back(&mut list, 4, "e");
        assert_eq!(list, ["a", "e"]);
    }
}
