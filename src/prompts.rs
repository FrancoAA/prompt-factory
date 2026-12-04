//! Messages sent to the agents, and the JSON shapes they must return.

use crate::jira::{Comment, Ticket};
use serde_json::{Value, json};

pub fn implement_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "result": {
                "type": "string",
                "enum": ["done", "needs_input"],
                "description": "done: the ticket is implemented and committed. needs_input: you cannot continue without an answer from the user."
            },
            "summary": { "type": "string", "description": "What you changed and how you tested it, in 1 to 6 short sentences." },
            "question": { "type": "string", "description": "When result is needs_input: one clear question for the user. Otherwise an empty string." },
            "repository": { "type": "string", "description": "Absolute path of the main checkout of the repository you changed. Empty if you did not choose one yet." },
            "worktree": { "type": "string", "description": "Absolute path of the git worktree where you made the change. Empty if none yet." },
            "branch": { "type": "string", "description": "The branch that has your commits. Empty if none yet." },
            "base_branch": { "type": "string", "description": "The branch or ref you started from, for example main or origin/main. Empty if none yet." }
        },
        "required": ["result", "summary", "question", "repository", "worktree", "branch", "base_branch"],
        "additionalProperties": false
    })
}

pub fn qa_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "verdict": {
                "type": "string",
                "enum": ["pass", "fail"],
                "description": "pass only when every requirement of the ticket is met and the tests pass."
            },
            "summary": { "type": "string", "description": "What you checked and the result, in 1 to 5 short sentences." },
            "findings": {
                "type": "array",
                "items": { "type": "string" },
                "description": "For fail: each problem as one concrete sentence that the developer can act on. Empty for pass."
            }
        },
        "required": ["verdict", "summary", "findings"],
        "additionalProperties": false
    })
}

/// The developer's output plus where the work runs, for a coordinator that
/// works through a linked T3 Code environment.
pub fn remote_schema(base: Value) -> Value {
    let mut v = base;
    let props = v["properties"].as_object_mut().expect("schema has properties");
    props.insert("remote_project_id".into(), json!({ "type": "string", "description": "The T3 project id in the linked environment. Empty if not known yet." }));
    props.insert("remote_thread_id".into(), json!({ "type": "string", "description": "The id of the agent thread in the linked environment. Empty if none yet." }));
    props.insert("remote_thread_link".into(), json!({ "type": "string", "description": "The `link` of that thread. Empty if none yet." }));
    let req = v["required"].as_array_mut().expect("schema has required");
    for k in ["remote_project_id", "remote_thread_id", "remote_thread_link"] {
        req.push(json!(k));
    }
    v
}

pub fn push_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "result": { "type": "string", "enum": ["pushed", "failed"] },
            "remote_url": { "type": "string", "description": "Output of `git remote get-url origin` in the repository." },
            "branch": { "type": "string", "description": "The branch you pushed." },
            "detail": { "type": "string", "description": "For failed: the error, in one or two sentences. Otherwise empty." }
        },
        "required": ["result", "remote_url", "branch", "detail"],
        "additionalProperties": false
    })
}

/// What a scout agent returns about the harnesses of a linked environment.
pub fn harnesses_schema() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    json!({
        "type": "object",
        "properties": {
            "providers": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "instance_id": s("The provider instance id, as `modelSelection.instanceId` takes it."),
                        "display_name": s("The name to show. The instance id when there is none."),
                        "driver": s("The provider kind, for example codex or claudeAgent. The instance id when not shown."),
                        "enabled": { "type": "boolean", "description": "false when the instance is disabled or cannot run." },
                        "default_model": s("The default model slug of this instance. The first model when not shown."),
                        "models": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "slug": s("The model id, as `modelSelection.model` takes it."),
                                    "name": s("The model name to show. The slug when there is none."),
                                    "options": {
                                        "type": "array",
                                        "items": {
                                            "type": "object",
                                            "properties": {
                                                "id": s("The option id, as `modelSelection.options[].id` takes it."),
                                                "label": s("The option name to show, for example Effort. The id when there is none."),
                                                "values": {
                                                    "type": "array",
                                                    "items": {
                                                        "type": "object",
                                                        "properties": {
                                                            "id": s("The value."),
                                                            "label": s("The value to show, in Title Case."),
                                                            "is_default": { "type": "boolean" }
                                                        },
                                                        "required": ["id", "label", "is_default"],
                                                        "additionalProperties": false
                                                    }
                                                }
                                            },
                                            "required": ["id", "label", "values"],
                                            "additionalProperties": false
                                        }
                                    }
                                },
                                "required": ["slug", "name", "options"],
                                "additionalProperties": false
                            }
                        }
                    },
                    "required": ["instance_id", "display_name", "driver", "enabled", "default_model", "models"],
                    "additionalProperties": false
                }
            },
            "error": s("Empty when it worked. Otherwise the error, in one or two sentences.")
        },
        "required": ["providers", "error"],
        "additionalProperties": false
    })
}

/// Asks a local agent to read the harnesses of a linked environment. The
/// T3 CLI cannot list them; T3's `orchestrator_capabilities` tool can.
pub fn harnesses_scout(env_id: &str, env_label: &str) -> String {
    format!(
        "Call the T3 Code tool `orchestrator_capabilities` with `environmentId: \"{env_id}\"` (the linked environment \"{env_label}\"). \
Do nothing else: do not start threads, do not read or change files.\n\n\
Return every provider instance that it lists, enabled and disabled, in the output schema. Copy the ids exactly. \
Set `enabled` to false when the instance is disabled (for example a constraint says so). \
For each model, give every option with select values (such as effort or reasoning effort), with each allowed value and its default. \
Leave out options that are not a choice of values. \
If the tool fails or the environment cannot be reached, return an empty `providers` list and the error in `error`."
    )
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

/// The `modelSelection` line for the coordinator. An empty harness means
/// "use that machine's default", so the coordinator leaves the field out.
fn model_selection(h: &crate::config::Harness) -> String {
    if h.provider.trim().is_empty() {
        return "leave `modelSelection` out, so the environment uses its default harness and model".into();
    }
    let no_model = if h.model.trim().is_empty() {
        ". If T3 Code needs a `model`, use that instance's default model from `orchestrator_capabilities`"
    } else {
        ""
    };
    format!(
        "{}{no_model}. If the environment rejects it, start again without `modelSelection`, and say so in `summary`",
        model_selection_json(h)
    )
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

const COORDINATOR_WAIT: &str = "\
3. Wait with `t3_thread_wait` (environmentId, threadId, `untilOutput: true`, `timeoutMs: 600000`). When it times out, call it again. \
Keep waiting until the run there ends. Do not end your turn while it still works.\n\
4. When it ends:\n\
   - If it returned its output, copy every field into your report without changes.\n\
   - If it waits for an answer (check `t3_pending_request` with action \"list\" and \"read\" there), report `needs_input` (or, for QA, `fail`) with that question word for word.\n\
   - If its run failed, report it the same way and give the error.\n\
   Always fill `remote_project_id`, `remote_thread_id` and `remote_thread_link` (the `link` that `t3_thread_launch` returned).\n\n\
## Later messages\n\
I can send you more messages about this ticket (answers, QA findings, other requests). Give each one to the same thread there: \
if that thread waits on a pending request, answer it with `t3_pending_request` action \"respond\"; else send it with `t3_thread_send` \
(environmentId, threadId, the message, and the output schema that my message gives, or else the one below). Then do steps 3 and 4 again.\n";

/// First message for a coordinator that runs the developer agent in a linked environment.
pub fn remote_implement(
    r: &Remote,
    project_key: &str,
    project_name: &str,
    branch: &str,
    message: &str,
) -> String {
    let (env, label, key, title) = (r.env_id, r.env_label, r.key, r.title);
    format!(
        "You are a coordinator. The work on Jira ticket {key} happens on another machine: the linked T3 Code environment \"{label}\" (environmentId `{env}`). \
Do not change files on this machine. Use T3 Code's tools with `environmentId: \"{env}\"`.\n\n\
## Steps\n\
1. Find the repository there: call `t3_project_list` with the environmentId. Match the projects against the Jira project ({project_key}, \"{project_name}\") \
and the ticket text in the message below. If no project is a clear match, do not guess: report `needs_input` and name your best candidates in `question`.\n\
2. Start the developer agent there with `t3_thread_launch`:\n\
   - `environmentId`: \"{env}\", `projectId`: the project, `title`: \"{title}\"\n\
   - `modelSelection`: {model}.\n\
   - `runtimeMode`: \"full-access\". If T3 Code rejects that mode, leave `runtimeMode` out.\n\
   - `workspaceStrategy`: `{{\"type\": \"worktree\", \"branch\": \"{branch}\", \"baseRef\": <the default branch, as origin/<name> when the repository has a remote>, \"startFromOrigin\": true}}`. \
If the branch exists, add -2, -3 and so on, and use the new name in the message too.\n\
   - `outputSchema`: the schema below. `message`: the text between the lines below.\n\
{COORDINATOR_WAIT}\n\
## Output schema for the developer agent\n```json\n{schema}\n```\n\n\
## Message for the developer agent\n-----\n{message}\n-----\n",
        model = model_selection(r.harness),
        schema = serde_json::to_string_pretty(&implement_schema()).unwrap_or_default(),
        message = message.trim(),
    )
}

/// First message for a coordinator that runs the QA agent in a linked environment.
pub fn remote_qa(
    r: &Remote,
    project_id: &str,
    impl_branch: &str,
    qa_branch: &str,
    message: &str,
) -> String {
    let (env, label, key, title) = (r.env_id, r.env_label, r.key, r.title);
    format!(
        "You are a coordinator. QA for Jira ticket {key} happens on another machine: the linked T3 Code environment \"{label}\" (environmentId `{env}`). \
Do not change files on this machine. Use T3 Code's tools with `environmentId: \"{env}\"`.\n\n\
## Steps\n\
1. The repository there is the T3 project `{project_id}`.\n\
2. Start the QA agent there with `t3_thread_launch`:\n\
   - `environmentId`: \"{env}\", `projectId`: \"{project_id}\", `title`: \"{title}\"\n\
   - `modelSelection`: {model}.\n\
   - `runtimeMode`: \"full-access\". If T3 Code rejects that mode, leave `runtimeMode` out.\n\
   - `workspaceStrategy`: `{{\"type\": \"worktree\", \"baseRef\": \"{impl_branch}\", \"branch\": \"{qa_branch}\", \"startFromOrigin\": false}}`\n\
   - `outputSchema`: the schema below. `message`: the text between the lines below.\n\
{COORDINATOR_WAIT}\n\
## Output schema for the QA agent\n```json\n{schema}\n```\n\n\
## Message for the QA agent\n-----\n{message}\n-----\n",
        model = model_selection(r.harness),
        schema = serde_json::to_string_pretty(&qa_schema()).unwrap_or_default(),
        message = message.trim(),
    )
}

/// Asks the implementation agent to push its branch so the app can open the MR.
pub fn push_message(key: &str, branch: &str, repo: &str, remote: bool) -> String {
    let place = if repo.is_empty() {
        String::new()
    } else {
        format!(" The repository is `{repo}`.")
    };
    let ask = format!(
        "QA passed for {key}.{place} Push the branch `{branch}` to the repository's remote: `git push -u origin {branch}`. \
Do not open a merge request; Handoff opens it. Do not change the code. \
Report `pushed` with the output of `git remote get-url origin` and the branch, or `failed` with the error."
    );
    if remote {
        format!(
            "Send this message to the developer thread there with the output schema below, wait for it, and copy its output into your report.\n\n\
Output schema:\n```json\n{}\n```\n\nMessage:\n-----\n{ask}\n-----\n",
            serde_json::to_string_pretty(&push_schema()).unwrap_or_default()
        )
    } else {
        ask
    }
}

fn ticket_block(t: &Ticket, comments: &[Comment]) -> String {
    let mut s = String::new();
    s.push_str(&format!("Jira ticket: {} - {}\n", t.key, t.summary));
    s.push_str(&format!("Link: {}\n", t.url));
    let mut meta = vec![];
    if !t.issue_type.is_empty() {
        meta.push(format!("Type: {}", t.issue_type));
    }
    if !t.priority.is_empty() {
        meta.push(format!("Priority: {}", t.priority));
    }
    if !t.project_name.is_empty() {
        meta.push(format!("Project: {}", t.project_name));
    }
    if !meta.is_empty() {
        s.push_str(&meta.join(" · "));
        s.push('\n');
    }
    s.push_str("\n## Description\n");
    let desc = t.description.trim();
    if desc.is_empty() {
        s.push_str("(No description. Use the title and the code to decide what to do.)\n");
    } else {
        s.push_str(&truncate(desc, 12_000));
        s.push('\n');
    }
    if !comments.is_empty() {
        s.push_str("\n## Recent comments\n");
        for c in comments {
            let date = c.created.get(..10).unwrap_or(&c.created);
            s.push_str(&format!(
                "- {} ({}): {}\n",
                c.author,
                date,
                truncate(&c.body.replace('\n', " "), 1_500)
            ));
        }
    }
    s
}

// ---------------------------------------------------------------- templates
//
// The user can change the instructions in Settings → Prompts. A template is
// plain text with `{{name}}` placeholders. The parts the workflow needs
// (branch, worktree, commits, report) are not in the template: the app adds
// them after it, so a changed template cannot break the workflow.

/// Default template for the implementation agent's first message.
pub const DEFAULT_IMPLEMENT: &str = "\
Implement this Jira ticket.

{{ticket}}

## How to work
- Read the related code first. Then make the smallest complete change that does what the ticket asks.
- Add or update tests for the change. Run the tests and linters that cover it.
- If the ticket is not clear and you cannot make a safe choice, stop and ask one clear question.
- When you finish, a separate QA agent checks your branch against this ticket.
";

/// Default template for the QA agent's message.
pub const DEFAULT_QA: &str = "\
You are the QA reviewer for a Jira ticket. Another agent implemented it.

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

fn ticket_vars(t: &Ticket, comments: &[Comment]) -> Vec<(&'static str, String)> {
    let comment_lines = comments
        .iter()
        .map(|c| {
            let date = c.created.get(..10).unwrap_or(&c.created);
            format!("- {} ({}): {}", c.author, date, truncate(&c.body.replace('\n', " "), 1_500))
        })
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
        ("description", truncate(t.description.trim(), 12_000)),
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
pub fn workflow_in_project(key: &str, branch: &str) -> String {
    format!(
        "\n## Branch, commits and report\n\
- You are in a new git worktree on branch `{branch}`. Make all changes on this branch.\n\
- Commit all your work on this branch. Start the commit message with \"{key}: \". Do not push. Do not open a pull request.\n\n\
Report `done` when the work is committed, or `needs_input` with your question. \
Fill `repository`, `worktree`, `branch` and `base_branch` in the report.\n"
    )
}

/// Rules when the agent must find the repository itself.
pub fn workflow_find_repo(
    key: &str,
    project_key: &str,
    project_name: &str,
    branch: &str,
) -> String {
    format!(
        "\n## Find the repository\n\
You start in an empty scratch folder. The ticket does not say which repository it belongs to, so find it:\n\
1. Call `t3_project_list` to see the repositories in T3 Code. Look at their names, README files, git remotes and code.\n\
2. Match them against the Jira project ({project_key}, \"{project_name}\"), the words in the ticket, and any code, files or services the ticket names.\n\
3. If no repository is a clear match, do not guess. Report `needs_input` and name your best candidates in the question.\n\n\
## Branch, commits and report\n\
- Do not change the repository's main checkout. Make a new git worktree inside your scratch folder, on a new branch `{branch}`:\n\
  `git -C <repo> fetch --quiet` (only if it has a remote), then `git -C <repo> worktree add <scratch folder>/<repo name> -b {branch} <base>`.\n\
  Use the default branch as `<base>` (for example `origin/main` when there is a remote, else `main`). If the branch exists, add `-2`, `-3` and so on.\n\
- Make all changes in that worktree.\n\
- Commit all your work on the branch. Start the commit message with \"{key}: \". Do not push. Do not open a pull request.\n\n\
Report `done` when the work is committed, or `needs_input` with your question. \
Always fill `repository`, `worktree`, `branch` and `base_branch` once you know them.\n"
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
    pub previous_findings: &'a [String],
    /// Main checkout of the repository. Set when the QA agent must make its own worktree.
    pub own_worktree_from: &'a str,
}

/// Where the QA agent finds the change: the `{{implementation}}` value.
fn implementation_block(c: &QaContext) -> String {
    let (branch, base) = (c.impl_branch, c.base_branch);
    let mut s = String::new();
    if c.own_worktree_from.is_empty() {
        s.push_str(&format!(
            "- Branch: `{branch}`, made from `{base}`. Your worktree is a new branch made from it, so you have all of its commits.\n"
        ));
    } else {
        let repo = c.own_worktree_from;
        s.push_str(&format!(
            "- Repository: `{repo}`. Branch: `{branch}`, made from `{base}`.\n\
- You start in an empty scratch folder. Check out the branch in a detached worktree there:\n\
  `git -C {repo} worktree add --detach <scratch folder>/review {branch}`. Do all checks in that worktree.\n\
- When you finish, remove it: `git -C {repo} worktree remove --force <scratch folder>/review`.\n"
        ));
    }
    s.push_str(&format!(
        "- See the change with `git log {base}..HEAD` and `git diff {base}...HEAD`.\n"
    ));
    if !c.impl_worktree.is_empty() {
        s.push_str(&format!(
            "- The implementation worktree is `{}`. Look there only if you think work was not committed.\n",
            c.impl_worktree
        ));
    }
    if !c.impl_summary.trim().is_empty() {
        s.push_str(&format!(
            "- The developer's summary: {}\n",
            c.impl_summary.trim()
        ));
    }
    s
}

/// The `{{previous_findings}}` value: empty in round 1.
fn previous_findings_block(c: &QaContext) -> String {
    if c.round <= 1 || c.previous_findings.is_empty() {
        return String::new();
    }
    let mut s = format!(
        "This is QA round {}. The last round found these problems. Make sure each one is fixed:\n",
        c.round
    );
    for f in c.previous_findings {
        s.push_str(&format!("- {f}\n"));
    }
    s
}

/// The rules the workflow needs. The app adds them after the QA template.
pub const QA_REPORT: &str = "\n## Report\n\
Do not change the code and do not commit. Only check and report.\n\
Report `pass` only when the ticket is fully done. For `fail`, write each finding as one concrete sentence that the developer can act on.\n";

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
    s.push_str(QA_REPORT);
    s
}

pub fn findings_message(
    key: &str,
    round: u32,
    branch: &str,
    findings: &[String],
    summary: &str,
) -> String {
    let mut s = format!("QA checked {key} and found problems (round {round}).\n");
    if !summary.trim().is_empty() {
        s.push_str(&format!("QA summary: {}\n", summary.trim()));
    }
    s.push_str("\nFix each of these:\n");
    for (i, f) in findings.iter().enumerate() {
        s.push_str(&format!("{}. {f}\n", i + 1));
    }
    s.push_str(&format!(
        "\nRun the tests, then commit the fixes on branch `{branch}`. Report `done` when the fixes are committed, or `needs_input` with your question.\n"
    ));
    s
}

pub fn answer_message(text: &str) -> String {
    format!(
        "{}\n\n(When you finish, report the result in the required output.)",
        text.trim()
    )
}

/// A Jira comment the user sends to the implementation agent as more work.
pub fn comment_message(key: &str, author: &str, text: &str) -> String {
    format!(
        "New comment on {key} in Jira, from {author}:\n\n{}\n\n\
Act on it if it asks for a change to your work: make the change on the same branch and commit it. \
If it needs no change, say why. If it is not clear, ask with `needs_input`. \
(When you finish, report the result in the required output.)",
        quote(text.trim())
    )
}

fn quote(text: &str) -> String {
    text.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")
}

pub fn recovery_message(key: &str, qa: bool, remote: bool) -> String {
    if remote {
        return format!(
            "Report the result for {key} now in the required output. If the agent thread there still works, \
wait for it with `t3_thread_wait` first. If you have no thread there yet, do steps 1 and 2 now."
        );
    }
    if qa {
        format!(
            "Report your QA verdict for {key} now in the required output. Do not change anything."
        )
    } else {
        format!(
            "Report the current state of your work on {key} now in the required output. Do not make more changes. \
Use `done` if the work is committed, or `needs_input` with your question."
        )
    }
}

pub fn pr_message(key: &str) -> String {
    format!(
        "QA passed for {key}. Push your branch and open a pull request for it. Put {key} in the title."
    )
}

pub fn jira_pass_comment(
    round: u32,
    branch: &str,
    qa_summary: &str,
    impl_link: &str,
    qa_link: &str,
) -> String {
    let mut s = format!(
        "QA passed (Handoff, round {round}).\n\n{}\n\nBranch: {branch}",
        qa_summary.trim()
    );
    if !impl_link.is_empty() {
        s.push_str(&format!("\nImplementation thread: {impl_link}"));
    }
    if !qa_link.is_empty() {
        s.push_str(&format!("\nQA thread: {qa_link}"));
    }
    s
}

pub fn branch_name(key: &str, summary: &str) -> String {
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
    if slug.is_empty() {
        format!("handoff/{key}")
    } else {
        format!("handoff/{key}-{slug}")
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
    fn comment_is_quoted() {
        let m = comment_message("PAY-1", "Sam Lee", "Use a 2s delay.\nNot 5s.");
        assert!(m.starts_with("New comment on PAY-1 in Jira, from Sam Lee:\n\n> Use a 2s delay.\n> Not 5s.\n\n"));
        assert!(m.ends_with("required output.)"));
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
        assert_eq!(s["required"].as_array().unwrap().len(), 10);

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
            updated: String::new(),
            url: "https://acme.atlassian.net/browse/PAY-7".into(),
            description: "Retry 3 times.".into(),
        }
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
        assert!(d.starts_with("Implement this Jira ticket.\n\nJira ticket: PAY-7 - Retry webhooks\n"));
        assert!(d.contains("## How to work\n- Read the related code first."));
        // A custom template without the ticket: the ticket goes at the end.
        let c = implement_brief(&t, &[], "Fix {{key}} ({{labels}}). Use TDD.");
        assert!(c.starts_with("Fix PAY-7 (backend, payments). Use TDD.\n\nJira ticket: PAY-7"));
        // With {{description}} the user chose the ticket parts: nothing is added.
        let c = implement_brief(&t, &[], "{{summary}}: {{description}}");
        assert_eq!(c, "Retry webhooks: Retry 3 times.\n");
        // The fixed rules are not in the template any more.
        assert!(workflow_find_repo("PAY-7", "PAY", "Payments", "b").contains("## Branch, commits and report"));
    }

    #[test]
    fn qa_template_keeps_what_qa_needs() {
        let t = ticket();
        let findings = vec!["The retry count is 5.".to_string()];
        let ctx = QaContext {
            ticket: &t,
            comments: &[],
            impl_branch: "handoff/pay-7",
            base_branch: "origin/main",
            impl_worktree: "",
            impl_summary: "Done.",
            round: 2,
            previous_findings: &findings,
            own_worktree_from: "",
        };
        let d = qa_prompt(&ctx, "");
        assert!(d.contains("## The implementation\n- Branch: `handoff/pay-7`"));
        assert!(d.contains("This is QA round 2.") && d.ends_with(QA_REPORT));
        // A short template: the ticket, the implementation and the findings are added.
        let c = qa_prompt(&ctx, "Check {{key}} for security problems only.");
        assert!(c.starts_with("Check PAY-7 for security problems only.\n"));
        assert!(c.contains("Jira ticket: PAY-7") && c.contains("## The implementation") && c.contains("The retry count is 5."));
        assert!(c.ends_with(QA_REPORT));
        // Round 1: {{previous_findings}} is empty and leaves no gap.
        let r1 = qa_prompt(&QaContext { round: 1, ..ctx }, "");
        assert!(!r1.contains("QA round") && !r1.contains("\n\n\n"));
    }

    #[test]
    fn branch_names() {
        assert_eq!(
            branch_name("PAY-12", "Fix: refund — retries (twice)!"),
            "handoff/pay-12-fix-refund-retries-twice"
        );
        assert_eq!(branch_name("X-1", "!!!"), "handoff/x-1");
    }
}
