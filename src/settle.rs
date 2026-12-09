//! Settle on Done: when a ticket is done (its Jira status is in the Done
//! category; for a local task, the board's done lane), Prompt Factory settles
//! the ticket's agent threads in T3 Code, like Settle in T3 Code's sidebar.
//! The threads of a ticket are the T3 threads whose title starts with
//! "<KEY> · ", as for the stats. A thread that is settled or archived, a
//! thread that someone un-settled, and a thread that is busy or waits for an
//! approval stay as they are. Settings → Agents turns it off.

use crate::engine::S;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// One sweep at a time.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Threads whose settle failed: not tried again until the app starts again.
static FAILED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// When the MCP session could not open: wait 30 minutes before the next try.
static NO_SESSION: Mutex<Option<Instant>> = Mutex::new(None);

/// Starts a sweep in the background, unless one runs.
pub fn spawn_sweep(sh: &S) {
    if !sh.config().agents.settle_done || !sh.t3.server_running() {
        return;
    }
    if NO_SESSION.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(30 * 60)) {
        return;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let sh = sh.clone();
    tauri::async_runtime::spawn(async move {
        sweep(&sh).await;
        RUNNING.store(false, Ordering::SeqCst);
    });
}

async fn sweep(sh: &S) {
    let keys = done_keys(sh);
    if keys.is_empty() {
        return;
    }
    let threads = match open_threads(sh, &keys) {
        Ok(t) => t,
        Err(e) => return crate::debug::error("settle", &format!("Could not read T3 Code's threads: {e:#}")),
    };
    let failed = FAILED.lock().unwrap().clone();
    let mut todo = Vec::new();
    for (key, id, title) in threads.into_iter().filter(|(_, id, _)| !failed.contains(id)) {
        // The database does not say if an agent works in the thread now.
        match sh.t3.thread_show(&id).await {
            Ok(s) if s.is_busy() || s.pending_requests > 0 => {}
            Ok(_) => todo.push((key, id, title)),
            Err(e) => {
                FAILED.lock().unwrap().insert(id.clone());
                crate::debug::error("settle", &format!("{key}: could not read the thread {title:?}: {e}"));
            }
        }
    }
    if todo.is_empty() {
        return;
    }
    let mut mcp = match sh.t3.mcp().await {
        Ok(m) => m,
        Err(e) => {
            *NO_SESSION.lock().unwrap() = Some(Instant::now());
            return crate::debug::error("settle", &format!("Could not open an MCP session with T3 Code: {e:#}"));
        }
    };
    // By ticket: (settled, failures).
    let mut done: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    for (key, id, title) in todo {
        let e = done.entry(key.clone()).or_default();
        match mcp.settle(&id).await {
            Ok(()) => e.0 += 1,
            Err(err) => {
                FAILED.lock().unwrap().insert(id);
                e.1.push(format!("{title}: {err}"));
            }
        }
    }
    mcp.close().await;
    for (key, (n, errors)) in done {
        crate::debug::log("settle", &format!("{key}: settled {n} thread(s), {} failed", errors.len()));
        if n > 0 {
            sh.event(&key, "info", format!("Settled {n} agent thread{} in T3 Code: the ticket is done", if n == 1 { "" } else { "s" }));
        }
        if !errors.is_empty() {
            let m = errors.len();
            sh.event_detail(&key, "warn", format!("Could not settle {m} agent thread{} in T3 Code", if m == 1 { "" } else { "s" }), errors.join("\n"));
        }
    }
}

/// The done tickets where no agent or stage works now.
fn done_keys(sh: &S) -> HashSet<String> {
    let cfg = sh.config();
    let mut keys: HashSet<String> = sh.tickets.lock().unwrap().iter().filter(|t| t.status_category == "done").map(|t| t.key.clone()).collect();
    for t in &sh.tasks.lock().unwrap().tasks {
        if crate::tasks::ticket_of(t, &cfg).status_category == "done" {
            keys.insert(t.key.clone());
        }
    }
    let busy: HashSet<String> = sh.action_runs.lock().unwrap().iter().filter(|r| r.state == "running").map(|r| r.key.clone()).collect();
    keys.retain(|k| !busy.contains(k) && !sh.is_live(k) && !sh.is_settling(k) && sh.get_run(k).is_none_or(|r| r.pending.is_none()));
    keys
}

/// The ticket threads to settle, as (key, thread id, title): not deleted, not
/// archived, not settled and never un-settled. T3 Code's database, read only.
fn open_threads(sh: &S, keys: &HashSet<String>) -> Result<Vec<(String, String, String)>> {
    let db = sh.t3.userdata().join("statev2.sqlite");
    let conn = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("Cannot open {}", db.display()))?;
    conn.busy_timeout(Duration::from_secs(3))?;
    let mut stmt = conn.prepare(
        "SELECT thread_id, title FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND archived_at IS NULL AND title LIKE '% · %'
           AND json_extract(payload_json, '$.settledAt') IS NULL
           AND json_extract(payload_json, '$.unsettledAt') IS NULL",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, title) = row?;
        if let Some(key) = ticket_key(&title).filter(|k| keys.contains(*k)) {
            out.push((key.to_string(), id, title));
        }
    }
    Ok(out)
}

/// The ticket key of a thread title "<KEY> · …".
fn ticket_key(title: &str) -> Option<&str> {
    title.split_once(" · ").map(|(k, _)| k).filter(|k| !k.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_gives_the_ticket() {
        assert_eq!(ticket_key("AP-12 · QA round 2 · Fix it"), Some("AP-12"));
        assert_eq!(ticket_key("group/app!12 · Review"), Some("group/app!12"));
        assert_eq!(ticket_key("A thread of my own"), None);
        assert_eq!(ticket_key(" · x"), None);
    }
}
