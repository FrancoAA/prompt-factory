//! Stages: a board's own agent steps (Settings → Stages). A lane step
//! `stage:<id>` starts one when a card enters the lane, or the ticket panel
//! runs one by hand. The agent gives back a summary, an outcome and the
//! stage's result fields; the outcome moves the card or makes it wait for the
//! user. Results go in the action log (kind "stage").

use crate::actions::{self, Context, Moving};
use crate::config::{FieldKind, ResultField, Stage, Workspace, step};
use crate::engine::{self, S};
use crate::prompts;
use crate::t3::TurnTarget;
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value, json};
use std::time::Duration;

/// Earlier stage results in a stage's message: at most this many.
const EARLIER: usize = 6;

// ---------------------------------------------------------------- schema

fn field_schema(f: &ResultField) -> Value {
    let mut v = match f.kind {
        FieldKind::Text => json!({ "type": "string" }),
        FieldKind::Number => json!({ "type": "number" }),
        FieldKind::Flag => json!({ "type": "boolean" }),
        FieldKind::Choice => json!({ "type": "string", "enum": f.choices }),
        FieldKind::List => {
            let items = if f.items.is_empty() { json!({ "type": "string" }) } else { object_schema(&f.items, Map::new(), Vec::new()) };
            json!({ "type": "array", "items": items })
        }
    };
    if !f.help.is_empty() {
        v["description"] = json!(f.help);
    }
    v
}

/// An object with the fields (all required) and the `extra` properties first.
fn object_schema(fields: &[ResultField], mut props: Map<String, Value>, mut required: Vec<String>) -> Value {
    for f in fields {
        props.insert(f.name.clone(), field_schema(f));
        required.push(f.name.clone());
    }
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

/// The output schema: `summary`, `outcome` and the stage's fields.
pub fn schema(st: &Stage) -> Value {
    let names: Vec<&str> = st.outcomes.iter().map(|o| o.name.as_str()).collect();
    let mut props = Map::new();
    props.insert("summary".into(), json!({ "type": "string", "description": "What you did and the result, in 1 to 6 short sentences." }));
    props.insert("outcome".into(), json!({ "type": "string", "enum": names, "description": "How the stage ended. See the outcomes in the message." }));
    object_schema(&st.fields, props, vec!["summary".into(), "outcome".into()])
}

// ---------------------------------------------------------------- message

/// The stage's earlier results on this card (this board), oldest first: (stage name, outcome, summary, fields).
fn earlier(sh: &S, board: &str, key: &str) -> Vec<(String, String, String, Value)> {
    let log = sh.action_runs.lock().unwrap();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<_> = log
        .iter()
        .rev()
        .filter(|r| r.key == key && r.board == board && r.kind == "stage" && (r.state == "ok" || r.state == "waits"))
        .filter(|r| seen.insert(r.action.clone()))
        .take(EARLIER)
        .map(|r| (r.name.clone(), r.outcome.clone(), r.detail.clone(), r.result.clone()))
        .collect();
    out.reverse();
    out
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    format!("{}…", s.chars().take(max).collect::<String>())
}

/// Where the agent works, in words, for the message.
fn workspace_text(st: &Stage, ctx: &Context, project: &str, branch: &str) -> String {
    match st.workspace {
        Workspace::None => "Work without a repository. Do not create or change files.\n".into(),
        Workspace::Repository => format!("You are in the repository of the T3 Code project \"{project}\". Read the code, and run commands that change nothing. Do not change files, commit or push.\n"),
        Workspace::Branch => format!("You work on the new branch `{branch}` in its own worktree of \"{project}\". Commit your changes on it. Do not push and do not open a merge request.\n"),
        Workspace::MergeRequest => {
            let m = ctx.mr.clone().unwrap_or_default();
            let iid = m.iid;
            let src = &m.source_branch;
            let dst = if m.target_branch.is_empty() { "main" } else { m.target_branch.as_str() };
            let start = if project.is_empty() {
                format!(
                    "No T3 Code project has the repository `{path}`. Clone it in your folder, then get the code of merge request !{iid}:\n\n\
```\ngit clone {url} mr-{iid}\ncd mr-{iid}\ngit fetch origin refs/merge-requests/{iid}/head\ngit checkout -B mr-{iid} FETCH_HEAD\n```\n\n\
If the HTTPS clone asks for a password, use the SSH URL that your other clones of this GitLab use.\n\n",
                    path = m.project_path,
                    url = crate::gitlab::clone_url(&m.web_url),
                )
            } else {
                format!(
                    "You work in a new worktree of \"{project}\" on the branch `{branch}`. It starts on the default branch. \
First get the code of merge request !{iid}:\n\n```\ngit fetch origin refs/merge-requests/{iid}/head\ngit reset --hard FETCH_HEAD\n```\n\n"
                )
            };
            format!(
                "{start}The merge request goes from `{src}` into `{dst}`. Its change: `git fetch origin {dst}`, then `git diff origin/{dst}...HEAD`. \
Push only when the prompt asks you to, with `git push origin HEAD:{src}`.\n"
            )
        }
        Workspace::Ticket => {
            let mut s = String::from("Work in the worktree of the ticket's implementation agent:\n");
            for (label, k) in [("Branch", "branch"), ("Base branch", "base_branch"), ("Repository", "repository"), ("Worktree", "worktree"), ("Merge request", "mr_url")] {
                let v = ctx.get(k);
                if !v.is_empty() {
                    s.push_str(&format!("- {label}: {v}\n"));
                }
            }
            s
        }
    }
}

pub(crate) fn message(st: &Stage, ctx: &Context, earlier: &[(String, String, String, Value)], project: &str, branch: &str) -> String {
    let mut s = prompts::render(&st.prompt, &ctx.vars);
    if !prompts::uses(&st.prompt, "ticket") && !prompts::uses(&st.prompt, "key") {
        s.push_str(&format!("\n\nCard: {} — {} ({})\n", ctx.get("key"), ctx.get("summary"), ctx.get("url")));
    }
    if let Some(m) = &ctx.mr {
        s.push_str(&format!("\n## The merge request\n- !{}: {} ({})\n- Project: {}\n", m.iid, m.title, m.web_url, m.project_path));
        if !m.author.is_empty() {
            s.push_str(&format!("- Author: {}\n", m.author));
        }
        if !m.source_branch.is_empty() {
            s.push_str(&format!("- From `{}` into `{}`\n", m.source_branch, m.target_branch));
        }
        let state = match (m.state.as_str(), m.draft) {
            ("opened", true) => "open, draft".to_string(),
            ("opened", false) => "open".to_string(),
            (x, _) => x.to_string(),
        };
        s.push_str(&format!("- State: {state}{}\n", if m.pipeline_status.is_empty() { String::new() } else { format!(", pipeline {}", m.pipeline_status) }));
    }
    s.push_str("\n## Where you work\n");
    s.push_str(&workspace_text(st, ctx, project, branch));
    if !earlier.is_empty() {
        s.push_str("\n## Earlier stages on this card\n");
        for (name, outcome, summary, fields) in earlier {
            s.push_str(&format!("- {name}{}: {}\n", if outcome.is_empty() { String::new() } else { format!(" ({outcome})") }, summary.trim()));
            if fields.as_object().is_some_and(|o| !o.is_empty()) {
                s.push_str(&format!("  Fields: {}\n", clip(&fields.to_string(), 3000)));
            }
        }
    }
    s.push_str(&prompts::answers_block(&ctx.answers));
    s.push_str("\n## Report\nWhen you finish, give what you did and the result in `summary`, and choose `outcome`:\n");
    for o in &st.outcomes {
        s.push_str(&format!("- `{}`{}\n", o.name, if o.when.is_empty() { String::new() } else { format!(": {}", o.when) }));
    }
    if !st.fields.is_empty() {
        s.push_str("Also fill each field of the output schema. Its description says what goes in it.\n");
    }
    s
}

// ---------------------------------------------------------------- running

/// Where the turn starts, and the project and branch names for the message.
async fn target(sh: &S, st: &Stage, ctx: &Context, title: &str) -> Result<(TurnTarget, String, String, String)> {
    let cfg = sh.config();
    let harness = if st.harness.provider.is_empty() { cfg.agents.implement.clone() } else { st.harness.clone() };
    match st.workspace {
        Workspace::None | Workspace::Ticket => {
            if st.workspace == Workspace::Ticket {
                let Some(r) = ctx.run.as_ref() else { bail!("No implementation agent worked on this ticket yet, so there is no worktree to work in.") };
                if !r.environment_id.is_empty() {
                    bail!("The ticket's agent works on {}. Stages run on this machine only.", r.environment_label);
                }
            }
            let project_id = sh.t3.no_project_id()?;
            let t = TurnTarget::Start { project_id: project_id.clone(), title: title.into(), harness, worktree_base: String::new(), branch: String::new() };
            Ok((t, project_id, String::new(), String::new()))
        }
        Workspace::Repository | Workspace::Branch => {
            let projects = sh.t3.projects()?;
            let p = projects
                .into_iter()
                .find(|p| p.id == st.project_id)
                .ok_or_else(|| anyhow!("The stage has no T3 Code project, or the project is gone. Choose one in Settings → Stages."))?;
            let (base, branch) = if st.workspace == Workspace::Branch {
                let base = sh.t3.branches(&p.root).await?.default;
                let stamp = chrono::Local::now().format("%m%d-%H%M");
                let branch = format!("{}-{}-{stamp}", prompts::branch_name(&cfg.git.branch_prefix, ctx.get("key"), ""), st.id);
                (base, branch)
            } else {
                (String::new(), String::new())
            };
            let t = TurnTarget::Start { project_id: p.id.clone(), title: title.into(), harness, worktree_base: base, branch: branch.clone() };
            Ok((t, p.id, p.title, branch))
        }
        Workspace::MergeRequest => {
            let Some(mr) = ctx.mr.as_ref() else { bail!("The card has no merge request. Choose another \"Works in\" for the stage, or link a merge request first.") };
            // No project has the repository: the agent clones it in T3 Code's "No project".
            let Some(p) = project_for_mr(sh, mr).await else {
                if crate::gitlab::clone_url(&mr.web_url).is_empty() {
                    bail!("No T3 Code project has {} as its remote, and the merge request has no web URL to clone from. Add the repository to T3 Code.", mr.project_path);
                }
                let project_id = sh.t3.no_project_id()?;
                let t = TurnTarget::Start { project_id: project_id.clone(), title: title.into(), harness, worktree_base: String::new(), branch: String::new() };
                return Ok((t, project_id, String::new(), String::new()));
            };
            let base = sh.t3.branches(&p.root).await?.default;
            let stamp = chrono::Local::now().format("%m%d-%H%M");
            let branch = format!("{}-{}-{stamp}", prompts::branch_name(&cfg.git.branch_prefix, &format!("mr-{}", mr.iid), ""), st.id);
            let t = TurnTarget::Start { project_id: p.id.clone(), title: title.into(), harness, worktree_base: base, branch: branch.clone() };
            Ok((t, p.id, p.title, branch))
        }
    }
}

/// The T3 Code project whose `origin` is the merge request's GitLab project.
/// First a remote on the GitLab host; then a remote with the same path on
/// another host name (an SSH host alias). Never another repository: the
/// same MR number there is another merge request.
async fn project_for_mr(sh: &S, mr: &crate::gitlab::MergeRequest) -> Option<crate::t3::Project> {
    let base = sh.gitlab().ok()?.base().to_string();
    let mut alias = None;
    for p in sh.t3.projects().ok()?.into_iter().filter(|p| p.is_git) {
        let Ok(out) = tokio::process::Command::new("git").args(["-C", &p.root, "remote", "get-url", "origin"]).output().await else { continue };
        let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if crate::gitlab::project_path(&url, &base).is_some_and(|x| x.eq_ignore_ascii_case(&mr.project_path)) {
            return Some(p);
        }
        if alias.is_none() && crate::gitlab::remote_path(&url).is_some_and(|x| x.eq_ignore_ascii_case(&mr.project_path)) {
            alias = Some(p);
        }
    }
    alias
}

/// The fields of the output, without `summary` and `outcome`.
fn result_fields(out: &Value) -> Value {
    let mut o = out.as_object().cloned().unwrap_or_default();
    o.remove("summary");
    o.remove("outcome");
    o.remove("remote_thread_link");
    if o.is_empty() { Value::Null } else { Value::Object(o) }
}

fn set_result(sh: &S, id: &str, outcome: &str, result: Value) {
    if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == id) {
        r.outcome = outcome.into();
        r.result = result;
    }
}

/// The stages that run now, as (card key, stage step).
static RUNNING: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

struct Running((String, String));

impl Running {
    fn take(key: &str, action: &str) -> Option<Running> {
        let id = (key.to_string(), action.to_string());
        let mut list = RUNNING.lock().unwrap();
        if list.contains(&id) {
            return None;
        }
        list.push(id.clone());
        Some(Running(id))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.lock().unwrap().retain(|x| *x != self.0);
    }
}

/// Runs the board's stage for the card and waits until it ends; then the
/// outcome moves the card or makes it wait.
pub async fn run(sh: &S, board: &str, key: &str, stage_id: &str, mv: &Moving) {
    let b = sh.board(board);
    let Some(st) = b.stage(stage_id).cloned() else { return };
    let action = format!("{}{}", step::STAGE, st.id);
    // One run of a stage per card at a time. The claim is taken in one step,
    // so two starts at the same moment (two viewers) cannot both run.
    let claim = Running::take(key, &action);
    let id = actions::begin(sh, key, &action, &st.name, "stage", mv);
    let Some(_claim) = claim else {
        actions::finish(sh, &id, "failed", "Skipped: this stage was still running for the card.".into(), String::new());
        return;
    };
    // A new run replaces the stage's older result that waited for the user,
    // and what it waited to send.
    for r in sh.action_runs.lock().unwrap().iter_mut() {
        if r.key == key && r.board == b.id && r.action == action && r.state == "waits" && r.id != id {
            r.state = "ok".into();
            crate::effects::skip_waiting(r);
        }
    }
    let (mut state, detail, link, outcome) = match go(sh, &id, &st, key, mv).await {
        Ok(x) => x,
        Err(e) => ("failed", e.to_string(), String::new(), String::new()),
    };
    // Effects that ask first make the result wait for the user.
    if (state == "ok" || state == "waits") && crate::effects::prepare(sh, &id, &st, &outcome) {
        state = "waits";
    }
    actions::finish(sh, &id, state, detail, link);
    if state == "failed" || state == "input" {
        return;
    }
    // The board was deleted while the agent worked: keep the result, but send
    // nothing and move nothing. `sh.board` gives the first board for an id
    // that is gone, and its lanes and effects are not the ones of this stage.
    if !sh.config().boards.iter().any(|x| x.id == b.id) {
        return;
    }
    crate::effects::launch(sh, &id, &st);
    // Then the outcome's lane, with its steps (which can start the next stage).
    let Some(o) = st.outcome(&outcome).cloned() else { return };
    // "The next lane": from the lane where the card is now.
    let here = engine::ticket_lane(sh, &b.id, key);
    if let Some(to) = b.target(&o.lane, &here)
        && to != here
        && let Err(e) = engine::enter_lane(sh, &b.id, key, &to).await
    {
        crate::debug::error("stage", &format!("{key}: could not move to {to}: {e}"));
    }
}

/// Starts the turn and reads the output: (state, summary, thread link, outcome).
async fn go(sh: &S, log_id: &str, st: &Stage, key: &str, mv: &Moving) -> Result<(&'static str, String, String, String)> {
    if st.prompt.trim().is_empty() {
        bail!("The stage has no prompt. Add one in Settings → Stages.");
    }
    let ctx = actions::context(sh, key, mv).await.map_err(|e| anyhow!("Could not read the card: {e}"))?;
    if let Some(r) = sh.action_runs.lock().unwrap().iter_mut().find(|r| r.id == log_id) {
        r.mr = ctx.mr.clone();
    }
    let title = format!("{key} · {}", st.name);
    let (target, project_id, project, branch) = target(sh, st, &ctx, &title).await?;
    let earlier = earlier(sh, &mv.board, key);
    let msg = message(st, &ctx, &earlier, &project, &branch);
    let schema = schema(st);

    // Show the thread link while the agent works.
    let (sh2, id2, title2) = (sh.clone(), log_id.to_string(), title.clone());
    let started = chrono::Utc::now() - chrono::Duration::seconds(90);
    let finder = tauri::async_runtime::spawn(async move {
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let Ok(list) = sh2.t3.thread_list(&project_id).await else { continue };
            if let Some(t) = list.into_iter().find(|t| {
                t.title == title2 && chrono::DateTime::parse_from_rfc3339(&t.created_at).map(|d| d >= started).unwrap_or(true)
            }) {
                actions::set_link(&sh2, &id2, &t.link);
                return;
            }
        }
    });
    let res = sh.t3.run_turn(&target, &msg, &schema).await;
    finder.abort();
    let res = res?;
    let out = res.output.clone().unwrap_or(Value::Null);
    let link = if res.thread_id.is_empty() { String::new() } else { sh.t3.thread_show(&res.thread_id).await.map(|t| t.link).unwrap_or_default() };
    let summary = out["summary"].as_str().map(str::to_string).unwrap_or_else(|| res.reply.trim().to_string());
    match res.exit_code {
        0 => {
            let outcome = out["outcome"].as_str().unwrap_or_default().to_string();
            set_result(sh, log_id, &outcome, result_fields(&out));
            // An unknown outcome waits for the user, who decides.
            let wait = st.outcome(&outcome).is_none_or(|o| o.wait);
            Ok((if wait { "waits" } else { "ok" }, summary, link, outcome))
        }
        2 => Ok(("input", if summary.is_empty() { "The agent waits for your answer in T3 Code.".into() } else { summary }, link, String::new())),
        _ => Ok(("failed", if res.error.is_empty() { summary } else { res.error }, link, String::new())),
    }
}

/// Runs a stage by hand from the ticket panel, in the background.
pub fn run_by_hand(sh: &S, board: &str, key: &str, stage_id: &str) -> Result<()> {
    let b = sh.board(board);
    let st = b.stage(stage_id).ok_or_else(|| anyhow!("The stage is gone. It may have been deleted in Settings → Stages."))?;
    let action = format!("{}{}", step::STAGE, st.id);
    if sh.action_runs.lock().unwrap().iter().any(|r| r.key == key && r.action == action && r.state == "running") {
        bail!("{} is still running for {key}.", st.name);
    }
    let lane_id = engine::ticket_lane(sh, &b.id, key);
    let name = b.lane(&lane_id).map(|l| l.name.clone()).unwrap_or_default();
    let mv = Moving { board: b.id.clone(), lane: name.clone(), from: name, by_hand: true };
    let (sh, board, key, stage_id) = (sh.clone(), b.id.clone(), key.to_string(), stage_id.to_string());
    tauri::async_runtime::spawn(async move {
        run(&sh, &board, &key, &stage_id, &mv).await;
    });
    Ok(())
}

/// The user handled a stage result that waited for them.
pub fn done(sh: &S, run_id: &str) -> Result<()> {
    {
        let mut log = sh.action_runs.lock().unwrap();
        let r = log.iter_mut().find(|r| r.id == run_id).ok_or_else(|| anyhow!("The result is gone."))?;
        // A result that waits is done. A failure or a question is only dismissed, so the log keeps it.
        match r.state.as_str() {
            "waits" => {
                r.state = "ok".into();
                crate::effects::skip_waiting(r);
            }
            "failed" | "input" => r.cleared = true,
            // A finished result that still shows: its sends (links, or a
            // send that failed). Done hides it and gives up what did not go out.
            "ok" => {
                crate::effects::skip_waiting(r);
                r.cleared = true;
            }
            _ => {}
        }
    }
    actions::save_log(sh);
    sh.emit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Outcome;

    #[test]
    fn one_run_of_a_stage_per_card() {
        let a = Running::take("K-1", "stage:review").expect("the first start runs");
        assert!(Running::take("K-1", "stage:review").is_none(), "a second start at the same time is refused");
        assert!(Running::take("K-2", "stage:review").is_some(), "another card can run it");
        drop(a);
        assert!(Running::take("K-1", "stage:review").is_some());
    }

    fn stage() -> Stage {
        Stage {
            id: "review".into(),
            name: "Review".into(),
            prompt: "Review {{key}}.".into(),
            fields: vec![
                ResultField { name: "risk".into(), kind: FieldKind::Choice, choices: vec!["low".into(), "high".into()], ..Default::default() },
                ResultField {
                    name: "findings".into(),
                    kind: FieldKind::List,
                    help: "Each problem".into(),
                    items: vec![
                        ResultField { name: "file".into(), ..Default::default() },
                        ResultField { name: "line".into(), kind: FieldKind::Number, ..Default::default() },
                    ],
                    ..Default::default()
                },
            ],
            outcomes: vec![
                Outcome { name: "approve".into(), when: "No real problem.".into(), lane: "done".into(), wait: false },
                Outcome { name: "changes".into(), when: "Problems to fix.".into(), lane: String::new(), wait: true },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn schema_has_the_fields_and_outcomes() {
        let s = schema(&stage());
        assert_eq!(s["required"], json!(["summary", "outcome", "risk", "findings"]));
        assert_eq!(s["properties"]["outcome"]["enum"], json!(["approve", "changes"]));
        assert_eq!(s["properties"]["risk"]["enum"], json!(["low", "high"]));
        let item = &s["properties"]["findings"]["items"];
        assert_eq!(item["required"], json!(["file", "line"]));
        assert_eq!(item["properties"]["line"]["type"], "number");
        assert_eq!(item["additionalProperties"], false);
        assert_eq!(s["properties"]["findings"]["description"], "Each problem");
    }

    #[test]
    fn result_drops_summary_and_outcome() {
        let r = result_fields(&json!({ "summary": "x", "outcome": "approve", "risk": "low" }));
        assert_eq!(r, json!({ "risk": "low" }));
        assert!(result_fields(&json!({ "summary": "x", "outcome": "a" })).is_null());
    }

    #[test]
    fn mr_stage_clones_when_no_project_has_the_repository() {
        let st = Stage { workspace: Workspace::MergeRequest, ..stage() };
        let mr = crate::gitlab::MergeRequest {
            iid: 12,
            project_path: "acme/api".into(),
            web_url: "https://git.example.com/acme/api/-/merge_requests/12".into(),
            source_branch: "fix".into(),
            target_branch: "main".into(),
            ..Default::default()
        };
        let ctx = Context { ticket: Default::default(), run: None, mr: Some(mr), vars: vec![], answers: vec![] };
        let clone = workspace_text(&st, &ctx, "", "");
        assert!(clone.contains("git clone https://git.example.com/acme/api.git mr-12"), "{clone}");
        assert!(clone.contains("refs/merge-requests/12/head"));
        assert!(!clone.contains("worktree of"));
        let worktree = workspace_text(&st, &ctx, "API", "factory/mr-12");
        assert!(worktree.contains("new worktree of \"API\" on the branch `factory/mr-12`"), "{worktree}");
        assert!(!worktree.contains("git clone"));
        assert!(worktree.contains("git push origin HEAD:fix"));
    }
}
