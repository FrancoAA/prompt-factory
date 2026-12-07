//! Stage effects: what a stage result does outside Prompt Factory.
//!
//! An effect sends one thing for each item of a result list: a comment on
//! the card's merge request (on the item's file and line when it has them),
//! or a Jira issue. With "Ask me first" (the default) the result waits: the
//! user chooses the items on the card and clicks. Without it, all items go out
//! when the stage ends. The run log keeps what went out, with links, so an
//! item is never sent twice.

use crate::actions::{self, EffectRun, SentItem};
use crate::config::{Effect, EffectKind, Stage};
use crate::engine::{self, S};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;

/// The items of the effect's list in a stage result.
fn items(result: &Value, e: &Effect) -> Vec<Value> {
    result[&e.list].as_array().cloned().unwrap_or_default()
}

/// After a stage result, before the run ends: notes the effects that its
/// outcome sends (those with items). Returns true when one asks the user
/// first: then the result waits.
pub fn prepare(sh: &S, run_id: &str, st: &Stage, outcome: &str) -> bool {
    let mut log = sh.action_runs.lock().unwrap();
    let Some(r) = log.iter_mut().find(|r| r.id == run_id) else { return false };
    let list: Vec<&Effect> = st.effects.iter().filter(|e| e.applies(outcome) && !items(&r.result, e).is_empty()).collect();
    r.effects = list
        .iter()
        .map(|e| EffectRun { effect: e.id.clone(), state: if e.ask { "asks" } else { "sending" }.into(), ..Default::default() })
        .collect();
    list.iter().any(|e| e.ask)
}

/// After the run ended: sends all items of the effects that do not ask.
pub fn launch(sh: &S, run_id: &str, st: &Stage) {
    let Some(r) = sh.action_runs.lock().unwrap().iter().find(|r| r.id == run_id).cloned() else { return };
    for x in r.effects.iter().filter(|x| x.state == "sending") {
        let Some(e) = st.effect(&x.effect) else { continue };
        let n = items(&r.result, e).len();
        let (sh, run_id, effect) = (sh.clone(), run_id.to_string(), e.id.clone());
        tauri::async_runtime::spawn(async move {
            if let Err(e) = send_as(&sh, &run_id, &effect, &(0..n).collect::<Vec<_>>(), true).await {
                crate::debug::error("effects", &format!("{run_id}: {e:#}"));
            }
        });
    }
}

/// Sends the chosen items (by place in the list). Items that went out before
/// are not sent again. The result stops waiting when no effect waits any more.
pub async fn send(sh: &S, run_id: &str, effect_id: &str, chosen: &[usize]) -> Result<()> {
    send_as(sh, run_id, effect_id, chosen, false).await
}

/// `auto`: the send that starts by itself when the stage ends, for an effect
/// that did not ask first when the stage started.
async fn send_as(sh: &S, run_id: &str, effect_id: &str, chosen: &[usize], auto: bool) -> Result<()> {
    // One send per effect at a time: a second click (or a second viewer)
    // would read the same `sent` list and send the same items again.
    let _claim = Claim::take(run_id, effect_id).ok_or_else(|| anyhow!("These items are being sent now."))?;
    let run = sh.action_runs.lock().unwrap().iter().find(|r| r.id == run_id).cloned().ok_or_else(|| anyhow!("The result is gone."))?;
    let b = sh.board(&run.board);
    let st = b.stage(run.action.trim_start_matches(crate::config::step::STAGE)).cloned().ok_or_else(|| anyhow!("The stage is gone."))?;
    let e = st.effect(effect_id).cloned().ok_or_else(|| anyhow!("The effect is gone. It may have been removed in Settings → Stages."))?;
    let er = run.effects.iter().find(|x| x.effect == effect_id).cloned().ok_or_else(|| anyhow!("This result has no such effect."))?;
    if er.state == "done" || er.state == "skipped" {
        bail!("This effect is finished.");
    }
    // The user turned on "Ask me first" while the stage ran: nothing goes out
    // by itself. The result waits for the user's choice, as the setting says.
    if auto && e.ask {
        if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == run_id) {
            r.state = "waits".into();
            if let Some(x) = r.effects.iter_mut().find(|x| x.effect == effect_id) {
                x.state = "asks".into();
            }
        }
        actions::save_log(sh);
        sh.emit();
        return Ok(());
    }
    let all = items(&run.result, &e);
    let todo: Vec<usize> = chosen.iter().copied().filter(|i| *i < all.len() && !er.sent.iter().any(|s| s.item == *i)).collect();
    if todo.is_empty() {
        bail!("Choose at least one item that did not go out yet.");
    }
    set(sh, run_id, effect_id, |x| {
        x.state = "sending".into();
        x.error.clear();
    });
    // Each item that goes out is saved at once: when the app stops in the
    // middle, a send again does not repeat it.
    let out = Out { sh, run_id, effect_id };
    let res = match e.kind {
        EffectKind::MrComments => mr_comments(&out, &run, &e, &all, &todo).await,
        EffectKind::JiraIssues => jira_issues(&out, &run.key, &st, &e, &all, &todo).await,
    };
    let errors = match res {
        Ok(x) => x,
        Err(err) => vec![err.to_string()],
    };
    crate::debug::log("effects", &format!("{}: {} sent, {} failed", run.key, effect_id, errors.len()));
    set(sh, run_id, effect_id, |x| {
        x.state = if errors.is_empty() { "done" } else { "failed" }.into();
        x.error = errors.join("\n");
    });
    settle(sh, run_id, &st);
    Ok(())
}

/// The effects that are being sent now, as (run, effect).
static IN_FLIGHT: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

struct Claim((String, String));

impl Claim {
    fn take(run_id: &str, effect_id: &str) -> Option<Claim> {
        let id = (run_id.to_string(), effect_id.to_string());
        let mut busy = IN_FLIGHT.lock().unwrap();
        if busy.contains(&id) {
            return None;
        }
        busy.push(id.clone());
        Some(Claim(id))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        IN_FLIGHT.lock().unwrap().retain(|x| *x != self.0);
    }
}

/// After a restart nothing sends the effects that were sending when the app
/// stopped. They become "failed", so that the user can send the rest again.
pub fn recover(log: &mut [actions::ActionRun]) {
    for x in log.iter_mut().flat_map(|r| r.effects.iter_mut()).filter(|x| x.state == "sending") {
        x.state = "failed".into();
        x.error = "Prompt Factory stopped before all items went out. The items that went out are marked; send the others again.".into();
    }
}

/// The user goes on without sending: the effects that wait are skipped.
pub fn skip_waiting(r: &mut actions::ActionRun) {
    for x in r.effects.iter_mut().filter(|x| x.state == "asks" || x.state == "failed") {
        x.state = "skipped".into();
    }
}

fn set(sh: &S, run_id: &str, effect_id: &str, f: impl FnOnce(&mut EffectRun)) {
    if let Some(x) = sh
        .action_runs
        .lock()
        .unwrap()
        .iter_mut()
        .find(|r| r.id == run_id)
        .and_then(|r| r.effects.iter_mut().find(|x| x.effect == effect_id))
    {
        f(x);
    }
    actions::save_log(sh);
    sh.emit();
}

/// A result that waited only for its effects is done when they are.
fn settle(sh: &S, run_id: &str, st: &Stage) {
    {
        let mut log = sh.action_runs.lock().unwrap();
        let Some(r) = log.iter_mut().find(|r| r.id == run_id) else { return };
        let open = r.effects.iter().any(|x| matches!(x.state.as_str(), "asks" | "sending" | "failed"));
        let outcome_waits = st.outcome(&r.outcome).is_none_or(|o| o.wait);
        if r.state == "waits" && !open && !outcome_waits {
            r.state = "ok".into();
        }
    }
    actions::save_log(sh);
    sh.emit();
}

// ---------------------------------------------------------------- text

/// A value as one line of text.
fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.trim().to_string(),
        other => other.to_string(),
    }
}

/// "file_path" → "File path".
fn label(name: &str) -> String {
    let n = name.replace('_', " ");
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// A short value with no path or sentence in it, for example a severity.
fn is_tag(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 14 && !s.contains(['/', '.', ':', '\n'])
}

/// Item fields that hold the main text, best first.
const MAIN_NAMES: [&str; 7] = ["text", "description", "problem", "message", "finding", "body", "comment"];

/// The main text of an item: a field named like the problem, else the longest
/// text that is not a tag.
fn main_text(item: &Value) -> String {
    let Some(o) = item.as_object() else { return text(item) };
    let fields: Vec<(&String, String)> = o.iter().map(|(k, v)| (k, text(v))).filter(|(_, v)| !v.is_empty()).collect();
    MAIN_NAMES
        .iter()
        .find_map(|n| fields.iter().find(|(k, _)| k.as_str() == *n))
        .or_else(|| fields.iter().filter(|(_, v)| !is_tag(v)).max_by_key(|(_, v)| v.len()))
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

/// A Jira summary for an item: its title field, else the first line of its main text.
fn item_title(item: &Value, title_field: &str) -> String {
    let t = if title_field.is_empty() { String::new() } else { text(&item[title_field]) };
    let t = if t.trim().is_empty() { main_text(item) } else { t };
    let line = t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    if line.chars().count() > 120 {
        format!("{}…", line.chars().take(119).collect::<String>().trim_end())
    } else {
        line.to_string()
    }
}

/// The item as Markdown, without the `skip` fields: the short values first
/// in bold, then the longest text, then the other values with their names.
fn item_markdown(item: &Value, skip: &[&str]) -> String {
    let Some(o) = item.as_object() else { return text(item) };
    let fields: Vec<(&String, String)> = o.iter().filter(|(k, _)| !skip.contains(&k.as_str())).map(|(k, v)| (k, text(v))).filter(|(_, v)| !v.is_empty()).collect();
    // The main line: a field named like the problem, else the longest text.
    let main = MAIN_NAMES
        .iter()
        .find_map(|n| fields.iter().find(|(k, v)| k.as_str() == *n && !is_tag(v)))
        .or_else(|| fields.iter().filter(|(_, v)| !is_tag(v)).max_by_key(|(_, v)| v.len()))
        .map(|(k, _)| k.as_str());
    let tags: Vec<String> = fields.iter().filter(|(k, v)| Some(k.as_str()) != main && is_tag(v)).map(|(_, v)| format!("**{v}**")).collect();
    let mut out = String::new();
    if !tags.is_empty() {
        out.push_str(&tags.join(" · "));
        out.push_str(" — ");
    }
    if let Some(m) = main.and_then(|m| fields.iter().find(|(k, _)| k.as_str() == m)) {
        out.push_str(&m.1);
    }
    for (k, v) in fields.iter().filter(|(k, v)| Some(k.as_str()) != main && !is_tag(v)) {
        if v.contains('\n') {
            out.push_str(&format!("\n\n**{}:**\n{v}", label(k)));
        } else {
            out.push_str(&format!("\n\n**{}:** {v}", label(k)));
        }
    }
    out.trim().to_string()
}

/// The item as plain text for a Jira description, without the title field.
fn item_plain(item: &Value, skip: &[&str]) -> String {
    let Some(o) = item.as_object() else { return text(item) };
    o.iter()
        .filter(|(k, _)| !skip.contains(&k.as_str()))
        .map(|(k, v)| (k, text(v)))
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| if v.contains('\n') { format!("{}:\n{v}", label(k)) } else { format!("{}: {v}", label(k)) })
        .collect::<Vec<_>>()
        .join("\n\n")
}

// ---------------------------------------------------------------- merge request comments

/// Where a send saves each item that went out.
struct Out<'a> {
    sh: &'a S,
    run_id: &'a str,
    effect_id: &'a str,
}

impl Out<'_> {
    fn sent(&self, item: SentItem) {
        set(self.sh, self.run_id, self.effect_id, |x| x.sent.push(item));
    }
}

/// The errors of the items that did not go out.
type Errors = Vec<String>;

async fn mr_comments(out: &Out<'_>, run: &actions::ActionRun, e: &Effect, all: &[Value], todo: &[usize]) -> Result<Errors> {
    let (sh, key) = (out.sh, run.key.as_str());
    // The merge request that the stage looked at. Results from before this
    // was saved use the card's merge request.
    let mr = run.mr.clone().or_else(|| engine::ticket_mr(sh, key)).ok_or_else(|| anyhow!("{key} has no merge request to comment on."))?;
    let same = |a: &crate::gitlab::MergeRequest| a.iid == mr.iid && (a.project_path == mr.project_path || (mr.project_id > 0 && a.project_id == mr.project_id));
    if let Some(now) = engine::ticket_mr(sh, key)
        && !same(&now)
    {
        bail!("The card's merge request is !{} now; the stage looked at !{}. Nothing was posted. Run the stage again.", now.iid, mr.iid);
    }
    let gl = sh.gitlab()?;
    let refs = gl.diff_refs(&mr).await?;
    // New commits since the stage looked: the line numbers can be wrong now,
    // so each item goes on the merge request and names its place and commit.
    let moved = !mr.sha.is_empty() && !refs.head.is_empty() && refs.head != mr.sha;
    let short = mr.sha.chars().take(8).collect::<String>();
    let credit = if sh.config().git.attribution { "\n\n<sub>Posted with Prompt Factory</sub>" } else { "" };
    let mut errors = Vec::new();
    for &i in todo {
        let item = &all[i];
        let path = text(&item[&e.file_field]);
        let line = item[&e.line_field].as_u64().or_else(|| text(&item[&e.line_field]).parse().ok()).filter(|n| *n > 0);
        let body = format!("{}{credit}", item_markdown(item, &[e.file_field.as_str(), e.line_field.as_str()]));
        let at = match (path.is_empty(), line) {
            (false, Some(n)) => format!("{path}:{n}"),
            (false, None) => path.clone(),
            _ => String::new(),
        };
        let named = if moved { format!("`{at}` (at commit {short})\n\n{body}") } else { format!("`{at}`\n\n{body}") };
        // On its line when GitLab accepts it. When GitLab refuses the line
        // (a clear 400 or 422), a comment that names the place. On any other
        // error GitLab may have made the comment: nothing more is sent.
        let res = match (path.is_empty(), line) {
            (false, Some(n)) if !moved => match gl.comment_on_line(&mr, &refs, &path, n, &body).await {
                Ok(link) => Ok(link),
                Err(err) if crate::gitlab::is_refusal(&err) => gl.comment(&mr, &named).await,
                Err(err) => Err(err),
            },
            (false, _) => gl.comment(&mr, &named).await,
            _ => gl.comment(&mr, &body).await,
        };
        match res {
            Ok(link) => out.sent(SentItem { item: i, link, label: if at.is_empty() { format!("!{}", mr.iid) } else { at } }),
            Err(err) => errors.push(format!("Item {}: {err}", i + 1)),
        }
    }
    Ok(errors)
}

// ---------------------------------------------------------------- Jira issues

async fn jira_issues(out: &Out<'_>, key: &str, st: &Stage, e: &Effect, all: &[Value], todo: &[usize]) -> Result<Errors> {
    let sh = out.sh;
    let jira = sh.jira()?;
    let card = sh.ticket(key);
    let jira_card = card.as_ref().filter(|t| !t.local);
    let project = if !e.project.is_empty() {
        e.project.clone()
    } else {
        jira_card.map(|t| t.project_key.clone()).ok_or_else(|| anyhow!("Choose the Jira project of the effect in Settings → Stages: {key} is not a Jira ticket."))?
    };
    let types = jira.issue_types(&project).await?;
    let ty = types
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(&e.issue_type))
        .ok_or_else(|| anyhow!("Jira project {project} has no issue type \"{}\". It has: {}.", e.issue_type, types.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ")))?;
    let screen = jira.create_fields(&project, &ty.id).await?;
    let me = sh.me.lock().unwrap().clone();
    let url = card.as_ref().map(|t| t.url.clone()).unwrap_or_default();
    let found = if url.is_empty() { format!("Found by the {} stage on {key}.", st.name) } else { format!("Found by the {} stage on {key}: {url}", st.name) };
    let credit = if sh.config().git.attribution { "\n\nCreated with Prompt Factory." } else { "" };
    let mut errors = Vec::new();
    for &i in todo {
        let item = &all[i];
        let mut summary = item_title(item, &e.title_field);
        if summary.is_empty() {
            summary = format!("{} from {key}", e.issue_type);
        }
        let new = crate::jira::NewIssue {
            project: project.clone(),
            issue_type: ty.id.clone(),
            summary,
            description: format!("{}\n\n{found}{credit}", item_plain(item, &[e.title_field.as_str()])),
            ..Default::default()
        };
        match jira.create_issue(&new, &screen, me.as_ref()).await {
            Ok(new_key) => {
                // Saved before the link: the issue exists now, and a send
                // again after a stop in the link must not make it twice.
                out.sent(SentItem { item: i, link: jira.browse_url(&new_key), label: new_key.clone() });
                if let Some(t) = jira_card
                    && let Err(err) = jira.relate(&new_key, &t.key).await
                {
                    crate::debug::error("effects", &format!("Could not link {new_key} to {}: {err}", t.key));
                }
            }
            Err(err) => errors.push(format!("Item {}: {err}", i + 1)),
        }
    }
    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_send_per_effect_at_a_time() {
        let a = Claim::take("run-claim", "fx").expect("the first send goes");
        assert!(Claim::take("run-claim", "fx").is_none(), "a second click while it sends is refused");
        assert!(Claim::take("run-claim", "other").is_some(), "another effect can send");
        drop(a);
        assert!(Claim::take("run-claim", "fx").is_some(), "after the send, the effect can send again");
    }

    #[test]
    fn a_send_that_stopped_with_the_app_can_go_again() {
        let r = actions::ActionRun {
            effects: vec![
                EffectRun { effect: "a".into(), state: "sending".into(), ..Default::default() },
                EffectRun { effect: "b".into(), state: "done".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut log = vec![r];
        recover(&mut log);
        assert_eq!(log[0].effects[0].state, "failed");
        assert!(!log[0].effects[0].error.is_empty());
        assert_eq!(log[0].effects[1].state, "done");
    }

    #[test]
    fn item_markdown_puts_tags_first_and_skips_the_place() {
        let item = json!({ "file": "src/a.rs", "line": 88, "severity": "blocker", "text": "The client retries a 400 response.", "evidence": "Test retries_on_400 sends 5 requests." });
        let md = item_markdown(&item, &["file", "line"]);
        assert!(md.starts_with("**blocker** — "), "{md}");
        assert!(md.contains("**Evidence:** Test retries_on_400 sends 5 requests."), "{md}");
        assert!(!md.contains("src/a.rs") && !md.contains("88"), "{md}");
        // `text` is the main line, though the evidence is longer.
        assert!(md.starts_with("**blocker** — The client retries a 400 response."), "{md}");
    }

    #[test]
    fn item_title_uses_the_title_field_else_the_main_text() {
        let item = json!({ "file": "src/a.rs", "severity": "minor", "text": "The query has no LIMIT.\nA large table loads." });
        assert_eq!(item_title(&item, ""), "The query has no LIMIT.");
        assert_eq!(item_title(&json!({ "title": "Coupon applies twice", "text": "x" }), "title"), "Coupon applies twice");
        assert_eq!(item_title(&json!({ "title": "", "text": "Falls back" }), "title"), "Falls back");
        assert!(item_title(&json!({ "text": "a".repeat(300) }), "").chars().count() <= 120);
    }

    #[test]
    fn item_plain_lists_the_fields_without_the_title() {
        let item = json!({ "title": "A coupon applies twice", "steps": "1. Add an item\n2. Apply SAVE10", "expected": "Already applied", "actual": "10% off again" });
        let txt = item_plain(&item, &["title"]);
        assert!(!txt.contains("A coupon applies twice"));
        assert!(txt.contains("Steps:\n1. Add an item"), "{txt}");
        assert!(txt.contains("Expected: Already applied"), "{txt}");
    }
}
