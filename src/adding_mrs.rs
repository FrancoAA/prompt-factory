//! The GitLab merge requests of a board: the user picks them, as the Jira
//! tickets (see adding.rs). The Add merge requests dialog finds them (links,
//! or a GitLab search with filters), and a paste or a link dropped on a lane
//! adds them too.
//!
//! A merge request that the user picked is a local task with the key
//! `group/app!12`, as a card of a source (see sources.rs), but with no source:
//! no source takes it off the board. `sources::sync` reads it again each
//! minute, and moves it to the done lane when it is merged or closed.

use crate::actions::now;
use crate::adding::{Added, Choice};
use crate::engine::S;
use crate::gitlab::{GitLab, MrQuery, SourceMr};
use crate::sources::key_of;
use crate::tasks::Task;
use anyhow::{Result, bail};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most links that one text adds.
const MAX_REFS: usize = 50;
/// The most merge requests that one search shows.
const MAX_FOUND: usize = 300;
/// The most GitLab lists that one search reads: GitLab takes one project, one
/// person and one label in a list, so more values are more lists.
const MAX_LISTS: usize = 40;
/// The filter value for the token's user.
const ME: &str = "@me";

/// The dialog's search. Empty lists mean "all".
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub text: String,
    /// Project paths.
    pub projects: Vec<String>,
    /// User names, or `@me`.
    pub reviewers: Vec<String>,
    pub authors: Vec<String>,
    pub assignees: Vec<String>,
    /// A merge request with one of them.
    pub labels: Vec<String>,
    /// Draft merge requests too.
    pub drafts: bool,
    pub updated_days: u32,
    /// The values that a merge request must not have, by the filter's name.
    pub exclude: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub key: String,
    pub iid: u64,
    pub summary: String,
    pub project: String,
    pub author: String,
    pub draft: bool,
    /// `opened`, `merged` or `closed`.
    pub state: String,
    pub updated: String,
    pub url: String,
    pub on_board: bool,
    /// The name of another board that has it. A merge request has one card.
    pub other_board: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lookup {
    /// True for a search, false for links.
    pub search: bool,
    pub tickets: Vec<Found>,
    /// Links that GitLab did not give (no such merge request, or no access).
    pub missing: Vec<String>,
    /// GitLab has more than these.
    pub more: bool,
    /// The search had words or a filter, so GitLab was asked.
    pub asked: bool,
}

/// The merge requests that a text names (links, and `group/app!12`), each once,
/// as (project path, number). The second list: links to another server.
pub fn refs_in(text: &str, base: &str) -> (Vec<(String, u64)>, Vec<String>) {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut foreign: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || ",;<>()\"'".contains(c)) {
        match ref_of(word, base) {
            Some(Ok(r)) if !out.contains(&r) && out.len() < MAX_REFS => out.push(r),
            Some(Err(url)) if !foreign.contains(&url) => foreign.push(url),
            _ => {}
        }
    }
    (out, foreign)
}

/// One word: a merge request, a link to another server (Err), or neither (None).
fn ref_of(word: &str, base: &str) -> Option<std::result::Result<(String, u64), String>> {
    let number = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().ok().filter(|n| *n > 0);
    let no_scheme = |s: &str| s.split_once("://").map_or(s, |(_, r)| r).to_string();
    if let Some((left, tail)) = word.split_once("/-/merge_requests/") {
        let iid = number(tail)?;
        let left = no_scheme(left);
        let base = no_scheme(base.trim_end_matches('/'));
        // The host has no case. The base can have a path: `host/gitlab`.
        let path = left
            .get(..base.len())
            .filter(|p| p.eq_ignore_ascii_case(&base))
            .and_then(|_| left[base.len()..].strip_prefix('/'))
            .filter(|p| p.contains('/'));
        return Some(path.map(|p| (p.to_string(), iid)).ok_or_else(|| word.to_string()));
    }
    let (path, n) = word.split_once('!')?;
    let ok = path.contains('/') && !path.starts_with('/') && path.chars().all(|c| c.is_ascii_alphanumeric() || "/_-.".contains(c));
    ok.then(|| number(n)).flatten().map(|n| Ok((path.to_string(), n)))
}

/// True when each word of the text names a merge request: then it is no search.
fn only_refs(text: &str, base: &str) -> bool {
    let mut words = text.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|w| !w.is_empty()).peekable();
    words.peek().is_some() && words.all(|w| ref_of(w, base).is_some())
}

/// The GitLab lists that find what the query asks for. Empty: nothing to search for.
fn lists(q: &Query, me: &str) -> Result<Vec<MrQuery>> {
    let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if text.chars().count() >= 2 { text } else { String::new() };
    if text.is_empty() && [&q.projects, &q.reviewers, &q.authors, &q.assignees, &q.labels].iter().all(|l| l.is_empty()) {
        return Ok(Vec::new());
    }
    let after = (q.updated_days > 0).then(|| (chrono::Utc::now() - chrono::Duration::days(q.updated_days as i64)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    let mut out = vec![MrQuery { text, drafts: q.drafts, updated_after: after.unwrap_or_default(), ..Default::default() }];
    let mut each = |values: &[String], set: fn(&mut MrQuery, String)| {
        if !values.is_empty() {
            out = out
                .iter()
                .flat_map(|base| {
                    values.iter().map(move |v| {
                        let mut x = base.clone();
                        set(&mut x, if v == ME { me.to_string() } else { v.clone() });
                        x
                    })
                })
                .take(MAX_LISTS + 1)
                .collect();
        }
    };
    each(&q.projects, |x, v| x.project = v);
    each(&q.reviewers, |x, v| x.reviewer = v);
    each(&q.authors, |x, v| x.author = v);
    each(&q.assignees, |x, v| x.assignee = v);
    each(&q.labels, |x, v| x.label = v);
    if out.len() > MAX_LISTS {
        bail!("The filters have too many values. Choose fewer projects, people or labels.");
    }
    Ok(out)
}

/// True when the merge request has a value that the query excludes.
fn excluded(q: &Query, me: &str, m: &SourceMr) -> bool {
    let any = |field: &str, have: &[String]| {
        q.exclude.get(field).is_some_and(|no| no.iter().any(|v| {
            let v = if v == ME { me } else { v.as_str() };
            have.iter().any(|h| h.eq_ignore_ascii_case(v))
        }))
    };
    any("projects", std::slice::from_ref(&m.mr.project_path))
        || any("authors", std::slice::from_ref(&m.author))
        || any("reviewers", &m.reviewers)
        || any("assignees", &m.assignees)
        || any("labels", &m.labels)
}

fn found(sh: &S, board: &str, m: &SourceMr) -> Found {
    let key = key_of(&m.mr);
    let on = crate::tasks::board_of(sh, &key);
    Found {
        iid: m.mr.iid,
        summary: m.mr.title.clone(),
        project: m.mr.project_path.clone(),
        author: m.mr.author.clone(),
        draft: m.mr.draft,
        state: m.mr.state.clone(),
        updated: m.updated.clone(),
        url: m.mr.web_url.clone(),
        on_board: on.as_deref() == Some(board),
        other_board: on.filter(|b| b != board).map(|b| sh.config().board(&b).name.clone()).unwrap_or_default(),
        key,
    }
}

/// Reads the merge requests from GitLab, a few at a time, in the order of `refs`.
/// None: GitLab has no such merge request, or gives no access to it.
async fn read_all(gl: &GitLab, refs: &[(String, u64)]) -> Result<Vec<(String, Option<SourceMr>)>> {
    let list: Vec<_> = stream::iter(refs.iter().cloned())
        .map(|(path, iid)| async move { (format!("{path}!{iid}"), gl.mr_by_path(&path, iid).await) })
        .buffered(6)
        .collect()
        .await;
    list.into_iter().map(|(k, r)| r.map(|m| (k, m))).collect()
}

/// The Add merge requests dialog: the merge requests of the links in the text
/// (the filters do not apply), else a GitLab search. At most `limit`.
pub async fn find(sh: &S, board: &str, q: &Query, limit: usize) -> Result<Lookup> {
    let gl = sh.gitlab()?;
    let board = sh.config().board_or_first(board);
    if only_refs(&q.text, gl.base()) {
        let (refs, foreign) = refs_in(&q.text, gl.base());
        let mut out = Lookup { missing: foreign, ..Default::default() };
        for (k, m) in read_all(&gl, &refs).await? {
            match m {
                // GitLab gives the new path of a project that moved.
                Some(m) if !out.tickets.iter().any(|f| f.key == key_of(&m.mr)) => out.tickets.push(found(sh, &board, &m)),
                Some(_) => {}
                None => out.missing.push(k),
            }
        }
        return Ok(out);
    }
    let uses_me = [&q.reviewers, &q.authors, &q.assignees].into_iter().chain(q.exclude.values()).any(|l| l.iter().any(|v| v == ME));
    let me = if uses_me { crate::engine::gitlab_me(sh, &gl).await? } else { String::new() };
    let lists = lists(q, &me)?;
    if lists.is_empty() {
        return Ok(Lookup { search: true, ..Default::default() });
    }
    let limit = limit.clamp(1, MAX_FOUND);
    let (gl, me) = (&gl, me.as_str());
    let parts: Vec<Result<(Vec<SourceMr>, bool)>> =
        stream::iter(lists).map(|l| async move { gl.find_mrs(&l, limit, |m| !excluded(q, me, m)).await }).buffered(6).collect().await;
    let mut all: Vec<SourceMr> = Vec::new();
    let mut more = false;
    for p in parts {
        let (list, rest) = p?;
        more |= rest;
        for m in list {
            if !all.iter().any(|x| key_of(&x.mr) == key_of(&m.mr)) {
                all.push(m);
            }
        }
    }
    // Each list has the newest change first. GitLab's times are all in UTC.
    all.sort_by(|a, b| b.updated.cmp(&a.updated));
    more |= all.len() > limit;
    all.truncate(limit);
    Ok(Lookup { search: true, tickets: all.iter().map(|m| found(sh, &board, m)).collect(), missing: Vec::new(), more, asked: true })
}

/// GitLab's values for the dialog's filters. `projects`: the chosen projects (for the labels).
pub async fn suggest(sh: &S, field: &str, text: &str, projects: &[String]) -> Result<Vec<Choice>> {
    let gl = sh.gitlab()?;
    let text = text.trim();
    let list = match field {
        "projects" => gl.find_projects(text, 30).await?.into_iter().map(|p| (p.clone(), p)).collect(),
        // Without a word, GitLab gives its first users, not people you know.
        "reviewers" | "authors" | "assignees" if text.is_empty() => vec![],
        "reviewers" | "authors" | "assignees" => gl.find_users(text).await?.into_iter().map(|u| (u.username.clone(), format!("{} ({})", u.name, u.username))).collect(),
        "labels" => {
            // GitLab has labels by project: the chosen ones, else your newest ones.
            let from: Vec<String> = if projects.is_empty() { gl.find_projects("", 6).await? } else { projects.iter().take(6).cloned().collect() };
            let gl = &gl;
            let lists: Vec<_> = stream::iter(from).map(|p| async move { gl.project_labels(&p, text).await }).buffered(6).collect().await;
            let mut names: Vec<String> = lists.into_iter().filter_map(Result::ok).flatten().collect();
            names.sort_by_key(|n| n.to_lowercase());
            names.dedup();
            // A label of another project: use the text as it is.
            if !text.is_empty() && !names.iter().any(|n| n == text) {
                names.push(text.to_string());
            }
            names.into_iter().map(|n| (n.clone(), n)).collect()
        }
        _ => bail!("GitLab suggests no values for \"{field}\"."),
    };
    Ok(list.into_iter().map(|(value, label)| Choice { value, label }).collect())
}

/// Puts the merge requests that the text names on the board, in the lane
/// (empty: the first lane). No lane step starts. A card of the board that is
/// there already goes to the lane, when the call has one.
pub async fn add(sh: &S, board: &str, text: &str, lane: &str) -> Result<Added> {
    let gl = sh.gitlab()?;
    let b = sh.board(board);
    let (refs, foreign) = refs_in(text, gl.base());
    if refs.is_empty() && foreign.is_empty() {
        bail!("There is no merge request link in the text.");
    }
    if !lane.is_empty() && b.lane(lane).is_none() {
        bail!("The board has no lane \"{lane}\".");
    }
    let first = b.lanes.first().map(|l| l.id.clone()).unwrap_or_default();
    let mut out = Added { missing: foreign, ..Default::default() };
    let mut got: Vec<SourceMr> = Vec::new();
    for (k, m) in read_all(&gl, &refs).await? {
        match m {
            Some(m) if !got.iter().any(|x| key_of(&x.mr) == key_of(&m.mr)) => got.push(m),
            Some(_) => {}
            None => out.missing.push(k),
        }
    }
    let cfg = sh.config();
    let mut again: Vec<String> = Vec::new();
    crate::tasks::change(sh, |store| {
        for m in &got {
            let key = key_of(&m.mr);
            // The user wants it: a source can show it again too.
            store.dismissed.retain(|d| !(d.board == b.id && d.key == key));
            if let Some(t) = store.tasks.iter().find(|t| t.key == key) {
                let on = cfg.board(&t.board);
                if on.id == b.id {
                    again.push(key);
                } else {
                    out.problems.push(format!("{key} is on the board {}.", on.name));
                }
                continue;
            }
            let at = now();
            store.tasks.push(Task {
                key: key.clone(),
                summary: m.mr.title.clone(),
                description: m.description.clone(),
                issue_type: "Merge request".into(),
                priority: "Medium".into(),
                labels: m.labels.clone(),
                board: b.id.clone(),
                lane: if lane.is_empty() { first.clone() } else { lane.to_string() },
                created: if m.created.is_empty() { at.clone() } else { m.created.clone() },
                updated: at,
                mr: Some(m.mr.clone()),
                ..Default::default()
            });
            out.added.push(key);
        }
        Ok(())
    })?;
    for key in again {
        if !lane.is_empty() {
            match crate::engine::place(sh, &b.id, &key, lane).await {
                Ok(m) => out.problems.extend(m.problem.map(|p| format!("{key}: {p}"))),
                Err(e) => out.problems.push(format!("{key}: {e:#}")),
            }
        }
        out.already.push(key);
    }
    for m in &got {
        crate::sources::show_mr(sh, &key_of(&m.mr), &m.mr);
    }
    sh.emit();
    // The pipelines and the approvals: GitLab gives them one by one.
    let sh2 = sh.clone();
    tauri::async_runtime::spawn(async move { crate::engine::refresh_mrs(&sh2).await });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_merge_requests_in_text() {
        let base = "https://git.example.com";
        let t = "See https://git.example.com/acme/sub/api/-/merge_requests/482/diffs#note_1, (acme/web!91) https://GIT.example.com/acme/web/-/merge_requests/91 AP-12 hi! a!b acme/x!0";
        assert_eq!(refs_in(t, base), (vec![("acme/sub/api".into(), 482), ("acme/web".into(), 91)], vec![]));
        let other = "https://gitlab.com/a/b/-/merge_requests/3";
        assert_eq!(refs_in(other, base), (vec![], vec![other.to_string()]));
        // A GitLab under a path, and a host that only starts the same.
        assert_eq!(refs_in("https://h.io/gitlab/a/b/-/merge_requests/3", "https://h.io/gitlab").0, [("a/b".to_string(), 3)]);
        assert!(refs_in("https://git.example.com.evil.io/a/b/-/merge_requests/3", base).0.is_empty());
        assert!(only_refs("acme/web!91 https://git.example.com/a/b/-/merge_requests/3", base));
        assert!(!only_refs("retry acme/web!91", base));
        assert!(!only_refs(" ", base));
    }

    #[test]
    fn each_value_is_a_list() {
        let q = Query { reviewers: vec![ME.into()], projects: vec!["a/b".into(), "a/c".into()], ..Default::default() };
        let l = lists(&q, "dana").unwrap();
        assert_eq!(l.iter().map(|x| (x.project.as_str(), x.reviewer.as_str())).collect::<Vec<_>>(), [("a/b", "dana"), ("a/c", "dana")]);
        assert!(lists(&Query { drafts: true, updated_days: 7, ..Default::default() }, "").unwrap().is_empty(), "nothing to search for");
        assert!(lists(&Query { text: "x".into(), ..Default::default() }, "").unwrap().is_empty());
        let many: Vec<String> = (0..9).map(|i| format!("u{i}")).collect();
        assert!(lists(&Query { authors: many.clone(), labels: many, ..Default::default() }, "").is_err());
    }

    #[test]
    fn excludes_by_any_value() {
        let m = SourceMr { author: "dana".into(), labels: vec!["wip".into(), "ui".into()], reviewers: vec!["me".into()], ..Default::default() };
        let no = |field: &str, v: &str| excluded(&Query { exclude: [(field.to_string(), vec![v.to_string()])].into(), ..Default::default() }, "me", &m);
        assert!(no("labels", "UI") && no("authors", "dana") && no("reviewers", ME));
        assert!(!no("authors", ME) && !no("labels", "api") && !no("assignees", "dana"));
    }
}
