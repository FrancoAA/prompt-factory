//! The review comments on the merge requests of the runs: read them from
//! GitLab, tell the user about new ones, and send them to the developer agent.
//! Nothing here writes to GitLab.

use super::model::{Run, SentReview};
use super::mrs::{Fix, can_fix, start_fix, ticket_mr};
use super::state::S;
use crate::actions::now;
use crate::gitlab::{GitLab, MergeRequest, ReviewComment};
use crate::prompts;
use anyhow::{Result, bail};
use serde_json::Value;

/// `Run::fixing` while the agent works on review comments.
pub(super) const REVIEW: &str = "review";

/// Reads the comments on the open merge request of each run with a developer agent.
pub async fn read_reviews(sh: &S) {
    let Ok(gl) = sh.gitlab() else { return };
    let keys: Vec<String> =
        sh.runs.lock().unwrap().values().filter(|r| r.impl_thread.as_ref().is_some_and(|t| !t.id.is_empty())).map(|r| r.key.clone()).collect();
    for key in &keys {
        read_one(sh, &gl, key).await;
    }
    sh.reviews.lock().unwrap().retain(|k, _| keys.contains(k));
}

/// The comments of one ticket. When GitLab does not answer, the last ones stay.
pub(super) async fn read_one(sh: &S, gl: &GitLab, key: &str) {
    let list = match ticket_mr(sh, key).filter(|m| m.state == "opened" && m.comments > 0) {
        Some(mr) => match gl.review_comments(&mr).await {
            Ok(l) => l,
            Err(_) => return,
        },
        None => vec![],
    };
    keep(sh, key, list);
}

/// Keeps the comments in memory, and puts new ones on the timeline.
fn keep(sh: &S, key: &str, list: Vec<ReviewComment>) {
    let me = sh.gitlab_user.lock().unwrap().as_ref().map(|u| u.username.clone()).unwrap_or_default();
    let changed = {
        let mut all = sh.reviews.lock().unwrap();
        let changed = all.get(key).map_or(!list.is_empty(), |old| *old != list);
        if list.is_empty() {
            all.remove(key);
        } else {
            all.insert(key.to_string(), list.clone());
        }
        changed
    };
    let newest = list.iter().map(|c| c.note).max().unwrap_or(0);
    if sh.get_run(key).is_some_and(|r| newest > r.review_seen) {
        sh.update(key, |r| tell(r, news(&list, r.review_seen, &me, chrono::Utc::now()), newest));
    } else if changed {
        sh.emit();
    }
}

fn tell(r: &mut Run, news: Vec<String>, newest: u64) {
    r.review_seen = r.review_seen.max(newest);
    if news.is_empty() {
        return;
    }
    let e = r.event(REVIEW, format!("{} new review comment{}", news.len(), if news.len() == 1 { "" } else { "s" }));
    match news.as_slice() {
        [one] => e.detail = one.clone(),
        _ => e.items = news,
    }
}

/// `Dana Ortiz: Add a test.` for each note that another person wrote after the
/// note `seen`. On the first look at a merge request (0), old notes are no news.
fn news(list: &[ReviewComment], seen: u64, me: &str, at: chrono::DateTime<chrono::Utc>) -> Vec<String> {
    let recent = |ts: &str| chrono::DateTime::parse_from_rfc3339(ts).is_ok_and(|d| at.signed_duration_since(d).num_hours() < 24);
    let mut out: Vec<(u64, String)> = Vec::new();
    for c in list {
        let notes = std::iter::once((c.first, &c.author, &c.username, &c.body, &c.created))
            .chain(c.replies.iter().map(|r| (r.note, &r.author, &r.username, &r.body, &r.created)));
        for (n, author, user, body, created) in notes {
            if user != me && n > seen && (seen > 0 || recent(created)) {
                out.push((n, format!("{author}: {}", one_line(body, 160))));
            }
        }
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

fn one_line(s: &str, max: usize) -> String {
    crate::stats::head_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// The comments with what the run knows: when each went to the agent, its
/// answer, and if it still waits for the agent (`open`).
pub(super) fn with_run(list: &[ReviewComment], r: &Run, me: &str) -> Vec<ReviewComment> {
    list.iter()
        .cloned()
        .map(|mut c| {
            let sent = r.review_sent.get(&c.id);
            if let Some(s) = sent {
                c.answer = s.answer.clone();
                if s.note >= c.note {
                    c.sent = s.at.clone();
                }
            }
            // After the agent had it, the user's own reply ("fixed") asks for nothing.
            let my_reply = sent.is_some() && !me.is_empty() && c.last_user() == me;
            c.open = c.thread && c.sent.is_empty() && !my_reply;
            c
        })
        .collect()
}

/// Sends the review comments with these ids to the developer agent, in one
/// turn, with an optional note from the user.
pub async fn send_review(sh: &S, key: &str, ids: &[String], note: &str) -> Result<()> {
    let Fix { gl, mr, branch, thread_id } = can_fix(sh, key).await?;
    // Read again: a reviewer can resolve or change a comment at any time.
    let all = gl.review_comments(&mr).await?;
    keep(sh, key, all.clone());
    let picked: Vec<ReviewComment> = all.into_iter().filter(|c| ids.contains(&c.id)).collect();
    if picked.is_empty() {
        bail!("These comments of merge request !{} are resolved now.", mr.iid);
    }
    let msg = prompts::review_comments_message(key, &mr, &branch, &picked, note);
    start_fix(sh, key, REVIEW, thread_id, msg, |r| mark_sent(r, &mr, &picked, note));
    Ok(())
}

fn mark_sent(r: &mut Run, mr: &MergeRequest, picked: &[ReviewComment], note: &str) {
    let at = now();
    r.fix_comments = picked.iter().map(|c| c.id.clone()).collect();
    for c in picked {
        r.review_sent.insert(c.id.clone(), SentReview { note: c.note, at: at.clone(), answer: String::new() });
    }
    let n = picked.len();
    let e = r.event("start", format!("Sent {n} review comment{} of merge request !{} to the agent", if n == 1 { "" } else { "s" }, mr.iid));
    e.detail = note.trim().to_string();
    e.items = picked
        .iter()
        .map(|c| match c.place() {
            p if p.is_empty() => format!("{}: {}", c.author, one_line(&c.body, 160)),
            p => format!("`{p}` {}: {}", c.author, one_line(&c.body, 160)),
        })
        .collect();
}

/// The agent's reply to each review comment of the turn, by its number.
pub(super) fn take_answers<'a>(r: &mut Run, replies: impl Iterator<Item = &'a Value>) {
    for x in replies {
        let n = x["comment"].as_u64().unwrap_or(0) as usize;
        let Some(s) = n.checked_sub(1).and_then(|i| r.fix_comments.get(i)).and_then(|id| r.review_sent.get_mut(id)) else { continue };
        let text = x["text"].as_str().unwrap_or_default().trim();
        let start = match x["status"].as_str() {
            Some("fixed") => "Fixed",
            Some("wont_fix") => "Not changed",
            _ => "",
        };
        s.answer = [start, text].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(": ");
    }
}

/// The comments that Autopilot can send now: the open threads, when nobody
/// wrote for `quiet` minutes (a reviewer often writes more than one) and at
/// least one is newer than the last one that Autopilot handled.
pub(crate) fn ready(r: &Run, list: &[ReviewComment], quiet: i64, at: chrono::DateTime<chrono::Utc>) -> Vec<String> {
    let open: Vec<&ReviewComment> = list.iter().filter(|c| c.open).collect();
    let is_quiet = |c: &&ReviewComment| chrono::DateTime::parse_from_rfc3339(&c.updated).is_ok_and(|d| at.signed_duration_since(d).num_minutes() >= quiet);
    if !open.iter().all(is_quiet) || !open.iter().any(|c| c.note > r.auto_review_note) {
        return vec![];
    }
    open.iter().map(|c| c.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gitlab::ReviewReply;
    use serde_json::json;

    fn at(s: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    fn comment(id: &str, note: u64, user: &str) -> ReviewComment {
        let time = "2026-12-23T10:00:00Z".to_string();
        ReviewComment {
            id: id.into(),
            first: note,
            note,
            author: user.to_uppercase(),
            username: user.into(),
            body: "Add a\n test.".into(),
            path: "a.rs".into(),
            line: 3,
            thread: true,
            created: time.clone(),
            updated: time,
            ..Default::default()
        }
    }

    fn reply(c: &mut ReviewComment, note: u64, user: &str) {
        c.note = note;
        c.replies.push(ReviewReply { note, author: user.to_uppercase(), username: user.into(), body: "Yes".into(), created: c.created.clone() });
    }

    #[test]
    fn only_new_notes_of_other_people_are_news() {
        let mut a = comment("a", 5, "dana");
        reply(&mut a, 9, "lee");
        let list = [a, comment("b", 7, "me")];
        let soon = at("2026-12-23T11:00:00Z");
        assert_eq!(news(&list, 5, "me", soon), ["LEE: Yes"]);
        assert_eq!(news(&list, 9, "me", soon), Vec::<String>::new());
        // The first look: the notes of the last day only.
        assert_eq!(news(&list, 0, "me", soon), ["DANA: Add a test.", "LEE: Yes"]);
        assert!(news(&list, 0, "me", at("2026-12-27T11:00:00Z")).is_empty());
    }

    #[test]
    fn a_new_reply_opens_a_sent_comment_again() {
        let mut r = Run::default();
        let mr = MergeRequest { iid: 7, ..Default::default() };
        let mut a = comment("a", 5, "dana");
        let single = ReviewComment { thread: false, ..comment("s", 6, "lee") };
        let open = |r: &Run, c: &ReviewComment| with_run(std::slice::from_ref(c), r, "me")[0].open;
        assert!(open(&r, &a));
        assert!(!open(&r, &single), "a single comment is the user's choice");
        mark_sent(&mut r, &mr, std::slice::from_ref(&a), " Keep it small. ");
        let e = r.events.last().unwrap();
        assert_eq!((e.text.as_str(), e.detail.as_str()), ("Sent 1 review comment of merge request !7 to the agent", "Keep it small."));
        assert_eq!(e.items, ["`a.rs:3` DANA: Add a test."]);
        assert!(!open(&r, &a));
        // The user's reply asks for nothing; the reviewer's does.
        reply(&mut a, 8, "me");
        assert!(!open(&r, &a));
        reply(&mut a, 9, "dana");
        assert!(open(&r, &a));
    }

    #[test]
    fn the_replies_of_the_agent_go_to_their_comments() {
        let mut r = Run::default();
        mark_sent(&mut r, &MergeRequest::default(), &[comment("a", 1, "x"), comment("b", 2, "x"), comment("c", 3, "x")], "");
        let out = json!([
            { "comment": 3, "status": "answered", "text": "It is a cache." },
            { "comment": 1, "status": "fixed", "text": "" },
            { "comment": 2, "status": "wont_fix", "text": "The test exists." },
            { "comment": 9, "status": "fixed", "text": "" },
        ]);
        take_answers(&mut r, out.as_array().unwrap().iter());
        let got: Vec<&str> = r.review_sent.values().map(|s| s.answer.as_str()).collect();
        assert_eq!(got, ["Fixed", "Not changed: The test exists.", "It is a cache."]);
    }

    #[test]
    fn autopilot_waits_until_the_reviewer_is_quiet() {
        let mut r = Run::default();
        let mut late = comment("b", 6, "lee");
        late.updated = "2026-12-23T10:08:00Z".into();
        let list = with_run(&[comment("a", 5, "dana"), late, ReviewComment { thread: false, ..comment("s", 7, "lee") }], &r, "me");
        assert!(ready(&r, &list, 10, at("2026-12-23T10:12:00Z")).is_empty());
        assert_eq!(ready(&r, &list, 10, at("2026-12-23T10:18:00Z")), ["a", "b"]);
        // Each comment one time.
        r.auto_review_note = 6;
        assert!(ready(&r, &list, 10, at("2026-12-23T10:18:00Z")).is_empty());
    }
}
