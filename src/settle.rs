//! Settle by hand: **Settle agent threads** in the ticket panel's ⋯ menu
//! settles the ticket's agent threads in T3 Code, as Settle does in T3 Code's
//! sidebar. The threads of a ticket are the T3 threads whose title starts
//! with "<KEY> · ", as for the stats. A thread that is settled or archived,
//! and a thread that is busy or waits for an approval, stays as it is.

use crate::engine::S;
use anyhow::{Context, Result, bail};
use std::time::Duration;

/// Settles the ticket's threads. Returns the text for the toast.
pub async fn settle_ticket(sh: &S, key: &str) -> Result<String> {
    if !sh.t3.server_running() {
        bail!("T3 Code is not running. Open T3 Code, then try again.");
    }
    let threads = open_threads(sh, key)?;
    if threads.is_empty() {
        return Ok(format!("{key} has no active agent threads in T3 Code."));
    }
    // The database does not say if an agent works in the thread now.
    let mut todo = Vec::new();
    let mut busy = 0;
    for (id, title) in threads {
        match sh.t3.thread_show(&id).await {
            Ok(s) if s.is_busy() || s.pending_requests > 0 => busy += 1,
            _ => todo.push((id, title)),
        }
    }
    let mut settled = 0;
    let mut errors = Vec::new();
    if !todo.is_empty() {
        let mut mcp = sh.t3.mcp().await.context("Could not open an MCP session with T3 Code")?;
        for (id, title) in todo {
            match mcp.settle(&id).await {
                Ok(()) => settled += 1,
                Err(e) => errors.push(format!("{title}: {e}")),
            }
        }
        mcp.close().await;
    }
    crate::debug::log("settle", &format!("{key}: settled {settled} thread(s), {busy} busy, {} failed", errors.len()));
    if settled == 0 && !errors.is_empty() {
        bail!("{}", errors.join("\n"));
    }
    if settled > 0 {
        sh.event(key, "info", format!("Settled {}", threads_text(settled, "in T3 Code")));
    }
    if !errors.is_empty() {
        sh.event_detail(key, "warn", format!("Could not settle {}", threads_text(errors.len(), "in T3 Code")), errors.join("\n"));
    }
    let mut text = if settled > 0 { format!("{key}: settled {}.", threads_text(settled, "")) } else { format!("{key}: nothing settled.") };
    if busy > 0 {
        text.push_str(if busy == 1 { " 1 thread stays: an agent works in it." } else { " Some threads stay: agents work in them." });
    }
    if !errors.is_empty() {
        text.push_str(&format!(" Could not settle {}: {}", errors.len(), errors.join("; ")));
    }
    Ok(text)
}

/// "3 agent threads in T3 Code"
fn threads_text(n: usize, tail: &str) -> String {
    let s = format!("{n} agent thread{}", if n == 1 { "" } else { "s" });
    if tail.is_empty() { s } else { format!("{s} {tail}") }
}

/// The ticket's threads to settle, as (thread id, title): not deleted, not
/// archived and not settled. T3 Code's database, read only.
fn open_threads(sh: &S, key: &str) -> Result<Vec<(String, String)>> {
    let db = sh.t3.userdata().join("statev2.sqlite");
    let conn = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("Cannot open T3 Code's database {}", db.display()))?;
    conn.busy_timeout(Duration::from_secs(3))?;
    let mut stmt = conn.prepare(
        "SELECT thread_id, title FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND archived_at IS NULL AND title LIKE '% · %'
           AND json_extract(payload_json, '$.settledAt') IS NULL",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, title) = row?;
        if ticket_key(&title) == Some(key) {
            out.push((id, title));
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
