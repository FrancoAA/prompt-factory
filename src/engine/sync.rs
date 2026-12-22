//! Reads the tickets of the boards from Jira.

use super::lanes::prune_holds;
use super::state::{S, added_at_path, added_card_is_old, hold_key, save_added};
use crate::actions::now;
use crate::config::Config;
use crate::jira::{Jira, Ticket};
use crate::store::save_json;
use anyhow::{Result, anyhow};
use std::collections::BTreeMap;

/// The Jira tickets of the boards: the ones that the user added to a board,
/// and the ones that an agent works on there. A ticket that Jira does not
/// give now (no answer) keeps its last copy, so the board does not lose it.
pub async fn sync(sh: &S) -> Result<()> {
    let jira = sh.jira()?;
    *sh.syncing.lock().unwrap() = true;
    sh.emit();
    let cfg = sh.config();
    let t0 = std::time::Instant::now();
    if sh.me.lock().unwrap().is_none() {
        match jira.myself().await {
            Ok(me) => *sh.me.lock().unwrap() = Some(me),
            Err(e) => {
                *sh.syncing.lock().unwrap() = false;
                crate::debug::error("sync", &format!("Jira sync failed: {e:#}"));
                *sh.sync_error.lock().unwrap() = Some(e.to_string());
                sh.emit();
                return Err(e);
            }
        }
    }
    let wanted = wanted_keys(sh, &cfg);
    let mut keys: Vec<String> = wanted.values().flatten().cloned().collect();
    keys.sort();
    keys.dedup();
    crate::debug::log("sync", &format!("Jira sync of {} tickets started", keys.len()));
    let (mut tickets, error) = read_tickets(&jira, &keys).await;
    // Jira did not give these now: keep the last copy.
    for t in sh.tickets.lock().unwrap().iter() {
        if keys.contains(&t.key) && !tickets.iter().any(|x| x.key == t.key) {
            tickets.push(t.clone());
        }
    }
    {
        // A done card that did not change for 14 days leaves the board.
        // Under the lock: add_to_board can add a key at any time.
        let mut added = sh.added_keys.lock().unwrap();
        let mut times = sh.added_at.lock().unwrap();
        let before = added.clone();
        for (b, list) in added.iter_mut() {
            list.retain(|key| {
                let hk = hold_key(b, key);
                let gone = tickets.iter().any(|t| &t.key == key && added_card_is_old(t, times.get(&hk).map(String::as_str)));
                if gone {
                    times.remove(&hk);
                }
                !gone
            });
        }
        added.retain(|_, list| !list.is_empty());
        if *added != before {
            save_added(&added);
            save_json(&added_at_path(), &*times);
        }
    }
    *sh.syncing.lock().unwrap() = false;
    crate::debug::log("sync", &format!("Jira sync done: {} tickets in {} ms", tickets.len(), crate::debug::ms(t0)));
    // The keys of now: a card added while this sync ran stays, with the ticket that add() read.
    let wanted = wanted_keys(sh, &cfg);
    {
        let mut cur = sh.tickets.lock().unwrap();
        for t in cur.iter() {
            if wanted.values().any(|l| l.contains(&t.key)) && !tickets.iter().any(|x| x.key == t.key) {
                tickets.push(t.clone());
            }
        }
        // The most urgent first, then the newest change.
        tickets.sort_by(|a, b| crate::autopilot::priority_rank(&a.priority).cmp(&crate::autopilot::priority_rank(&b.priority)).then_with(|| b.updated.cmp(&a.updated)));
        *cur = tickets.clone();
    }
    let board_keys: BTreeMap<String, Vec<String>> = wanted
        .into_iter()
        .map(|(b, list)| (b, tickets.iter().filter(|t| list.contains(&t.key)).map(|t| t.key.clone()).collect()))
        .collect();
    *sh.board_keys.lock().unwrap() = board_keys;
    *sh.last_sync.lock().unwrap() = Some(now());
    *sh.sync_error.lock().unwrap() = error.clone();
    prune_holds(sh);
    sh.emit();
    match error {
        Some(e) => Err(anyhow!(e)),
        None => Ok(()),
    }
}

/// By board: the Jira keys that it shows. The tickets the user added, and the
/// tickets of the board's agent runs.
fn wanted_keys(sh: &S, cfg: &Config) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let added = sh.added_keys.lock().unwrap().clone();
    let runs: Vec<(String, String)> = sh.runs.lock().unwrap().values().map(|r| (cfg.board_or_first(&r.board), r.key.clone())).collect();
    let all = added.into_iter().flat_map(|(b, l)| l.into_iter().map(move |k| (b.clone(), k))).chain(runs);
    for (b, key) in all {
        if sh.is_local(&key) || !cfg.boards.iter().any(|x| x.id == b) {
            continue;
        }
        let list = out.entry(b).or_default();
        if !list.contains(&key) {
            list.push(key);
        }
    }
    out
}

/// Reads the tickets from Jira, 100 at a time. When a search fails (for
/// example a key that Jira no longer has), each ticket is read alone. The
/// error is set when Jira gave nothing.
async fn read_tickets(jira: &Jira, keys: &[String]) -> (Vec<Ticket>, Option<String>) {
    use futures_util::{StreamExt, stream};
    let mut out = Vec::new();
    let mut error = None;
    for chunk in keys.chunks(100) {
        let jql = format!("key in ({})", chunk.join(", "));
        match jira.search_max(&jql, chunk.len()).await {
            Ok(list) => out.extend(list),
            Err(e) => {
                crate::debug::log("sync", &format!("Jira search of {} keys failed, reading them one at a time: {e:#}", chunk.len()));
                let found: Vec<(String, Result<Ticket>)> = stream::iter(chunk.iter().cloned())
                    .map(|k| async move {
                        let r = jira.issue(&k).await;
                        (k, r)
                    })
                    .buffered(6)
                    .collect()
                    .await;
                let mut got = 0;
                for (key, r) in found {
                    match r {
                        Ok(t) => {
                            got += 1;
                            out.push(t);
                        }
                        Err(e) => crate::debug::log("sync", &format!("{key}: {e:#}")),
                    }
                }
                if got == 0 {
                    crate::debug::error("sync", &format!("Jira sync failed: {e:#}"));
                    error = Some(e.to_string());
                }
            }
        }
    }
    (out, error)
}

pub(super) async fn refresh_ticket(sh: &S, key: &str) {
    if sh.is_local(key) {
        sh.emit();
        return;
    }
    let Ok(jira) = sh.jira() else { return };
    if let Ok(t) = jira.issue(key).await {
        sh.put_ticket(key, t);
    }
    prune_holds(sh);
    sh.emit();
}
