//! Jira tickets that the user puts on a board by hand: from links or keys
//! (typed, pasted or dropped on a lane) or from a Jira text search. The
//! board's query and filters do not apply to these cards: they stay on the
//! board (see `Shared::add_to_board`) until the user removes them, or until
//! the ticket is done and old.

use crate::engine::{self, S};
use crate::jira::{Jira, Ticket};
use anyhow::{Result, bail};
use futures_util::{StreamExt, stream};
use serde::Serialize;

/// The most keys that one text adds.
const MAX_KEYS: usize = 50;
/// The most tickets that a text search shows.
const MAX_FOUND: usize = 20;

/// One ticket that Jira gave for the Add from Jira dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub key: String,
    pub summary: String,
    pub status: String,
    pub status_category: String,
    pub issue_type: String,
    /// The board has the ticket already.
    pub on_board: bool,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lookup {
    /// True for a word search, false for keys and links.
    pub search: bool,
    pub tickets: Vec<Found>,
    /// Keys that Jira did not give (no such ticket, or no access).
    pub missing: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    /// The keys put on the board now.
    pub added: Vec<String>,
    /// The keys that the board had already.
    pub already: Vec<String>,
    pub missing: Vec<String>,
    /// "KEY: why" for each card that Jira did not follow to the lane.
    pub problems: Vec<String>,
}

/// The Jira keys in a text (keys, links, a pasted e-mail), in upper case, each once.
pub fn keys_in(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < c.len() && out.len() < MAX_KEYS {
        // A key starts with a letter that is not in the middle of a word.
        if !c[i].is_ascii_alphabetic() || (i > 0 && word(c[i - 1])) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < c.len() && word(c[j]) {
            j += 1;
        }
        // The project part has 2 or more characters, then "-", then a number with no leading 0.
        if j - i >= 2 && c.get(j) == Some(&'-') && c.get(j + 1).is_some_and(|d| d.is_ascii_digit() && *d != '0') {
            let mut k = j + 1;
            while k < c.len() && c[k].is_ascii_digit() {
                k += 1;
            }
            if k == c.len() || !word(c[k]) {
                let key = c[i..k].iter().collect::<String>().to_ascii_uppercase();
                if !out.contains(&key) {
                    out.push(key);
                }
                i = k;
                continue;
            }
        }
        i = j;
    }
    out
}

/// True when each part of the text (between spaces, commas and semicolons)
/// is a key or a link with a key: the dialog then reads these tickets, not a search.
fn only_keys(text: &str) -> bool {
    let mut parts = text.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|p| !p.is_empty()).peekable();
    parts.peek().is_some() && parts.all(|p| !keys_in(p).is_empty())
}

/// The JQL of a word search, newest first. None for fewer than 2 letters.
fn words_jql(text: &str) -> Option<String> {
    // Only letters and digits: Jira's text search reads the other characters as operators.
    let clean: String = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    (words.chars().count() >= 2).then(|| format!("text ~ \"{words}\" ORDER BY updated DESC"))
}

/// Reads the tickets of the keys from Jira, a few at a time, in the order of the keys.
async fn read_all(jira: &Jira, keys: &[String]) -> Vec<(String, Option<Ticket>)> {
    stream::iter(keys.iter().cloned())
        .map(|k| async move {
            let t = jira.issue(&k).await.ok();
            (k, t)
        })
        .buffered(6)
        .collect()
        .await
}

fn on_board(sh: &S, board: &str, key: &str) -> bool {
    sh.board_keys.lock().unwrap().get(board).is_some_and(|l| l.iter().any(|k| k == key))
}

fn found(sh: &S, board: &str, t: &Ticket) -> Found {
    Found {
        key: t.key.clone(),
        summary: t.summary.clone(),
        status: t.status.clone(),
        status_category: t.status_category.clone(),
        issue_type: t.issue_type.clone(),
        on_board: on_board(sh, board, &t.key),
    }
}

/// The Add from Jira dialog: the tickets of the keys and links in the text,
/// else a Jira text search of its words (all of Jira, not the board's query).
pub async fn lookup(sh: &S, board: &str, text: &str) -> Result<Lookup> {
    let jira = sh.jira()?;
    let board = sh.config().board_or_first(board);
    if only_keys(text) {
        let mut out = Lookup::default();
        for (k, t) in read_all(&jira, &keys_in(text)).await {
            match t {
                // Jira gives the new key of a ticket that moved to another project.
                Some(t) if !out.tickets.iter().any(|f| f.key == t.key) => out.tickets.push(found(sh, &board, &t)),
                Some(_) => {}
                None => out.missing.push(k),
            }
        }
        return Ok(out);
    }
    let Some(jql) = words_jql(text) else { return Ok(Lookup { search: true, ..Lookup::default() }) };
    let list = jira.search_max(&jql, MAX_FOUND).await?;
    Ok(Lookup { search: true, tickets: list.iter().map(|t| found(sh, &board, t)).collect(), missing: Vec::new() })
}

/// Puts the tickets of the keys and links in the text on the board. With a
/// lane, each card goes to that lane as with a move (`engine::place`: Jira
/// follows by the board's setting, and no lane step starts). Without one,
/// the card shows in the lane of its Jira status.
pub async fn add(sh: &S, board: &str, text: &str, lane: &str) -> Result<Added> {
    let jira = sh.jira()?;
    let b = sh.board(board);
    let keys = keys_in(text);
    if keys.is_empty() {
        bail!("There is no Jira key or link in the text.");
    }
    if !lane.is_empty() && b.lane(lane).is_none() {
        bail!("The board has no lane \"{lane}\".");
    }
    let mut out = Added::default();
    for (k, t) in read_all(&jira, &keys).await {
        let Some(t) = t else {
            out.missing.push(k);
            continue;
        };
        let key = t.key.clone();
        if out.added.contains(&key) || out.already.contains(&key) {
            continue;
        }
        {
            let mut list = sh.tickets.lock().unwrap();
            match list.iter_mut().find(|x| x.key == key) {
                Some(x) => *x = t,
                None => list.push(t),
            }
        }
        if on_board(sh, &b.id, &key) {
            out.already.push(key.clone());
        } else {
            sh.add_to_board(&b.id, &key);
            out.added.push(key.clone());
        }
        if !lane.is_empty() {
            match engine::place(sh, &b.id, &key, lane).await {
                Ok(m) => out.problems.extend(m.problem.map(|p| format!("{key}: {p}"))),
                Err(e) => out.problems.push(format!("{key}: {e:#}")),
            }
        }
    }
    sh.emit();
    Ok(out)
}

/// Takes a card that the user added off the board.
pub fn remove(sh: &S, board: &str, key: &str) -> Result<()> {
    let board = sh.config().board_or_first(board);
    if sh.get_run(key).is_some_and(|r| r.board == board) {
        bail!("{key} has an agent run on this board.");
    }
    {
        let mut added = sh.added_keys.lock().unwrap();
        let Some(list) = added.get_mut(&board).filter(|l| l.iter().any(|k| k == key)) else {
            bail!("{key} was not added by hand.");
        };
        list.retain(|k| k != key);
        engine::save_added(&added);
    }
    if let Some(list) = sh.board_keys.lock().unwrap().get_mut(&board) {
        list.retain(|k| k != key);
    }
    sh.set_hold(&board, key, None);
    sh.emit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_keys_in_links_and_text() {
        let t = "https://acme.atlassian.net/browse/AP-25307  ap-25310, AP-25301 and https://jira.x.com/projects/AP/boards/1?selectedIssue=SEC-1180&x=1 AP-25307";
        assert_eq!(keys_in(t), ["AP-25307", "AP-25310", "AP-25301", "SEC-1180"]);
        assert!(keys_in("e-mail x-1 jira-01.example.com HTTP-0 MYAP-12a").is_empty(), "no false keys");
        assert_eq!(keys_in("(AP_2-7)."), ["AP_2-7"]);
    }

    #[test]
    fn keys_or_words() {
        assert!(only_keys("AP-1, https://acme.atlassian.net/browse/AP-2"));
        assert!(!only_keys("safari login AP-1"));
        assert!(!only_keys("  "));
        assert_eq!(words_jql("safari \"login\" -bug").as_deref(), Some("text ~ \"safari login bug\" ORDER BY updated DESC"));
        assert_eq!(words_jql("a"), None);
        assert_eq!(words_jql("?!"), None);
    }
}
