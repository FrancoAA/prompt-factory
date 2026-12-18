//! Board sources: cards that come from outside Jira.
//!
//! A GitLab source makes a card for each open merge request that it finds
//! (review requested from me, assigned to me, made by me, or all of some
//! projects). The card is a local task (see tasks.rs) with the key
//! `group/app!12`, the source's id and the merge request, so lanes, moves,
//! comments, stages and agents work on it as on any local task.
//!
//! Each minute the sources are read again:
//! - A new merge request makes a card in the source's lane. When the source
//!   says so, the lane's steps run (for example a review stage).
//! - A card that is found again gets the new title, description and labels.
//! - A merge request that the source no longer finds is read alone. Merged or
//!   closed: its card goes to the source's done lane. Still open (for example,
//!   the review is no longer requested): the card leaves the board, unless
//!   an agent or a stage works on it or waits for the user.
//! - A card of a merged or closed merge request leaves the board after 14 days.
//! - A card that the user removed does not come back while a source finds it.
//!
//! The merge requests that the user picked (see adding_mrs.rs) are cards with
//! no source. They are read again too, but only the user takes them away.
//!
//! An MR found by two sources is one card, on the first board that finds it.

use crate::actions::now;
use crate::config::{Board, MrSource};
use crate::engine::{FoundMr, S};
use crate::gitlab::{MergeRequest, SourceMr};
use crate::tasks::Task;
use futures_util::{StreamExt, stream};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

/// The card key of a merge request: GitLab's own reference, `group/app!12`.
pub fn key_of(mr: &MergeRequest) -> String {
    format!("{}!{}", mr.project_path, mr.iid)
}

/// The last read of a source, for Settings → Board → Sources.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    /// The merge requests that it found.
    pub count: usize,
    /// Why the last read failed. Empty: it worked.
    pub error: String,
    pub checked: String,
}

/// The status key of a source: `board|source`.
pub fn status_key(board: &str, source: &str) -> String {
    format!("{board}|{source}")
}

/// True when an agent or a stage works on the card or waits for the user:
/// the card stays.
fn busy(sh: &S, key: &str) -> bool {
    sh.get_run(key).is_some()
        || sh
            .action_runs
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.key == key && !r.cleared && matches!(r.state.as_str(), "running" | "waits" | "input"))
}

/// The lane for a merged or closed merge request of a card.
fn done_lane(b: &Board, source: &str) -> String {
    b.source(source).map(|s| s.done_lane.clone()).filter(|l| b.lane(l).is_some()).unwrap_or_else(|| b.done_lane())
}

/// Shows the MR on the card: the board reads `found_mrs`, and the minute
/// refresh keeps its pipeline and approvals current there. A newer copy that
/// is there already stays.
pub fn show_mr(sh: &S, key: &str, mr: &MergeRequest) {
    let mut found = sh.found_mrs.lock().unwrap();
    let same = found.get(key).and_then(|f| f.mr.as_ref()).is_some_and(|m| m.iid == mr.iid && m.project_path == mr.project_path && m.state == mr.state);
    if !same {
        found.insert(key.to_string(), FoundMr { mr: Some(mr.clone()), checked: std::time::Instant::now(), searched: true });
    }
}

/// Makes or updates the cards of what the sources found. Returns the new
/// cards whose lane steps must run: (board, key, lane).
fn apply_found(sh: &S, found: &[(String, MrSource, Vec<SourceMr>)]) -> Vec<(String, String, String)> {
    let mut arrivals = Vec::new();
    // By board: a card is updated by what its own board's sources found.
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let res = crate::tasks::change(sh, |store| {
        for (board, src, list) in found {
            for f in list {
                let key = key_of(&f.mr);
                if !seen.insert((board.clone(), key.clone())) {
                    continue;
                }
                // The user removed this card from the board.
                if store.is_dismissed(board, &key) {
                    continue;
                }
                match store.tasks.iter_mut().find(|t| t.key == key) {
                    // A card of another board, or a card the user made with this key: leave it.
                    Some(t) if t.board != *board || t.mr.is_none() => {}
                    Some(t) => {
                        let reopened = t.mr.as_ref().is_some_and(|m| m.state != "opened");
                        let changed = t.summary != f.mr.title || t.description != f.description || t.labels != f.labels || reopened;
                        t.summary = f.mr.title.clone();
                        t.description = f.description.clone();
                        t.labels = f.labels.clone();
                        if reopened {
                            t.lane = src.lane.clone();
                        }
                        t.mr = Some(f.mr.clone());
                        if changed {
                            t.updated = now();
                        }
                    }
                    None => {
                        let at = now();
                        store.tasks.push(Task {
                            key: key.clone(),
                            summary: f.mr.title.clone(),
                            description: f.description.clone(),
                            issue_type: "Merge request".into(),
                            priority: "Medium".into(),
                            labels: f.labels.clone(),
                            board: board.clone(),
                            lane: src.lane.clone(),
                            created: if f.created.is_empty() { at.clone() } else { f.created.clone() },
                            updated: at,
                            comments: vec![],
                            source: src.id.clone(),
                            mr: Some(f.mr.clone()),
                            bot: String::new(),
                        });
                        if src.run_steps {
                            arrivals.push((board.clone(), key.clone(), src.lane.clone()));
                        }
                    }
                }
            }
        }
        Ok(())
    });
    if let Err(e) = res {
        crate::debug::error("sources", &format!("Could not save the cards of the sources: {e:#}"));
        return Vec::new();
    }
    for (_, _, list) in found {
        for f in list {
            show_mr(sh, &key_of(&f.mr), &f.mr);
        }
    }
    arrivals
}

/// Reads the merge requests that the user picked and that are not merged.
/// `status` gets one entry for each board with such cards (the source part of its key is empty).
async fn read_picked(sh: &S, gl: &crate::gitlab::GitLab, status: &mut BTreeMap<String, SourceStatus>) -> Vec<SourceMr> {
    let cards: Vec<(String, MergeRequest)> = {
        let cfg = sh.config();
        let store = sh.tasks.lock().unwrap();
        let picked = store.tasks.iter().filter(|t| t.source.is_empty());
        picked.filter_map(|t| t.mr.clone().filter(|m| m.state != "merged").map(|m| (cfg.board(&t.board).id.clone(), m))).collect()
    };
    let read: Vec<_> = stream::iter(cards).map(|(b, m)| async move { (b, gl.mr_by_path(&m.project_path, m.iid).await) }).buffered(6).collect().await;
    let mut out = Vec::new();
    for (board, res) in read {
        let st = status.entry(status_key(&board, "")).or_insert_with(|| SourceStatus { checked: now(), ..Default::default() });
        match res {
            Ok(m) => {
                st.count += 1;
                // None: GitLab does not have it any more. The card stays as it is.
                out.extend(m);
            }
            Err(e) => st.error = e.to_string(),
        }
    }
    out
}

/// Updates the cards that the user picked. Merged or closed: the card goes to
/// the done lane. Opened again: back to the first lane.
fn apply_picked(sh: &S, list: &[SourceMr]) {
    let cfg = sh.config();
    let mut states: Vec<&SourceMr> = Vec::new();
    let new_for = |t: &Task| -> Option<(&SourceMr, Task)> {
        let old = t.mr.as_ref().filter(|_| t.source.is_empty())?;
        let f = list.iter().find(|f| key_of(&f.mr) == t.key)?;
        let mut n = Task { summary: f.mr.title.clone(), description: f.description.clone(), labels: f.labels.clone(), ..t.clone() };
        let b = cfg.board(&t.board);
        if old.state != f.mr.state {
            n.lane = if f.mr.state == "opened" { b.lanes.first().map(|l| l.id.clone()).unwrap_or_default() } else { b.done_lane() };
        }
        let same = n.summary == t.summary && n.description == t.description && n.labels == t.labels && old.state == f.mr.state && old.sha == f.mr.sha && old.draft == f.mr.draft;
        if same {
            return None;
        }
        n.mr = Some(f.mr.clone());
        n.updated = now();
        Some((f, n))
    };
    // Nothing new: do not write the file each minute.
    if !sh.tasks.lock().unwrap().tasks.iter().any(|t| new_for(t).is_some()) {
        return;
    }
    let res = crate::tasks::change(sh, |store| {
        for t in store.tasks.iter_mut() {
            if let Some((f, n)) = new_for(t) {
                *t = n;
                states.push(f);
            }
        }
        Ok(())
    });
    if let Err(e) = res {
        crate::debug::error("sources", &format!("Could not save the merge request cards: {e:#}"));
        return;
    }
    for f in states {
        show_mr(sh, &key_of(&f.mr), &f.mr);
    }
}

/// Reads all GitLab sources of all boards and changes their cards.
pub async fn sync(sh: &S) {
    // Also with no source and no card: a GitLab that did not answer at the start can answer now.
    if let Ok(gl) = sh.gitlab() {
        let _ = crate::engine::gitlab_me(sh, &gl).await;
    }
    let cfg = sh.config();
    let has_sources = cfg.boards.iter().any(|b| !b.sources.is_empty());
    let has_cards = {
        let store = sh.tasks.lock().unwrap();
        !store.dismissed.is_empty() || store.tasks.iter().any(|t| t.mr.is_some())
    };
    if !has_sources && !has_cards {
        return;
    }
    let Ok(gl) = sh.gitlab() else {
        if has_sources {
            let mut st = sh.source_status.lock().unwrap();
            for b in &cfg.boards {
                for s in &b.sources {
                    st.insert(status_key(&b.id, &s.id), SourceStatus { error: "GitLab is not connected.".into(), checked: now(), ..Default::default() });
                }
            }
        }
        return;
    };
    let me = crate::engine::gitlab_me(sh, &gl).await;

    // 1. Read each source.
    let mut found: Vec<(String, MrSource, Vec<SourceMr>)> = Vec::new();
    let mut failed: HashSet<String> = HashSet::new();
    let mut status: BTreeMap<String, SourceStatus> = BTreeMap::new();
    for b in &cfg.boards {
        for src in &b.sources {
            let sk = status_key(&b.id, &src.id);
            let res = match &me {
                // All merge requests of some projects: the user does not matter.
                Err(e) if src.who != crate::config::MrWho::Anyone => Err(anyhow::anyhow!("{e}")),
                _ => gl.source_mrs(src, me.as_deref().unwrap_or_default()).await,
            };
            match res {
                Ok(list) => {
                    status.insert(sk, SourceStatus { count: list.len(), error: String::new(), checked: now() });
                    found.push((b.id.clone(), src.clone(), list));
                }
                Err(e) => {
                    crate::debug::error("sources", &format!("Source {sk} failed: {e:#}"));
                    status.insert(sk.clone(), SourceStatus { count: 0, error: e.to_string(), checked: now() });
                    failed.insert(sk);
                }
            }
        }
    }
    // The merge requests that the user picked: one read for each open card.
    let picked = read_picked(sh, &gl, &mut status).await;
    // A source that changed or went while GitLab answered: its result is
    // from the old settings (it could run steps that are off now). Use none
    // of it this time, and keep its cards as they are.
    let now_cfg = sh.config();
    found.retain(|(b, src, _)| {
        let same = now_cfg.boards.iter().find(|x| &x.id == b).and_then(|x| x.sources.iter().find(|s| s.id == src.id)).is_some_and(|s| s == src);
        if !same {
            failed.insert(status_key(b, &src.id));
        }
        same
    });
    *sh.source_status.lock().unwrap() = status;

    // 2. New and changed cards.
    let arrivals = apply_found(sh, &found);
    apply_picked(sh, &picked);
    let found_keys: HashSet<(String, String)> = found.iter().flat_map(|(b, _, l)| l.iter().map(|f| (b.clone(), key_of(&f.mr)))).collect();

    // 3. The cards that the sources of their board did not find (a source of
    // another board that finds the merge request does not keep the card). A source that failed keeps its cards.
    let gone: Vec<Task> = sh
        .tasks
        .lock()
        .unwrap()
        .tasks
        .iter()
        .filter(|t| t.mr.is_some() && !t.source.is_empty())
        .filter(|t| !found_keys.contains(&(t.board.clone(), t.key.clone())) && !failed.contains(&status_key(&t.board, &t.source)))
        .cloned()
        .collect();
    let mut close: Vec<(String, MergeRequest, String)> = Vec::new();
    let mut remove: Vec<String> = Vec::new();
    for t in gone {
        let old = t.mr.clone().unwrap_or_default();
        if old.state == "opened" {
            match gl.refresh(&old).await {
                Ok(new) if new.state != "opened" => {
                    let b = cfg.board(&t.board);
                    close.push((t.key.clone(), new, done_lane(b, &t.source)));
                }
                Ok(_) if !busy(sh, &t.key) => remove.push(t.key.clone()),
                // Busy, or GitLab did not answer: ask again next time.
                _ => {}
            }
        } else {
            let old_enough = chrono::DateTime::parse_from_rfc3339(&t.updated)
                .is_ok_and(|d| chrono::Utc::now().signed_duration_since(d) > chrono::Duration::days(14));
            if old_enough && !busy(sh, &t.key) {
                remove.push(t.key.clone());
            }
        }
    }
    // A removed card whose merge request no source of its board finds any more:
    // forget that it was removed. A source that failed says nothing about it.
    let over = |d: &crate::tasks::Dismissed| !found_keys.contains(&(d.board.clone(), d.key.clone())) && !failed.iter().any(|s| s.starts_with(&status_key(&d.board, "")));
    let forget = sh.tasks.lock().unwrap().dismissed.iter().any(over);
    if !close.is_empty() || !remove.is_empty() || forget {
        let res = crate::tasks::change(sh, |store| {
            for (key, mr, lane) in &close {
                if let Some(t) = store.tasks.iter_mut().find(|t| &t.key == key) {
                    t.mr = Some(mr.clone());
                    if !lane.is_empty() {
                        t.lane = lane.clone();
                    }
                    t.updated = now();
                }
            }
            store.tasks.retain(|t| !remove.contains(&t.key));
            store.dismissed.retain(|d| !over(d));
            Ok(())
        });
        if let Err(e) = res {
            crate::debug::error("sources", &format!("Could not save the cards of the sources: {e:#}"));
        }
        for (key, mr, _) in &close {
            show_mr(sh, key, mr);
        }
        let mut f = sh.found_mrs.lock().unwrap();
        for key in &remove {
            f.remove(key);
        }
    }
    sh.emit();

    // 4. The steps of the lanes where new cards arrived, when the source
    // still runs them (the settings can change while the cards are saved).
    let now_cfg = sh.config();
    for (board, key, lane) in arrivals {
        let src_id = sh.tasks.lock().unwrap().tasks.iter().find(|t| t.key == key).map(|t| t.source.clone()).unwrap_or_default();
        let still = now_cfg.boards.iter().find(|b| b.id == board).and_then(|b| b.sources.iter().find(|s| s.id == src_id)).is_some_and(|s| s.run_steps && s.lane == lane);
        if !still {
            continue;
        }
        crate::engine::after_steps(sh, &board, &key, &lane, "");
    }
}

/// The card's merge request, when the card came from a GitLab source.
pub fn card_mr(sh: &S, key: &str) -> Option<MergeRequest> {
    sh.tasks.lock().unwrap().tasks.iter().find(|t| t.key == key).and_then(|t| t.mr.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_paths() {
        let mr = MergeRequest { project_path: "acme/api".into(), iid: 482, ..Default::default() };
        assert_eq!(key_of(&mr), "acme/api!482");
        assert_eq!(MrSource::project_path(" acme/api "), "acme/api");
        assert_eq!(MrSource::project_path("https://git.example.com/acme/sub/api/-/merge_requests/3"), "acme/sub/api");
        assert_eq!(MrSource::project_path("https://git.example.com/acme/api.git"), "acme/api");
    }

    #[test]
    fn sources_stay_valid() {
        let mut b = Board {
            sources: vec![
                MrSource { projects: vec!["a/b, https://h/c/d".into(), "a/b".into()], labels: vec!["x, y".into()], lane: "nope".into(), ..Default::default() },
                MrSource::default(),
            ],
            ..Board::default()
        };
        b.normalize(&HashSet::new());
        let s = &b.sources[0];
        assert_eq!(s.projects, vec!["a/b", "c/d"]);
        assert_eq!(s.labels, vec!["x", "y"]);
        assert_eq!(s.lane, b.lanes[0].id);
        assert_eq!(s.done_lane, "done");
        assert_ne!(b.sources[0].id, b.sources[1].id);
    }
}
