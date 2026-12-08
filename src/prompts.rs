//! Messages sent to the agents, and the JSON shapes they must return.

use crate::jira::{Comment, Ticket};
use crate::templates::render as fill;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One QA finding, with what QA gave as proof and the developer's reply.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Finding {
    pub text: String,
    /// blocker | minor
    pub severity: String,
    pub requirement: String,
    pub evidence: String,
    /// The number of the last round's finding that this one repeats; 0 = new.
    pub repeat_of: u32,
    /// The developer's reply in the next round: "fixed", or "won't fix: <reason>".
    pub reply: String,
    /// The user's reason when they dismissed the finding. Empty: not dismissed.
    /// A dismissed finding does not go back, and QA must not report it again.
    pub dismissed: String,
}

impl Finding {
    /// A finding from a QA output item. Older outputs give a plain string.
    pub fn from_json(v: &Value) -> Option<Self> {
        if let Some(text) = v.as_str() {
            let text = text.trim();
            return (!text.is_empty()).then(|| Finding { text: text.into(), severity: "blocker".into(), ..Default::default() });
        }
        let f = |k: &str| v[k].as_str().unwrap_or_default().trim().to_string();
        let text = f("text");
        if text.is_empty() {
            return None;
        }
        let severity = if f("severity") == "minor" { "minor" } else { "blocker" };
        Some(Finding {
            text,
            severity: severity.into(),
            requirement: f("requirement"),
            evidence: f("evidence"),
            repeat_of: v["repeat_of"].as_u64().unwrap_or(0) as u32,
            ..Default::default()
        })
    }

    pub fn is_blocker(&self) -> bool {
        self.severity != "minor"
    }
}

/// A finding as the templates see it.
fn finding_json(f: &Finding) -> Value {
    json!({
        "text": f.text,
        "severity": f.severity,
        "requirement": f.requirement,
        "evidence": f.evidence,
        "repeat_of": f.repeat_of,
        "reply": f.reply,
        "dismissed": f.dismissed.trim_end_matches('.'),
    })
}

fn findings_json(list: &[Finding]) -> Vec<Value> {
    list.iter().map(finding_json).collect()
}

/// The findings as a numbered list with their proof, for an agent.
#[cfg(test)]
fn numbered(findings: &[Finding], with_reply: bool) -> String {
    fill("findings-list", json!({ "items": findings_json(findings), "with_reply": with_reply }))
}


/// A JSON schema object with these properties, in this order. All of them
/// are required, and the agent can give no other property.
pub fn object(props: &[(&str, Value)]) -> Value {
    let required: Vec<&str> = props.iter().map(|(k, _)| *k).collect();
    let props: serde_json::Map<String, Value> = props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

/// A JSON schema string with this description.
pub fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

pub fn implement_schema() -> Value {
    let reply = object(&[
        ("finding", json!({ "type": "integer", "description": "The finding's number." })),
        ("status", json!({ "type": "string", "enum": ["fixed", "wont_fix"] })),
        ("reason", text("For wont_fix: why, in one sentence. For fixed: empty or the commit.")),
    ]);
    object(&[
        (
            "result",
            json!({
                "type": "string",
                "enum": ["done", "no_change", "needs_input"],
                "description": "done: the ticket is implemented and committed. no_change: the code already does what the ticket asks, so you committed nothing. needs_input: you cannot continue without an answer from the user."
            }),
        ),
        ("summary", text("What you changed and how you tested it, in 1 to 6 short sentences.")),
        ("question", text("When result is needs_input: one clear question for the user. Otherwise an empty string.")),
        ("repository", text("Absolute path of the main checkout of the repository you changed. Empty if you did not choose one yet.")),
        ("worktree", text("Absolute path of the git worktree where you made the change. Empty if none yet.")),
        ("branch", text("The branch that has your commits. Empty if none yet.")),
        ("base_branch", text("The branch or ref you started from, for example main or origin/main. Empty if none yet.")),
        (
            "replies",
            json!({ "type": "array", "description": "When you got QA findings: one reply for each finding, by its number. Empty otherwise.", "items": reply }),
        ),
    ])
}

pub fn qa_schema() -> Value {
    let finding = object(&[
        ("text", text("The problem and what to change, in one concrete sentence.")),
        ("severity", json!({ "type": "string", "enum": ["blocker", "minor"], "description": "See the rules for blockers in the message." })),
        ("requirement", text("The ticket requirement or acceptance criterion that is not met, quoted or named. \"regression\" for a bug the change causes, \"tests\" for failing tests. Empty for most minor findings.")),
        ("evidence", text("How you know: the command and its output, the steps and what happened, or file:line.")),
        ("repeat_of", json!({ "type": "integer", "description": "From round 2: the number of the last round's finding that this one repeats. 0 for a new finding." })),
    ]);
    object(&[
        (
            "verdict",
            json!({
                "type": "string",
                "enum": ["pass", "fail"],
                "description": "fail when there is at least one blocker; else pass. Minor findings do not fail the ticket."
            }),
        ),
        ("summary", text("What you checked and the result, in 1 to 5 short sentences.")),
        ("reviewed_commit", text("The full SHA of the branch head that you reviewed.")),
        ("findings", json!({ "type": "array", "description": "Each problem you found. Empty when there are none.", "items": finding })),
    ])
}

/// What the finding reviewer returns: a decision for each QA blocker.
pub fn review_schema() -> Value {
    let decision = object(&[
        ("finding", json!({ "type": "integer", "description": "The finding's number." })),
        ("decision", json!({ "type": "string", "enum": ["send", "note", "drop"] })),
        ("reason", text("One short sentence.")),
    ]);
    object(&[("decisions", json!({ "type": "array", "items": decision }))])
}

/// The developer's output plus where the work runs, for a coordinator that
/// works through a linked T3 Code environment.
pub fn remote_schema(base: Value) -> Value {
    let mut v = base;
    let mr = object(&[
        ("url", json!({ "type": "string" })),
        ("repository", text("The project path, for example group/app.")),
        ("number", json!({ "type": "integer" })),
        ("state", text("open, merged or closed. Empty if not known.")),
    ]);
    let extra = [
        ("remote_project_id", text("The T3 project id in the linked environment. Empty if not known yet.")),
        ("remote_thread_id", text("The id of the agent thread in the linked environment. Empty if none yet.")),
        ("remote_thread_link", text("The `link` of that thread. Empty if none yet.")),
        (
            "remote_merge_requests",
            json!({ "type": "array", "description": "The `pullRequests` of that thread, from `t3_thread_read`. Empty if none.", "items": mr }),
        ),
    ];
    for (k, schema) in extra {
        v["properties"][k] = schema;
        v["required"].as_array_mut().expect("schema has required").push(json!(k));
    }
    v
}

pub fn push_schema() -> Value {
    object(&[
        ("result", json!({ "type": "string", "enum": ["pushed", "failed"] })),
        ("remote_url", text("Output of `git remote get-url origin` in the repository.")),
        ("branch", text("The branch you pushed.")),
        ("detail", text("For failed: the error, in one or two sentences. Otherwise empty.")),
    ])
}

/// What a scout agent returns about the harnesses of a linked environment.
pub fn harnesses_schema() -> Value {
    let list = |items: Value| json!({ "type": "array", "items": items });
    let value = object(&[
        ("id", text("The value.")),
        ("label", text("The value to show, in Title Case.")),
        ("is_default", json!({ "type": "boolean" })),
    ]);
    let option = object(&[
        ("id", text("The option id, as `modelSelection.options[].id` takes it.")),
        ("label", text("The option name to show, for example Effort. The id when there is none.")),
        ("values", list(value)),
    ]);
    let model = object(&[
        ("slug", text("The model id, as `modelSelection.model` takes it.")),
        ("name", text("The model name to show. The slug when there is none.")),
        ("options", list(option)),
    ]);
    let provider = object(&[
        ("instance_id", text("The provider instance id, as `modelSelection.instanceId` takes it.")),
        ("display_name", text("The name to show. The instance id when there is none.")),
        ("driver", text("The provider kind, for example codex or claudeAgent. The instance id when not shown.")),
        ("enabled", json!({ "type": "boolean", "description": "false when the instance is disabled or cannot run." })),
        ("default_model", text("The default model slug of this instance. The first model when not shown.")),
        ("models", list(model)),
    ]);
    object(&[("providers", list(provider)), ("error", text("Empty when it worked. Otherwise the error, in one or two sentences."))])
}

/// Asks a local agent to read the harnesses of a linked environment. The
/// T3 CLI cannot list them; T3's `orchestrator_capabilities` tool can.
pub fn harnesses_scout(env_id: &str, env_label: &str) -> String {
    fill("harnesses-scout", json!({ "env_id": env_id, "env_label": env_label }))
}

/// Where a coordinator sends the work, and with which agent.
pub struct Remote<'a> {
    pub env_id: &'a str,
    pub env_label: &'a str,
    pub key: &'a str,
    /// Title of the thread there.
    pub title: &'a str,
    pub harness: &'a crate::config::Harness,
}

fn model_selection_json(h: &crate::config::Harness) -> String {
    let opts: Vec<Value> = h
        .options
        .iter()
        .filter(|o| !o.value.is_empty())
        .map(|o| json!({ "id": o.id, "value": o.value }))
        .collect();
    let mut v = json!({ "instanceId": h.provider.trim(), "options": opts });
    if !h.model.trim().is_empty() {
        v["model"] = json!(h.model.trim());
    }
    v.to_string()
}

/// The agent that a coordinator starts in a linked environment.
#[derive(Clone, Copy)]
enum Coordinated {
    Developer,
    Qa,
    Action,
}

/// The first message for a coordinator: the agent works in a linked environment.
/// `extra`: the values of this kind (project, branches).
fn coordinator_message(r: &Remote, kind: Coordinated, extra: Value, schema: &Value, message: &str) -> String {
    let h = r.harness;
    let mut ctx = json!({
        "kind": match kind { Coordinated::Developer => "developer", Coordinated::Qa => "qa", Coordinated::Action => "action" },
        "key": r.key,
        "env_id": r.env_id,
        "env_label": r.env_label,
        "title": r.title,
        "harness": {
            "provider": h.provider.trim(),
            "model": h.model.trim(),
            "selection": if h.provider.trim().is_empty() { String::new() } else { model_selection_json(h) },
        },
        "schema": serde_json::to_string_pretty(schema).unwrap_or_default(),
        "message": message.trim(),
    });
    if let (Some(c), Value::Object(e)) = (ctx.as_object_mut(), extra) {
        c.extend(e);
    }
    fill("coordinator", ctx)
}

/// First message for a coordinator that runs the developer agent in a linked environment.
pub fn remote_implement(
    r: &Remote,
    project_key: &str,
    project_name: &str,
    branch: &str,
    message: &str,
) -> String {
    let extra = json!({ "project_key": project_key, "project_name": project_name, "branch": branch });
    coordinator_message(r, Coordinated::Developer, extra, &implement_schema(), message)
}

/// First message for a coordinator that runs the QA agent in a linked environment.
pub fn remote_qa(
    r: &Remote,
    project_id: &str,
    impl_branch: &str,
    qa_branch: &str,
    message: &str,
) -> String {
    let extra = json!({ "project_id": project_id, "impl_branch": impl_branch, "qa_branch": qa_branch });
    coordinator_message(r, Coordinated::Qa, extra, &qa_schema(), message)
}

/// What an agent of a custom action returns.
pub fn action_schema(readiness: bool) -> Value {
    let summary = ("summary", text("What you did and the result, in 1 to 6 short sentences."));
    if !readiness {
        return object(&[summary]);
    }
    object(&[
        summary,
        ("ready", json!({ "type": "boolean", "description": "True when a developer agent can implement the ticket now. False when the code already does what the ticket asks." })),
        ("already_done", json!({ "type": "boolean", "description": "True when the code on the default branch already does what the ticket asks (for example, another commit fixed the bug), so no code change is needed. Then `ready` is false and `missing` is empty." })),
        (
            "missing",
            json!({
                "type": "array",
                "items": { "type": "string" },
                "description": "When not ready: each question or piece of information that the reporter must give, one short item each. Empty when ready."
            }),
        ),
    ])
}

/// The user's answers to the questions of an earlier readiness check.
pub fn answers_block(answers: &[(String, String)]) -> String {
    let max = crate::defaults::limits().answer_chars;
    let list: Vec<Value> = answers
        .iter()
        .map(|(q, a)| json!({ "question": q, "answer": truncate(a.trim(), max).replace('\n', "\n  ") }))
        .collect();
    fill("answers", json!({ "answers": list }))
}

/// The results of earlier agent actions (for example a triage), for the
/// implementation prompt: (action name, date, result).
pub fn earlier_findings(list: &[(String, String, String)]) -> String {
    let max = crate::defaults::limits().earlier_finding_chars;
    let items: Vec<Value> = list
        .iter()
        .map(|(name, date, detail)| json!({ "name": name, "date": date, "detail": truncate(detail.trim(), max) }))
        .collect();
    fill("earlier-findings", json!({ "items": items }))
}

/// First message for a coordinator that runs a custom action's agent in a linked environment.
pub fn remote_action(r: &Remote, project_id: &str, message: &str, schema: &Value) -> String {
    coordinator_message(r, Coordinated::Action, json!({ "project_id": project_id }), schema, message)
}

/// Asks the implementation agent to push its branch so the app can open the MR.
/// `qa`: Some(true) after a QA pass, Some(false) before QA (a draft), None on a board with no QA step.
pub fn push_message(key: &str, branch: &str, repo: &str, remote: bool, qa: Option<bool>) -> String {
    // Before QA (a draft merge request), the default does not say that QA
    // passed: the agent copies it into its next summary, and QA reads that summary.
    fill(
        "push",
        json!({
            "key": key,
            "branch": branch,
            "repository": repo,
            "remote": remote,
            "qa": match qa { Some(true) => "passed", Some(false) => "draft", None => "" },
            "schema": serde_json::to_string_pretty(&push_schema()).unwrap_or_default(),
        }),
    )
}

/// The parts of a message, with one blank line between them. Empty parts are left out.
pub fn join(parts: &[String]) -> String {
    let parts: Vec<&str> = parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    format!("{}\n", parts.join("\n\n"))
}

/// The newest comments as the templates see them: author, date (day) and body on one line.
fn comments_json(comments: &[Comment]) -> Vec<Value> {
    let max = crate::defaults::limits().comment_chars;
    comments
        .iter()
        .map(|c| {
            json!({
                "author": c.author,
                "date": c.created.get(..10).unwrap_or(&c.created),
                "body": truncate(&c.body.replace('\n', " "), max),
            })
        })
        .collect()
}

fn ticket_block(t: &Ticket, comments: &[Comment]) -> String {
    fill(
        "ticket",
        json!({
            "key": t.key,
            "summary": t.summary,
            "url": t.url,
            "local": t.local,
            "type": t.issue_type,
            "priority": t.priority,
            "project": t.project_name,
            "description": truncate(t.description.trim(), crate::defaults::limits().description_chars),
            "comments": comments_json(comments),
        }),
    )
}

// ---------------------------------------------------------------- templates
//
// The user can change the instructions in Settings → Prompts. A template is
// plain text with `{{name}}` placeholders. The parts the workflow needs
// (branch, worktree, commits, report) are not in the template: the app adds
// them after it, so a changed template cannot break the workflow.

/// Default template for the implementation agent's first message.
pub const DEFAULT_IMPLEMENT: &str = "\
Implement this ticket.

{{ticket}}

## How to work
- Read the related code first. Then make the smallest complete change that does what the ticket asks.
- Add or update tests for the change. Run the tests and linters that cover it.
- If the ticket is not clear and you cannot make a safe choice, stop and ask one clear question.
- When you finish, a separate QA agent checks your branch against this ticket.
";

/// Default template for the QA agent's message.
pub const DEFAULT_QA: &str = "\
You are the QA reviewer for a ticket. Another agent implemented it.

{{ticket}}

## The implementation
{{implementation}}

{{previous_findings}}

## What to check
1. Every requirement and acceptance criterion in the ticket is met.
2. The tests pass. Run them. Add a quick check of your own where the tests do not cover the ticket.
3. There are no bugs, regressions, missing tests, or uncommitted changes.
";

/// A placeholder that a template can use. `qa_only`: only the QA template has a value for it.
pub struct Placeholder {
    pub name: &'static str,
    pub help: &'static str,
    pub qa_only: bool,
}

pub const PLACEHOLDERS: &[Placeholder] = &[
    Placeholder { name: "ticket", help: "The whole ticket: key, title, link, type, priority, project, description and the 5 newest comments.", qa_only: false },
    Placeholder { name: "key", help: "The ticket key, for example PAY-123.", qa_only: false },
    Placeholder { name: "summary", help: "The ticket title.", qa_only: false },
    Placeholder { name: "url", help: "The link to the ticket in Jira.", qa_only: false },
    Placeholder { name: "type", help: "The issue type, for example Bug.", qa_only: false },
    Placeholder { name: "priority", help: "The priority.", qa_only: false },
    Placeholder { name: "project", help: "The Jira project name.", qa_only: false },
    Placeholder { name: "labels", help: "The labels, separated by commas.", qa_only: false },
    Placeholder { name: "components", help: "The components, separated by commas.", qa_only: false },
    Placeholder { name: "description", help: "The description only.", qa_only: false },
    Placeholder { name: "comments", help: "The 5 newest comments, one per line.", qa_only: false },
    Placeholder { name: "implementation", help: "Where the change is and how to see it: branch, base, worktree commands and the developer's summary.", qa_only: true },
    Placeholder { name: "previous_findings", help: "From round 2: the findings of the last QA round. Empty in round 1.", qa_only: true },
    Placeholder { name: "round", help: "The QA round number.", qa_only: true },
    Placeholder { name: "branch", help: "The branch with the developer's commits.", qa_only: true },
    Placeholder { name: "base_branch", help: "The branch the work started from.", qa_only: true },
    Placeholder { name: "developer_summary", help: "The developer agent's summary of its work.", qa_only: true },
];

/// True when the template uses `{{name}}` (spaces inside the braces are allowed).
pub fn uses(template: &str, name: &str) -> bool {
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else { break };
        if after[..j].trim() == name {
            return true;
        }
        rest = &after[j + 2..];
    }
    false
}

/// Puts the values in place of the `{{name}}` placeholders. An unknown
/// placeholder stays as it is. More than one blank line in a row becomes one,
/// so an empty value leaves no gap.
pub fn render(template: &str, vars: &[(&str, String)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let name = after[..j].trim();
        match vars.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => out.push_str(v.trim_end()),
            None => out.push_str(&rest[i..i + 2 + j + 2]),
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    let mut clean = String::new();
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        clean.push_str(line.trim_end());
        clean.push('\n');
    }
    clean.trim().to_string() + "\n"
}

fn pick(template: &str, default: &'static str) -> String {
    if template.trim().is_empty() { default.to_string() } else { template.to_string() }
}

pub(crate) fn ticket_vars(t: &Ticket, comments: &[Comment]) -> Vec<(&'static str, String)> {
    let comment_lines = comments_json(comments)
        .iter()
        .map(|c| format!("- {} ({}): {}", c["author"].as_str().unwrap_or_default(), c["date"].as_str().unwrap_or_default(), c["body"].as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n");
    vec![
        ("ticket", ticket_block(t, comments)),
        ("key", t.key.clone()),
        ("summary", t.summary.clone()),
        ("url", t.url.clone()),
        ("type", t.issue_type.clone()),
        ("priority", t.priority.clone()),
        ("project", t.project_name.clone()),
        ("labels", t.labels.join(", ")),
        ("components", t.components.join(", ")),
        ("description", truncate(t.description.trim(), crate::defaults::limits().description_chars)),
        ("comments", if comment_lines.is_empty() { "(No comments.)".into() } else { comment_lines }),
    ]
}

/// The editable part of the first message: what to do (from the template).
/// The app adds the branch and report rules when it starts the agent.
/// Without `{{ticket}}` or `{{description}}`, the ticket goes at the end, because the agent needs it.
pub fn implement_brief(t: &Ticket, comments: &[Comment], template: &str) -> String {
    let tpl = pick(template, DEFAULT_IMPLEMENT);
    let mut s = render(&tpl, &ticket_vars(t, comments));
    if !uses(&tpl, "ticket") && !uses(&tpl, "description") {
        s.push('\n');
        s.push_str(&ticket_block(t, comments));
    }
    s
}

/// Rules when the user chose the T3 project: T3 already made the worktree.
pub fn workflow_in_project(key: &str, branch: &str, attribution: bool) -> String {
    fill("implement-in-project", json!({ "key": key, "branch": branch, "attribution": attribution }))
}

/// Rules when the agent must find the repository itself.
pub fn workflow_find_repo(
    key: &str,
    project_key: &str,
    project_name: &str,
    branch: &str,
    attribution: bool,
) -> String {
    fill(
        "implement-find-repo",
        json!({ "key": key, "branch": branch, "attribution": attribution, "project_key": project_key, "project_name": project_name }),
    )
}

pub struct QaContext<'a> {
    pub ticket: &'a Ticket,
    pub comments: &'a [Comment],
    pub impl_branch: &'a str,
    pub base_branch: &'a str,
    pub impl_worktree: &'a str,
    pub impl_summary: &'a str,
    pub round: u32,
    pub previous_findings: &'a [Finding],
    /// The commit the last QA round reviewed. Empty in round 1 or when unknown.
    pub last_reviewed: &'a str,
    /// Main checkout of the repository. Set when the QA agent must make its own worktree.
    pub own_worktree_from: &'a str,
}

/// Where the QA agent finds the change: the `{{implementation}}` value.
fn implementation_block(c: &QaContext) -> String {
    fill(
        "qa-implementation",
        json!({
            "branch": c.impl_branch,
            "base_branch": c.base_branch,
            "repository": c.own_worktree_from,
            "worktree": c.impl_worktree,
            "developer_summary": c.impl_summary.trim(),
        }),
    )
}

/// The `{{previous_findings}}` value: empty in round 1. From round 2 it
/// narrows the review to the last findings and the new commits, so QA does
/// not start a full review again and find new things every round.
fn previous_findings_block(c: &QaContext) -> String {
    fill(
        "qa-previous-findings",
        json!({ "round": c.round, "findings": findings_json(c.previous_findings), "last_reviewed": c.last_reviewed }),
    )
}

/// The rules the workflow needs. The app adds them after the QA template.
pub fn qa_report() -> String {
    fill("qa-report", json!({}))
}

/// The QA message: the template, then the fixed report rules. The parts the
/// QA agent cannot work without (the ticket, where the change is, the last
/// findings) go at the end when the template leaves them out.
pub fn qa_prompt(c: &QaContext, template: &str) -> String {
    let tpl = pick(template, DEFAULT_QA);
    let implementation = implementation_block(c);
    let previous = previous_findings_block(c);
    let mut vars = ticket_vars(c.ticket, c.comments);
    vars.extend([
        ("implementation", implementation.clone()),
        ("previous_findings", previous.clone()),
        ("round", c.round.to_string()),
        ("branch", c.impl_branch.to_string()),
        ("base_branch", c.base_branch.to_string()),
        ("developer_summary", c.impl_summary.trim().to_string()),
    ]);
    let mut s = render(&tpl, &vars);
    if !uses(&tpl, "ticket") && !uses(&tpl, "description") {
        s.push('\n');
        s.push_str(&ticket_block(c.ticket, c.comments));
    }
    if !uses(&tpl, "implementation") {
        s.push_str("\n## The implementation\n");
        s.push_str(&implementation);
    }
    if !previous.is_empty() && !uses(&tpl, "previous_findings") {
        s.push('\n');
        s.push_str(&previous);
    }
    s.push('\n');
    s.push_str(&qa_report());
    s
}

pub fn findings_message(
    key: &str,
    round: u32,
    branch: &str,
    findings: &[Finding],
    summary: &str,
    push: bool,
) -> String {
    fill(
        "findings",
        json!({ "key": key, "round": round, "branch": branch, "findings": findings_json(findings), "summary": summary.trim(), "push": push }),
    )
}

/// Asks the developer agent to fix a failed merge request pipeline.
pub fn fix_pipeline_message(key: &str, mr: &crate::gitlab::MergeRequest, branch: &str, jobs: &[crate::gitlab::FailedJob]) -> String {
    let jobs: Vec<Value> = jobs
        .iter()
        .map(|j| json!({ "name": j.name, "stage": j.stage, "url": j.web_url, "log": j.log.trim() }))
        .collect();
    fill(
        "fix-pipeline",
        json!({
            "key": key,
            "iid": mr.iid,
            "url": if mr.pipeline_url.is_empty() { &mr.web_url } else { &mr.pipeline_url },
            "branch": branch,
            "jobs": jobs,
        }),
    )
}

/// Asks the developer agent to fix the merge conflicts of its merge request.
pub fn fix_conflicts_message(key: &str, mr: &crate::gitlab::MergeRequest, branch: &str) -> String {
    fill(
        "fix-conflicts",
        json!({ "key": key, "iid": mr.iid, "url": mr.web_url, "branch": branch, "target": mr.target_branch }),
    )
}

/// The message for the finding reviewer: a cheap check of each QA blocker
/// against the ticket before it goes back to the developer.
pub fn review_message(t: &Ticket, round: u32, qa_summary: &str, findings: &[Finding], previous: &[Finding]) -> String {
    fill(
        "finding-review",
        json!({
            "ticket": ticket_block(t, &[]),
            "round": round,
            "qa_summary": qa_summary.trim(),
            "findings": findings_json(findings),
            "previous": findings_json(previous),
            "has_replies": previous.iter().any(|f| !f.reply.is_empty()),
        }),
    )
}

/// What the stand-in agent knows: the ticket, the question, and where the
/// work is. It answers only when it is sure.
pub fn standin_message(t: &Ticket, asker: &str, question: &str, worktree: &str, branch: &str, summary: &str) -> String {
    fill(
        "standin",
        json!({
            "ticket": ticket_block(t, &[]),
            "asker": asker,
            "question": question.trim(),
            "worktree": worktree.trim(),
            "branch": branch.trim(),
            "summary": summary.trim(),
        }),
    )
}

pub fn standin_schema() -> Value {
    object(&[
        ("sure", json!({ "type": "boolean", "description": "True only when the ticket or the code gives the answer." })),
        ("answer", text("The answer for the agent, in 1 to 4 sentences, with where you found it. Empty when not sure.")),
        ("reason", text("One sentence: why you are sure, or why the user must decide.")),
    ])
}

pub fn answer_message(text: &str) -> String {
    fill("answer", json!({ "text": text.trim() }))
}

/// A comment (Jira, or on a local task) the user sends to the implementation agent as more work.
pub fn comment_message(key: &str, author: &str, text: &str) -> String {
    let quoted = text.trim().lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n");
    fill("comment", json!({ "key": key, "author": author, "text": text.trim(), "quoted": quoted }))
}

pub fn recovery_message(key: &str, qa: bool, remote: bool) -> String {
    fill("recovery", json!({ "key": key, "qa": qa, "remote": remote }))
}

pub fn pr_message(key: &str) -> String {
    fill("pull-request", json!({ "key": key }))
}

/// The Jira comment when QA passes. Empty: the user's template posts no comment.
pub fn jira_pass_comment(
    credit: bool,
    round: u32,
    branch: &str,
    qa_summary: &str,
    impl_link: &str,
    qa_link: &str,
) -> String {
    fill(
        "jira-pass",
        json!({ "credit": credit, "round": round, "branch": branch, "qa_summary": qa_summary.trim(), "impl_link": impl_link, "qa_link": qa_link }),
    )
    .trim_end()
    .to_string()
}

/// The Jira comment when the user marks a ticket done in Prompt Factory.
pub fn jira_done_comment(credit: bool, round: u32, branch: &str, notes: &[String], impl_link: &str) -> String {
    fill("jira-done", json!({ "credit": credit, "round": round, "branch": branch, "notes": notes, "impl_link": impl_link }))
        .trim_end()
        .to_string()
}

/// The Jira comment when the user marks a ticket done that needed no code change.
pub fn jira_no_change_comment(credit: bool, summary: &str, impl_link: &str) -> String {
    fill("jira-no-change", json!({ "credit": credit, "summary": summary.trim(), "impl_link": impl_link }))
        .trim_end()
        .to_string()
}

/// A branch prefix that git accepts. Characters git does not allow become
/// `-`. A prefix that ends in a letter or digit gets a `/`, so `jdoe` gives
/// `jdoe/pay-12-…`.
pub fn clean_prefix(prefix: &str) -> String {
    let mut p = String::new();
    for ch in prefix.trim().chars() {
        let c = if ch.is_ascii_alphanumeric() || "-_./".contains(ch) { ch } else { '-' };
        if (c == '/' && p.ends_with('/')) || (c == '.' && p.ends_with('.')) {
            continue;
        }
        p.push(c);
    }
    let mut p = p.trim_start_matches(['/', '.', '-']).replace("/.", "/");
    if p.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        p.push('/');
    }
    p
}

pub fn branch_name(prefix: &str, key: &str, summary: &str) -> String {
    let mut slug = String::new();
    for ch in summary.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let key = key.to_lowercase();
    let prefix = clean_prefix(prefix);
    if slug.is_empty() {
        format!("{prefix}{key}")
    } else {
        format!("{prefix}{key}-{slug}")
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}\n…(cut)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissed_findings_tell_qa_not_to_report_them() {
        let list = [
            Finding { text: "Fix the parser.".into(), reply: "fixed".into(), ..Default::default() },
            Finding { text: "Index the contract.".into(), reply: "won't fix: no contract".into(), dismissed: "Out of scope.".into(), ..Default::default() },
        ];
        let s = numbered(&list, true);
        assert!(s.contains("1. Fix the parser.\n   Developer: fixed"));
        assert!(s.contains("2. Index the contract.\n   The user dismissed this finding: Out of scope. Do not report it again."));
        assert!(!s.contains("no contract"));
        // The developer sees only the findings that go back.
        assert!(!numbered(&list[..1], false).contains("Developer"));
    }

    #[test]
    fn comment_is_quoted() {
        let m = comment_message("PAY-1", "Sam Lee", "Use a 2s delay.\nNot 5s.");
        assert!(m.starts_with("New comment on PAY-1, from Sam Lee:\n\n> Use a 2s delay.\n> Not 5s.\n\n"));
        assert!(m.trim_end().ends_with("required output.)"));
    }

    #[test]
    fn remote_prompts() {
        let h = crate::config::Harness {
            provider: "claudeAgent".into(),
            model: "claude-opus-5-5".into(),
            options: vec![crate::config::HarnessOption { id: "effort".into(), value: "high".into() }],
        };
        let r = Remote { env_id: "env-1", env_label: "work-box", key: "PAY-1", title: "PAY-1 · Fix", harness: &h };
        let p = remote_implement(&r, "PAY", "Payments", "handoff/pay-1-fix", "Implement this.");
        if std::env::var("SHOW_PROMPT").is_ok() {
            println!("{p}");
        }
        assert!(p.contains(r#"`environmentId`: "env-1""#));
        assert!(p.contains(r#"{"instanceId":"claudeAgent","model":"claude-opus-5-5","options":[{"id":"effort","value":"high"}]}"#));
        assert!(p.contains(r#""branch": "handoff/pay-1-fix""#));
        assert!(p.contains("-----\nImplement this.\n-----"));
        let q = remote_qa(&r, "proj-9", "handoff/pay-1-fix", "handoff/pay-1-fix-qa1", "Check it.");
        assert!(q.contains(r#""baseRef": "handoff/pay-1-fix""#) && q.contains("proj-9"));
        let s = remote_schema(implement_schema());
        assert_eq!(s["required"].as_array().unwrap().len(), 12);
        assert!(p.contains("`remote_merge_requests`"));

        // No harness: the machine's default, so no modelSelection.
        let d = crate::config::Harness::default();
        let p = remote_implement(&Remote { harness: &d, ..r }, "PAY", "Payments", "b", "m");
        assert!(p.contains("leave `modelSelection` out") && !p.contains("instanceId"));
        // A typed harness without a model.
        let t = crate::config::Harness { provider: "cursor".into(), ..Default::default() };
        let p = remote_implement(&Remote { harness: &t, ..r }, "PAY", "Payments", "b", "m");
        assert!(p.contains(r#"{"instanceId":"cursor","options":[]}"#) && p.contains("default model"));
        assert!(harnesses_scout("env-1", "work-box").contains(r#"`environmentId: "env-1"`"#));
    }

    #[test]
    fn local_task_has_no_jira_link_and_no_project_to_match() {
        let t = Ticket { key: "PF-2".into(), summary: "Add a switch".into(), local: true, project_key: "PF".into(), project_name: "Prompt Factory".into(), ..ticket() };
        let d = implement_brief(&t, &[], "");
        assert!(d.contains("Task: PF-2 - Add a switch\nA local task"));
        assert!(!d.contains("Link:") && !d.contains("Project: Prompt Factory"));
        let w = workflow_find_repo("PF-2", "", "", "factory/pf-2", false);
        assert!(w.contains("2. Match them against the words in the ticket"));
        assert!(workflow_find_repo("PAY-7", "PAY", "Payments", "b", false).contains("the Jira project (PAY, \"Payments\"), the words"));
    }

    fn ticket() -> Ticket {
        Ticket {
            key: "PAY-7".into(),
            summary: "Retry webhooks".into(),
            status: "To Do".into(),
            status_category: "new".into(),
            issue_type: "Story".into(),
            priority: "High".into(),
            project_key: "PAY".into(),
            project_name: "Payments".into(),
            labels: vec!["backend".into(), "payments".into()],
            components: vec![],
            reporter: String::new(),
            created: String::new(),
            updated: String::new(),
            url: "https://acme.atlassian.net/browse/PAY-7".into(),
            description: "Retry 3 times.".into(),
            ..Default::default()
        }
    }

    #[test]
    fn readiness_adds_a_verdict_to_the_schema() {
        let plain = action_schema(false);
        assert_eq!(plain["required"], json!(["summary"]));
        assert!(plain["properties"].get("ready").is_none());
        let gate = action_schema(true);
        assert_eq!(gate["required"], json!(["summary", "ready", "already_done", "missing"]));
        assert!(crate::templates::render("readiness", json!({})).contains("`already_done`"));
        assert_eq!(gate["properties"]["missing"]["type"], "array");
        // The coordinator copies every field, so the remote schema keeps them.
        let remote = remote_schema(action_schema(true));
        assert!(remote["required"].as_array().unwrap().contains(&json!("ready")));
        assert_eq!(earlier_findings(&[]), "");
        assert_eq!(answers_block(&[]), "");
        let a = answers_block(&[("Which jobs?".into(), "The two in ops/cron.\nNot the backup.".into())]);
        assert!(a.contains("## Answers from the user") && a.contains("- Question: Which jobs?\n  Answer: The two in ops/cron.\n  Not the backup."));
        let e = earlier_findings(&[("Triage".into(), "2026-12-05".into(), "Root cause: x.".into())]);
        assert!(e.contains("## Earlier findings") && e.contains("### Triage (2026-12-05)") && e.contains("Root cause: x."));
    }

    #[test]
    fn templates_render() {
        assert!(uses("a {{ ticket }} b", "ticket") && !uses("{{tickets}}", "ticket"));
        let v = [("key", "PAY-7".to_string()), ("empty", String::new())];
        assert_eq!(render("Do {{key}} {{other}}.\n\n\n{{empty}}\n\nEnd", &v), "Do PAY-7 {{other}}.\n\nEnd\n");
        assert_eq!(render("open {{key", &v), "open {{key\n");

        let t = ticket();
        // Default template: the same text as before templates.
        let d = implement_brief(&t, &[], "");
        assert!(d.starts_with("Implement this ticket.\n\nJira ticket: PAY-7 - Retry webhooks\n"));
        assert!(d.contains("## How to work\n- Read the related code first."));
        // A custom template without the ticket: the ticket goes at the end.
        let c = implement_brief(&t, &[], "Fix {{key}} ({{labels}}). Use TDD.");
        assert!(c.starts_with("Fix PAY-7 (backend, payments). Use TDD.\n\nJira ticket: PAY-7"));
        // With {{description}} the user chose the ticket parts: nothing is added.
        let c = implement_brief(&t, &[], "{{summary}}: {{description}}");
        assert_eq!(c, "Retry webhooks: Retry 3 times.\n");
        // The fixed rules are not in the template any more.
        let w = workflow_find_repo("PAY-7", "PAY", "Payments", "b", false);
        assert!(w.contains("## Branch, commits and report") && w.contains("Co-Authored-By") && !w.contains("\n\n\n"));
        let w = workflow_in_project("PAY-7", "b", true);
        assert!(w.contains("Start the commit message with \"PAY-7: \"") && !w.contains("Co-Authored-By"));
    }

    #[test]
    fn qa_template_keeps_what_qa_needs() {
        let t = ticket();
        let findings = vec![Finding { text: "The retry count is 5.".into(), severity: "blocker".into(), reply: "won't fix: the ticket asks for 5".into(), ..Default::default() }];
        let ctx = QaContext {
            ticket: &t,
            comments: &[],
            impl_branch: "handoff/pay-7",
            base_branch: "origin/main",
            impl_worktree: "",
            impl_summary: "Done.",
            round: 2,
            previous_findings: &findings,
            last_reviewed: "abc123",
            own_worktree_from: "",
        };
        let d = qa_prompt(&ctx, "");
        assert!(d.contains("`git diff abc123..HEAD`") && d.contains("Developer: won't fix: the ticket asks for 5"));
        assert!(d.contains("## The implementation\n- Branch: `handoff/pay-7`"));
        assert!(d.contains("## This is QA round 2") && d.ends_with(&qa_report()));
        // A short template: the ticket, the implementation and the findings are added.
        let c = qa_prompt(&ctx, "Check {{key}} for security problems only.");
        assert!(c.starts_with("Check PAY-7 for security problems only.\n"));
        assert!(c.contains("Jira ticket: PAY-7") && c.contains("## The implementation") && c.contains("The retry count is 5."));
        assert!(c.ends_with(&qa_report()));
        // Round 1: {{previous_findings}} is empty and leaves no gap.
        let r1 = qa_prompt(&QaContext { round: 1, ..ctx }, "");
        assert!(!r1.contains("QA round") && !r1.contains("\n\n\n"));
    }

    #[test]
    fn branch_names() {
        assert_eq!(
            branch_name("handoff/", "PAY-12", "Fix: refund — retries (twice)!"),
            "handoff/pay-12-fix-refund-retries-twice"
        );
        assert_eq!(branch_name("handoff/", "X-1", "!!!"), "handoff/x-1");
        assert_eq!(branch_name("", "X-1", "Go"), "x-1-go");
        assert_eq!(branch_name(" jdoe ", "X-1", "Go"), "jdoe/x-1-go");
        assert_eq!(branch_name("feat-", "X-1", "Go"), "feat-x-1-go");
        assert_eq!(branch_name("/a b//c..d~", "X-1", "Go"), "a-b/c.d-x-1-go");
    }

    #[test]
    fn credit_lines_follow_the_setting() {
        assert!(jira_pass_comment(true, 1, "b", "ok", "", "").starts_with("QA passed (Prompt Factory, round 1)."));
        assert!(jira_pass_comment(false, 1, "b", "ok", "", "").starts_with("QA passed (round 1)."));
        assert!(jira_done_comment(true, 2, "b", &[], "").starts_with("Marked done by hand in Prompt Factory after 2"));
        assert!(jira_done_comment(false, 2, "b", &[], "").starts_with("Marked done by hand after 2"));
        assert!(jira_no_change_comment(false, "Fixed by abc1234.", "").starts_with("Marked done by hand: no code change"));
    }

    #[test]
    fn no_change_is_a_result_and_a_rule() {
        let s = implement_schema();
        let values: Vec<&str> = s["properties"]["result"]["enum"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(values, ["done", "no_change", "needs_input"]);
        for rules in [workflow_in_project("K-1", "b", false), workflow_find_repo("K-1", "K", "P", "b", false)] {
            assert!(rules.contains("Report `no_change`"));
            assert!(rules.contains("Do not make a branch that has only tests"));
        }
    }

    #[test]
    fn push_message_says_qa_passed_only_after_qa() {
        assert!(push_message("K-1", "b", "/r", false, Some(true)).starts_with("QA passed for K-1."));
        let early = push_message("K-1", "b", "/r", false, Some(false));
        assert!(!early.contains("QA passed"));
        assert!(early.contains("draft merge request"));
        let no_qa = push_message("K-1", "b", "/r", false, None);
        assert!(!no_qa.contains("QA") && !no_qa.contains("draft"));
    }
}
