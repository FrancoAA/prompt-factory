//! The Jira tickets of a board: the user picks them. The Add from Jira
//! dialog finds them (links or keys, or a Jira search with filters), and a
//! paste or a link dropped on a lane adds them too, as does a bot's
//! `add_jira_tickets` (see mcp.rs). A ticket stays on the
//! board (see `Shared::add_to_board`) until the user removes it, or until it
//! is done and old (see `engine::sync`).

use crate::engine::{self, S};
use crate::jira::{Jira, JiraProject, StatusInfo, Ticket};
use anyhow::{Result, bail};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most keys that one text adds.
const MAX_KEYS: usize = 50;
/// The most tickets that one search shows ("Show 50 more" asks for more).
const MAX_FOUND: usize = 500;

/// The dialog's search: words, and the Jira filters. Empty lists mean "all".
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub text: String,
    /// Project keys.
    pub projects: Vec<String>,
    pub statuses: Vec<String>,
    /// Also the tickets whose status is not in the Done category.
    pub not_done: bool,
    pub types: Vec<String>,
    pub priorities: Vec<String>,
    /// Jira values: `currentUser()`, `EMPTY` (nobody), or a user from `suggest`.
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    pub components: Vec<String>,
    /// Only tickets in an open sprint.
    pub sprint: bool,
    pub updated_days: u32,
    pub created_days: u32,
    /// The values that a ticket must not have, by the filter's name ("statuses").
    pub exclude: BTreeMap<String, Vec<String>>,
}

/// The values of the dialog's filter menus.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub projects: Vec<JiraProject>,
    pub statuses: Vec<StatusInfo>,
    pub types: Vec<String>,
    pub priorities: Vec<String>,
}

/// A value that Jira suggests for a filter: `value` goes into the JQL.
#[derive(Debug, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// One ticket that Jira gave for the Add from Jira dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub key: String,
    pub summary: String,
    pub status: String,
    pub status_category: String,
    pub issue_type: String,
    pub priority: String,
    pub assignee: String,
    pub updated: String,
    pub url: String,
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
    /// A search: Jira has more tickets than these.
    pub more: bool,
    /// A search: its JQL. Empty when there is nothing to search for.
    pub jql: String,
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

/// A JQL string: `"…"` with `"` and `\` escaped.
fn quoted(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `field in ("a", "b")`. None for an empty list.
fn any_of(field: &str, values: &[String]) -> Option<String> {
    let v: Vec<String> = values.iter().map(|x| x.trim()).filter(|x| !x.is_empty()).map(quoted).collect();
    (!v.is_empty()).then(|| format!("{field} in ({})", v.join(", ")))
}

/// A person for JQL: `currentUser()` is a function, the others are values.
fn person(v: &str) -> String {
    if v == "currentUser()" { v.to_string() } else { quoted(v) }
}

/// The JQL that leaves out the values of `exclude`. In Jira, `labels not in
/// (a)` also leaves out the tickets with no label, so the fields that can be
/// empty say that they stay.
fn none_of(exclude: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for (id, field, can_be_empty) in [
        ("projects", "project", false),
        ("statuses", "status", false),
        ("types", "issuetype", false),
        ("priorities", "priority", true),
        ("assignees", "assignee", true),
        ("labels", "labels", true),
        ("components", "component", true),
    ] {
        let values: Vec<&str> = exclude.get(id).into_iter().flatten().map(|v| v.trim()).filter(|v| !v.is_empty()).collect();
        // Only for the assignee: "Unassigned" is excluded.
        let no_empty = id == "assignees" && values.contains(&"EMPTY");
        let list: Vec<String> = values.iter().filter(|v| !(no_empty && **v == "EMPTY")).map(|v| if id == "assignees" { person(v) } else { quoted(v) }).collect();
        if no_empty {
            out.push(format!("{field} is not EMPTY"));
        }
        if !list.is_empty() {
            let not = format!("{field} not in ({})", list.join(", "));
            out.push(if can_be_empty && !no_empty { format!("({field} is EMPTY OR {not})") } else { not });
        }
    }
    out
}

/// The JQL of the dialog's search, newest change first. Empty when the
/// search has no words (2 or more letters) and no filter.
pub fn query_jql(q: &Query) -> String {
    let mut parts: Vec<String> = Vec::new();
    // Only letters and digits: Jira's text search reads the other characters as operators.
    let clean: String = q.text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() >= 2 {
        parts.push(format!("text ~ {}", quoted(&words)));
    }
    parts.extend(any_of("project", &q.projects));
    let mut status: Vec<String> = any_of("status", &q.statuses).into_iter().collect();
    if q.not_done {
        status.push("statusCategory != Done".into());
    }
    if status.len() > 1 {
        parts.push(format!("({})", status.join(" OR ")));
    } else {
        parts.extend(status);
    }
    parts.extend(any_of("issuetype", &q.types));
    parts.extend(any_of("priority", &q.priorities));
    let who: Vec<String> = q
        .assignees
        .iter()
        .filter(|a| !a.trim().is_empty())
        .map(|a| match a.as_str() {
            "EMPTY" => "assignee is EMPTY".to_string(),
            v => format!("assignee = {}", person(v)),
        })
        .collect();
    match who.len() {
        0 => {}
        1 => parts.extend(who),
        _ => parts.push(format!("({})", who.join(" OR "))),
    }
    parts.extend(any_of("labels", &q.labels));
    parts.extend(any_of("component", &q.components));
    if q.sprint {
        parts.push("sprint in openSprints()".into());
    }
    if q.updated_days > 0 {
        parts.push(format!("updated >= -{}d", q.updated_days));
    }
    if q.created_days > 0 {
        parts.push(format!("created >= -{}d", q.created_days));
    }
    parts.extend(none_of(&q.exclude));
    if parts.is_empty() {
        return String::new();
    }
    format!("{} ORDER BY updated DESC", parts.join(" AND "))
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

/// True when the board has the ticket: it shows it, or (before the first sync
/// after a start) will show it, because somebody added it or an agent worked on it.
fn on_board(sh: &S, board: &str, key: &str) -> bool {
    let has = |m: &BTreeMap<String, Vec<String>>| m.get(board).is_some_and(|l| l.iter().any(|k| k == key));
    let shows = has(&sh.board_keys.lock().unwrap());
    let added = has(&sh.added_keys.lock().unwrap());
    shows || added || sh.get_run(key).is_some_and(|r| sh.config().board_or_first(&r.board) == board)
}

fn found(sh: &S, board: &str, t: &Ticket) -> Found {
    Found {
        key: t.key.clone(),
        summary: t.summary.clone(),
        status: t.status.clone(),
        status_category: t.status_category.clone(),
        issue_type: t.issue_type.clone(),
        priority: t.priority.clone(),
        assignee: t.assignee.clone(),
        updated: t.updated.clone(),
        url: t.url.clone(),
        on_board: on_board(sh, board, &t.key),
    }
}

/// The Add from Jira dialog: the tickets of the keys and links in the text
/// (the filters do not apply), else a Jira search of the words and the
/// filters. At most `limit` tickets.
pub async fn find(sh: &S, board: &str, q: &Query, limit: usize) -> Result<Lookup> {
    let jira = sh.jira()?;
    let board = sh.config().board_or_first(board);
    if only_keys(&q.text) {
        let mut out = Lookup::default();
        for (k, t) in read_all(&jira, &keys_in(&q.text)).await {
            match t {
                // Jira gives the new key of a ticket that moved to another project.
                Some(t) if !out.tickets.iter().any(|f| f.key == t.key) => out.tickets.push(found(sh, &board, &t)),
                Some(_) => {}
                None => out.missing.push(k),
            }
        }
        return Ok(out);
    }
    let jql = query_jql(q);
    if jql.is_empty() {
        return Ok(Lookup { search: true, ..Lookup::default() });
    }
    let (list, more) = jira.search_more(&jql, limit.clamp(1, MAX_FOUND)).await?;
    Ok(Lookup { search: true, tickets: list.iter().map(|t| found(sh, &board, t)).collect(), missing: Vec::new(), more, jql })
}

/// The values of the dialog's filter menus. A list that Jira does not give is empty.
pub async fn options(sh: &S) -> Result<Options> {
    let jira = sh.jira()?;
    let (projects, statuses, types, priorities) = futures_util::future::join4(jira.projects(), jira.statuses(&[]), jira.type_names(), jira.priority_names()).await;
    // No projects: Jira did not answer. Say why.
    let projects = projects?;
    Ok(Options { projects, statuses: statuses.unwrap_or_default(), types: types.unwrap_or_default(), priorities: priorities.unwrap_or_default() })
}

/// Jira's suggestions for the Assignee, Label and Component filters.
pub async fn suggest(sh: &S, field: &str, text: &str) -> Result<Vec<Choice>> {
    let field = match field {
        "assignees" => "assignee",
        "labels" => "labels",
        "components" => "component",
        _ => bail!("Jira suggests no values for \"{field}\"."),
    };
    let jira = sh.jira()?;
    Ok(jira.suggest(field, text.trim()).await?.into_iter().map(|(value, label)| Choice { value, label }).collect())
}

/// Moves an added card to the lane. Some: why it did not go there, or what
/// Jira did not do. An empty lane: the card stays where it is.
pub async fn place_problem(sh: &S, board: &str, key: &str, lane: &str) -> Option<String> {
    if lane.is_empty() {
        return None;
    }
    match engine::place(sh, board, key, lane).await {
        Ok(m) => m.problem.map(|p| format!("{key}: {p}")),
        Err(e) => Some(format!("{key}: {e:#}")),
    }
}

/// Puts the tickets of the keys and links in the text on the board. With a
/// lane, each card goes to that lane as with a move (`engine::place`: Jira
/// follows by the board's setting, and no lane step starts). Without one,
/// the card shows in the lane of its Jira status. `bot`: a bot adds them. Then
/// the cards that the board has already stay in their lane, and the new ones
/// are the bot's cards.
pub async fn add(sh: &S, board: &str, text: &str, lane: &str, bot: Option<&str>) -> Result<Added> {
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
        sh.put_ticket(&key, t);
        let old = on_board(sh, &b.id, &key);
        sh.add_to_board(&b.id, &key);
        if old {
            out.already.push(key.clone());
            if bot.is_some() {
                continue;
            }
        } else {
            out.added.push(key.clone());
            if let Some(bot) = bot {
                sh.set_added_by(&b.id, &key, bot);
            }
        }
        out.problems.extend(place_problem(sh, &b.id, &key, lane).await);
    }
    sh.emit();
    Ok(out)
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
        let words = |text: &str| query_jql(&Query { text: text.into(), ..Query::default() });
        assert_eq!(words("safari \"login\" -bug"), "text ~ \"safari login bug\" ORDER BY updated DESC");
        assert_eq!(words("a"), "");
        assert_eq!(words("?!"), "");
    }

    #[test]
    fn filters_become_jql() {
        let q = Query {
            projects: vec!["AP".into()],
            statuses: vec!["To Do".into(), "Say \"hi\"".into()],
            not_done: true,
            types: vec!["Bug".into()],
            assignees: vec!["currentUser()".into(), "EMPTY".into()],
            labels: vec!["ui".into()],
            sprint: true,
            updated_days: 30,
            ..Query::default()
        };
        assert_eq!(
            query_jql(&q),
            "project in (\"AP\") AND (status in (\"To Do\", \"Say \\\"hi\\\"\") OR statusCategory != Done) AND issuetype in (\"Bug\") \
             AND (assignee = currentUser() OR assignee is EMPTY) AND labels in (\"ui\") AND sprint in openSprints() AND updated >= -30d ORDER BY updated DESC"
        );
        let one = Query { assignees: vec!["5b10ac8d82e05b22cc7d4ef5".into()], created_days: 7, ..Query::default() };
        assert_eq!(query_jql(&one), "assignee = \"5b10ac8d82e05b22cc7d4ef5\" AND created >= -7d ORDER BY updated DESC");
        assert_eq!(query_jql(&Query::default()), "", "no words and no filter: no search");
    }

    #[test]
    fn excluded_values_become_jql() {
        let no = |list: &[(&str, &[&str])]| {
            let exclude = list.iter().map(|(k, v)| (k.to_string(), v.iter().map(|x| x.to_string()).collect())).collect();
            query_jql(&Query { exclude, ..Query::default() }).replace(" ORDER BY updated DESC", "")
        };
        assert_eq!(no(&[("statuses", &["Ready To Test", "Done"])]), "status not in (\"Ready To Test\", \"Done\")");
        assert_eq!(no(&[("labels", &["x"])]), "(labels is EMPTY OR labels not in (\"x\"))", "tickets with no label stay");
        assert_eq!(no(&[("assignees", &["currentUser()"])]), "(assignee is EMPTY OR assignee not in (currentUser()))");
        assert_eq!(no(&[("assignees", &["EMPTY", "ann"])]), "assignee is not EMPTY AND assignee not in (\"ann\")");
        assert_eq!(no(&[("statuses", &[]), ("nope", &["x"])]), "");
        let q = Query { not_done: true, exclude: [("statuses".to_string(), vec!["Ready To Test".to_string()])].into(), ..Query::default() };
        assert_eq!(query_jql(&q), "statusCategory != Done AND status not in (\"Ready To Test\") ORDER BY updated DESC");
    }
}
