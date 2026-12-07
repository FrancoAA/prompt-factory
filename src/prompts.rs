//! Messages sent to the agents, and the JSON shapes they must return.

use crate::jira::{Comment, Ticket};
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

/// The findings as a numbered list with their proof, for an agent.
fn numbered(findings: &[Finding], with_reply: bool) -> String {
    let mut s = String::new();
    for (i, f) in findings.iter().enumerate() {
        s.push_str(&format!("{}. {}\n", i + 1, f.text));
        if !f.requirement.is_empty() {
            s.push_str(&format!("   Ticket requirement: {}\n", f.requirement));
        }
        if !f.evidence.is_empty() {
            s.push_str(&format!("   Evidence: {}\n", f.evidence));
        }
        if with_reply && !f.dismissed.is_empty() {
            s.push_str(&format!(
                "   The user dismissed this finding: {}. Do not report it again.\n",
                f.dismissed.trim_end_matches('.')
            ));
        } else if with_reply && !f.reply.is_empty() {
            s.push_str(&format!("   Developer: {}\n", f.reply));
        }
    }
    s
}

pub fn implement_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "result": {
                "type": "string",
                "enum": ["done", "no_change", "needs_input"],
                "description": "done: the ticket is implemented and committed. no_change: the code already does what the ticket asks, so you committed nothing. needs_input: you cannot continue without an answer from the user."
            },
            "summary": { "type": "string", "description": "What you changed and how you tested it, in 1 to 6 short sentences." },
            "question": { "type": "string", "description": "When result is needs_input: one clear question for the user. Otherwise an empty string." },
            "repository": { "type": "string", "description": "Absolute path of the main checkout of the repository you changed. Empty if you did not choose one yet." },
            "worktree": { "type": "string", "description": "Absolute path of the git worktree where you made the change. Empty if none yet." },
            "branch": { "type": "string", "description": "The branch that has your commits. Empty if none yet." },
            "base_branch": { "type": "string", "description": "The branch or ref you started from, for example main or origin/main. Empty if none yet." },
            "replies": {
                "type": "array",
                "description": "When you got QA findings: one reply for each finding, by its number. Empty otherwise.",
                "items": {
                    "type": "object",
                    "properties": {
                        "finding": { "type": "integer", "description": "The finding's number." },
                        "status": { "type": "string", "enum": ["fixed", "wont_fix"] },
                        "reason": { "type": "string", "description": "For wont_fix: why, in one sentence. For fixed: empty or the commit." }
                    },
                    "required": ["finding", "status", "reason"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["result", "summary", "question", "repository", "worktree", "branch", "base_branch", "replies"],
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
                "description": "fail when there is at least one blocker; else pass. Minor findings do not fail the ticket."
            },
            "summary": { "type": "string", "description": "What you checked and the result, in 1 to 5 short sentences." },
            "reviewed_commit": { "type": "string", "description": "The full SHA of the branch head that you reviewed." },
            "findings": {
                "type": "array",
                "description": "Each problem you found. Empty when there are none.",
                "items": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "The problem and what to change, in one concrete sentence." },
                        "severity": { "type": "string", "enum": ["blocker", "minor"], "description": "See the rules for blockers in the message." },
                        "requirement": { "type": "string", "description": "The ticket requirement or acceptance criterion that is not met, quoted or named. \"regression\" for a bug the change causes, \"tests\" for failing tests. Empty for most minor findings." },
                        "evidence": { "type": "string", "description": "How you know: the command and its output, the steps and what happened, or file:line." },
                        "repeat_of": { "type": "integer", "description": "From round 2: the number of the last round's finding that this one repeats. 0 for a new finding." }
                    },
                    "required": ["text", "severity", "requirement", "evidence", "repeat_of"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["verdict", "summary", "reviewed_commit", "findings"],
        "additionalProperties": false
    })
}

/// What the finding reviewer returns: a decision for each QA blocker.
pub fn review_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "decisions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "finding": { "type": "integer", "description": "The finding's number." },
                        "decision": { "type": "string", "enum": ["send", "note", "drop"] },
                        "reason": { "type": "string", "description": "One short sentence." }
                    },
                    "required": ["finding", "decision", "reason"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["decisions"],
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
    props.insert(
        "remote_merge_requests".into(),
        json!({
            "type": "array",
            "description": "The `pullRequests` of that thread, from `t3_thread_read`. Empty if none.",
            "items": {
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "repository": { "type": "string", "description": "The project path, for example group/app." },
                    "number": { "type": "integer" },
                    "state": { "type": "string", "description": "open, merged or closed. Empty if not known." }
                },
                "required": ["url", "repository", "number", "state"],
                "additionalProperties": false
            }
        }),
    );
    let req = v["required"].as_array_mut().expect("schema has required");
    for k in ["remote_project_id", "remote_thread_id", "remote_thread_link", "remote_merge_requests"] {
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
   Always fill `remote_project_id`, `remote_thread_id` and `remote_thread_link` (the `link` that `t3_thread_launch` returned).\n\
5. Read the thread there with `t3_thread_read` (environmentId, threadId). Copy each item of its `pullRequests` (url, repository, number, state) into `remote_merge_requests`. \
Use an empty list when it has none. Do not open or change merge requests.\n\n\
## Later messages\n\
I can send you more messages about this ticket (answers, QA findings, other requests). Give each one to the same thread there: \
if that thread waits on a pending request, answer it with `t3_pending_request` action \"respond\"; else send it with `t3_thread_send` \
(environmentId, threadId, the message, and the output schema that my message gives, or else the one below). Then do steps 3 and 4 again.\n";

/// The project part of "match the repositories against …". A local task has no project.
fn match_on(project_key: &str, project_name: &str) -> String {
    if project_key.is_empty() {
        String::new()
    } else {
        format!("the Jira project ({project_key}, \"{project_name}\"), ")
    }
}

/// First message for a coordinator that runs the developer agent in a linked environment.
pub fn remote_implement(
    r: &Remote,
    project_key: &str,
    project_name: &str,
    branch: &str,
    message: &str,
) -> String {
    let (env, label, key, title) = (r.env_id, r.env_label, r.key, r.title);
    let match_on = match_on(project_key, project_name);
    format!(
        "You are a coordinator. The work on ticket {key} happens on another machine: the linked T3 Code environment \"{label}\" (environmentId `{env}`). \
Do not change files on this machine. Use T3 Code's tools with `environmentId: \"{env}\"`.\n\n\
## Steps\n\
1. Find the repository there: call `t3_project_list` with the environmentId. Match the projects against {match_on}\
the ticket text in the message below. If no project is a clear match, do not guess: report `needs_input` and name your best candidates in `question`.\n\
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
        "You are a coordinator. QA for ticket {key} happens on another machine: the linked T3 Code environment \"{label}\" (environmentId `{env}`). \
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

/// What an agent of a custom action returns.
pub fn action_schema(readiness: bool) -> Value {
    let mut v = json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string", "description": "What you did and the result, in 1 to 6 short sentences." }
        },
        "required": ["summary"],
        "additionalProperties": false
    });
    if readiness {
        v["properties"]["ready"] = json!({ "type": "boolean", "description": "True when a developer agent can implement the ticket now. False when the code already does what the ticket asks." });
        v["properties"]["already_done"] = json!({ "type": "boolean", "description": "True when the code on the default branch already does what the ticket asks (for example, another commit fixed the bug), so no code change is needed. Then `ready` is false and `missing` is empty." });
        v["properties"]["missing"] = json!({
            "type": "array",
            "items": { "type": "string" },
            "description": "When not ready: each question or piece of information that the reporter must give, one short item each. Empty when ready."
        });
        v["required"] = json!(["summary", "ready", "already_done", "missing"]);
    }
    v
}

/// Added to an agent action's message when the action is a readiness check.
pub const READINESS: &str = "\n## Readiness\n\
Also decide if a developer agent can implement this ticket now, with the information in the ticket, its comments and the code. \
Set `ready` to true when it can. Else set `ready` to false and list in `missing` each question or piece of information that the reporter must give. \
Make each item one short question that the reporter can answer. Do not list work that the developer agent can do itself (for example, finding the code).\n\n\
First check if the code on the default branch already does what the ticket asks. A bug can be fixed by a later commit, or a feature can exist already. \
If so, set `already_done` to true, `ready` to false and `missing` to empty. In `summary`, give the evidence: the commit, or the file and line. \
Do not suggest work only to prove it, for example a test that only shows that the code works. Else set `already_done` to false.\n";

/// The user's answers to the questions of an earlier readiness check.
pub fn answers_block(answers: &[(String, String)]) -> String {
    if answers.is_empty() {
        return String::new();
    }
    let mut s = String::from("\n## Answers from the user\nAn earlier check asked these questions, and the user answered them. Use the answers. Do not ask these questions again.\n");
    for (q, a) in answers {
        s.push_str(&format!("- Question: {q}\n  Answer: {}\n", truncate(a.trim(), 4_000).replace('\n', "\n  ")));
    }
    s
}

/// The results of earlier agent actions (for example a triage), for the
/// implementation prompt: (action name, date, result).
pub fn earlier_findings(list: &[(String, String, String)]) -> String {
    if list.is_empty() {
        return String::new();
    }
    let mut s = String::from("\n## Earlier findings\nOther agents looked at this ticket before you. Use their results, but check them in the code.\n");
    for (name, date, detail) in list {
        s.push_str(&format!("\n### {name} ({date})\n{}\n", truncate(detail.trim(), 6_000)));
    }
    s
}

/// First message for a coordinator that runs a custom action's agent in a linked environment.
pub fn remote_action(r: &Remote, project_id: &str, message: &str, schema: &Value) -> String {
    let (env, label, key, title) = (r.env_id, r.env_label, r.key, r.title);
    let project = if project_id.is_empty() {
        "Find the repository there: call `t3_project_list` with the environmentId and match it against the ticket in the message below. \
If no project is a clear match, use the first one and say so in `summary`."
            .to_string()
    } else {
        format!("The repository there is the T3 project `{project_id}`.")
    };
    format!(
        "You are a coordinator. A task for ticket {key} runs on another machine: the linked T3 Code environment \"{label}\" (environmentId `{env}`). \
Do not change files on this machine. Use T3 Code's tools with `environmentId: \"{env}\"`.\n\n\
## Steps\n\
1. {project}\n\
2. Start the agent there with `t3_thread_launch`:\n\
   - `environmentId`: \"{env}\", `projectId`: the project, `title`: \"{title}\"\n\
   - `modelSelection`: {model}.\n\
   - `runtimeMode`: \"full-access\". If T3 Code rejects that mode, leave `runtimeMode` out.\n\
   - `outputSchema`: the schema below. `message`: the text between the lines below.\n\
{COORDINATOR_WAIT}\n\
## Output schema for the agent\n```json\n{schema}\n```\n\n\
## Message for the agent\n-----\n{message}\n-----\n",
        model = model_selection(r.harness),
        schema = serde_json::to_string_pretty(schema).unwrap_or_default(),
        message = message.trim(),
    )
}

/// Asks the implementation agent to push its branch so the app can open the MR.
/// `qa`: Some(true) after a QA pass, Some(false) before QA (a draft), None on a board with no QA step.
pub fn push_message(key: &str, branch: &str, repo: &str, remote: bool, qa: Option<bool>) -> String {
    let place = if repo.is_empty() {
        String::new()
    } else {
        format!(" The repository is `{repo}`.")
    };
    // Before QA (a draft merge request), do not say that QA passed: the
    // agent copies it into its next summary, and QA reads that summary.
    let why = match qa {
        Some(true) => format!("QA passed for {key}."),
        Some(false) => format!("Prompt Factory opens a draft merge request for {key} before QA."),
        None => format!("Prompt Factory opens a merge request for {key}."),
    };
    let ask = format!(
        "{why}{place} Push the branch `{branch}` to the repository's remote: `git push -u origin {branch}`. \
Do not open a merge request; Prompt Factory opens it. Do not change the code. \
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
    if t.local {
        s.push_str(&format!("Task: {} - {}\n", t.key, t.summary));
        s.push_str("A local task: it is in Prompt Factory only, not in Jira.\n");
    } else {
        s.push_str(&format!("Jira ticket: {} - {}\n", t.key, t.summary));
        s.push_str(&format!("Link: {}\n", t.url));
    }
    let mut meta = vec![];
    if !t.issue_type.is_empty() {
        meta.push(format!("Type: {}", t.issue_type));
    }
    if !t.priority.is_empty() {
        meta.push(format!("Priority: {}", t.priority));
    }
    if !t.project_name.is_empty() && !t.local {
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

/// The commit rule for the implementation agent. Without attribution, it
/// also forbids credit lines, in this turn and in the later fix turns.
fn commit_rule(key: &str, attribution: bool) -> String {
    let mut s = format!(
        "- Commit all your work on this branch. Start the commit message with \"{key}: \". Do not push. Do not open a pull request.\n\
- Commit tests together with the code change that they test. Do not make a branch that has only tests, unless the ticket asks only for tests.\n\
- If the code already does what the ticket asks (for example, another commit fixed it), commit nothing, not even a test that proves it. \
Report `no_change`, and put the evidence in `summary`: the commit, or the file and line. The user decides what to do next.\n"
    );
    if !attribution {
        s.push_str("- Do not add attribution to commit messages or pull request text: no `Co-Authored-By` trailers, no \"Generated with\" lines and no agent or tool names. This rule also applies to all later commits in this thread.\n");
    }
    s
}

/// Rules when the user chose the T3 project: T3 already made the worktree.
pub fn workflow_in_project(key: &str, branch: &str, attribution: bool) -> String {
    format!(
        "\n## Branch, commits and report\n\
- You are in a new git worktree on branch `{branch}`. Make all changes on this branch.\n\
{}\n\
Report `done` when the work is committed, `no_change` when nothing needs a change, or `needs_input` with your question. \
Fill `repository`, `worktree`, `branch` and `base_branch` in the report.\n",
        commit_rule(key, attribution)
    )
}

/// Rules when the agent must find the repository itself.
pub fn workflow_find_repo(
    key: &str,
    project_key: &str,
    project_name: &str,
    branch: &str,
    attribution: bool,
) -> String {
    let match_on = match_on(project_key, project_name);
    format!(
        "\n## Find the repository\n\
You start in an empty scratch folder. The ticket does not say which repository it belongs to, so find it:\n\
1. Call `t3_project_list` to see the repositories in T3 Code. Look at their names, README files, git remotes and code.\n\
2. Match them against {match_on}the words in the ticket, and any code, files or services the ticket names.\n\
3. If no repository is a clear match, do not guess. Report `needs_input` and name your best candidates in the question.\n\n\
## Branch, commits and report\n\
- Do not change the repository's main checkout. Make a new git worktree inside your scratch folder, on a new branch `{branch}`:\n\
  `git -C <repo> fetch --quiet` (only if it has a remote), then `git -C <repo> worktree add <scratch folder>/<repo name> -b {branch} <base>`.\n\
  Use the default branch as `<base>` (for example `origin/main` when there is a remote, else `main`). If the branch exists, add `-2`, `-3` and so on.\n\
- Make all changes in that worktree.\n\
{}\n\
Report `done` when the work is committed, `no_change` when nothing needs a change, or `needs_input` with your question. \
Always fill `repository`, `worktree`, `branch` and `base_branch` once you know them.\n",
        commit_rule(key, attribution)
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

/// The `{{previous_findings}}` value: empty in round 1. From round 2 it
/// narrows the review to the last findings and the new commits, so QA does
/// not start a full review again and find new things every round.
fn previous_findings_block(c: &QaContext) -> String {
    if c.round <= 1 || c.previous_findings.is_empty() {
        return String::new();
    }
    let since = if c.last_reviewed.is_empty() {
        "The commits since the last round".to_string()
    } else {
        format!("The new commits (`git diff {}..HEAD`)", c.last_reviewed)
    };
    let code = if c.last_reviewed.is_empty() {
        "code that did not change since the last round".to_string()
    } else {
        format!("code that did not change since `{}`", c.last_reviewed)
    };
    format!(
        "## This is QA round {round}\n\
The last round found these problems. The developer's reply, or the user's decision, is under each one.\n\
{list}\n\
Do not do a full review again. In this round, these two checks replace the full list of checks below. Do them in this order:\n\
1. Each finding above that the user did not dismiss. Is it fixed? Accept a \"won't fix\" reason, unless you have new evidence that the ticket needs the change. Then report the finding again with that evidence.\n\
2. {since}: do they break anything?\n\
A new blocker in {code} is allowed only for a crash, a freeze, data loss or a security hole. Report anything else that you see there as minor.\n\
For each finding, set `repeat_of` to the number above that it repeats, or 0 for a new one.\n",
        round = c.round,
        list = numbered(c.previous_findings, true),
    )
}

/// The rules the workflow needs. The app adds them after the QA template.
pub const QA_REPORT: &str = "\n## Report\n\
Do not change the code and do not commit. Only check and report.\n\n\
A finding is a blocker only when one of these is true, and you can show the evidence:\n\
- A requirement or acceptance criterion of the ticket is not met.\n\
- The change causes a bug or a regression.\n\
- The tests fail.\n\
Everything else is minor: style, naming, edge cases that the ticket does not ask for, problems that were there before the change, tests that would be nice to have, and work that needs something outside the repository (data, access, another team). Minor findings do not send the work back.\n\n\
Report `pass` when there is no blocker. Write each finding as one concrete sentence that the developer can act on, with its evidence. Set `reviewed_commit` to the SHA of the branch head that you reviewed.\n";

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
    findings: &[Finding],
    summary: &str,
    push: bool,
) -> String {
    let mut s = format!("QA checked {key} and found problems (round {round}).\n");
    if !summary.trim().is_empty() {
        s.push_str(&format!("QA summary: {}\n", summary.trim()));
    }
    s.push('\n');
    s.push_str(&numbered(findings, false));
    s.push_str(&format!(
        "\nFor each finding, do one of these:\n\
- Fix it.\n\
- If it is outside the ticket, not possible from the repository, or not true, do not change the code for it. Reply `wont_fix` with the reason. QA and the user read your reason.\n\n\
Run the tests, then commit the fixes on branch `{branch}`.{push} Report `done` with one reply for each finding in `replies`, or `needs_input` with your question.\n",
        push = if push { " Then push the branch: its merge request is open. If the remote branch has commits that you do not have (for example, a rebase in GitLab), run `git pull --rebase` first, then push." } else { "" }
    ));
    s
}

/// Asks the developer agent to fix a failed merge request pipeline.
pub fn fix_pipeline_message(key: &str, mr: &crate::gitlab::MergeRequest, branch: &str, jobs: &[crate::gitlab::FailedJob]) -> String {
    let mut s = format!(
        "The pipeline of merge request !{iid} for {key} failed ({url}). The branch is `{branch}`.\n",
        iid = mr.iid,
        url = if mr.pipeline_url.is_empty() { &mr.web_url } else { &mr.pipeline_url },
    );
    if jobs.is_empty() {
        s.push_str("Prompt Factory could not read the failed jobs. Find them in GitLab, or run the project's checks (lint, types, tests, build) to find the failure.\n");
    } else {
        s.push_str("\n## Failed jobs\n");
        for j in jobs {
            s.push_str(&format!("- {} (stage {}): {}\n", j.name, j.stage, j.web_url));
            if !j.log.trim().is_empty() {
                s.push_str(&format!("  The end of its log:\n```\n{}\n```\n", j.log.trim()));
            }
        }
    }
    s.push_str(&format!(
        "\nFind the cause and fix it on branch `{branch}`. Change only what makes the pipeline fail. \
If a job fails for a cause outside the code (the runner, the network, a service that was down), do not change the code: report `done` and say so in `summary`.\n\
Run the same checks on your machine. Commit the fix, then push the branch. If the remote branch has commits that you do not have, run `git pull --rebase` first. \
Report `done` with a short summary, or `needs_input` with your question. Leave `replies` empty.\n"
    ));
    s
}

/// Asks the developer agent to fix the merge conflicts of its merge request.
pub fn fix_conflicts_message(key: &str, mr: &crate::gitlab::MergeRequest, branch: &str) -> String {
    let target = &mr.target_branch;
    format!(
        "Merge request !{iid} for {key} ({url}) has merge conflicts with `{target}`. The branch is `{branch}`.\n\n\
1. Run `git fetch origin`, then `git rebase origin/{target}` on branch `{branch}`.\n\
2. Resolve each conflict so that the change on `{target}` and the change for this ticket both work. Do not drop a change from either side, unless the other side clearly replaces it.\n\
3. Run the tests.\n\
4. Push with `git push --force-with-lease`.\n\n\
If a conflict needs a decision that the code and the ticket do not answer, run `git rebase --abort` and report `needs_input` with your question. \
Report `done` with a short summary of how you resolved the conflicts. Leave `replies` empty.\n",
        iid = mr.iid,
        url = mr.web_url,
    )
}

/// The message for the finding reviewer: a cheap check of each QA blocker
/// against the ticket before it goes back to the developer.
pub fn review_message(t: &Ticket, round: u32, qa_summary: &str, findings: &[Finding], previous: &[Finding]) -> String {
    let mut s = String::from(
        "You review the findings of a QA agent before they go back to the developer. \
You do not have the code: judge from the ticket and the evidence only. \
Each round of fixes costs a lot, so send back only what the ticket needs.\n\n",
    );
    s.push_str(&ticket_block(t, &[]));
    s.push_str(&format!("\n## QA round {round}\n"));
    if !qa_summary.trim().is_empty() {
        s.push_str(&format!("QA summary: {}\n", qa_summary.trim()));
    }
    if previous.iter().any(|f| !f.reply.is_empty()) {
        s.push_str("\nThe last round's findings and the developer's replies:\n");
        s.push_str(&numbered(previous, true));
    }
    s.push_str("\n## Findings to decide\n");
    for (i, f) in findings.iter().enumerate() {
        s.push_str(&numbered(std::slice::from_ref(f), false).replacen("1.", &format!("{}.", i + 1), 1));
        if round > 1 {
            s.push_str(&match f.repeat_of {
                0 => "   New in this round.\n".to_string(),
                n => format!("   Repeats finding {n} of the last round.\n"),
            });
        }
    }
    s.push_str(
        "\nFor each finding, decide:\n\
- send: the ticket needs it (a requirement is not met, the change broke something, or the tests fail), and the evidence supports it.\n\
- note: it is true, but the ticket does not need it (an edge case outside the ticket, polish, a problem that was there before, work that needs something outside the repository). The user sees it; the developer does not get it.\n\
- drop: the evidence does not support it, it asks for something that is not possible, or the developer gave a valid reason before and QA brings no new evidence.\n\
When you are not sure, choose send. Do not use tools. Answer only with the decisions.\n",
    );
    s
}

/// What the stand-in agent knows: the ticket, the question, and where the
/// work is. It answers only when it is sure.
pub fn standin_message(t: &Ticket, asker: &str, question: &str, worktree: &str, branch: &str, summary: &str) -> String {
    let mut s = String::from(
        "An agent works on a ticket and asked the user a question. You answer for the user, but only when you are sure. \
The user reads your answer later.\n\n",
    );
    s.push_str(&ticket_block(t, &[]));
    if !summary.trim().is_empty() {
        s.push_str(&format!("\n## The work so far\n{}\n", summary.trim()));
    }
    if !worktree.trim().is_empty() {
        s.push_str(&format!(
            "\n## The code\nThe agent's checkout is {} (branch {}). Read the files there to check facts. Do not change, create or delete a file, and do not run git commands that change the checkout.\n",
            worktree.trim(),
            if branch.trim().is_empty() { "unknown" } else { branch.trim() }
        ));
    }
    s.push_str(&format!("\n## The question of the {asker}\n{}\n", question.trim()));
    s.push_str(
        "\nRules:\n\
- sure = true only when the ticket, the code or a clear convention of the repository gives the answer. Give it in a few sentences, with where you found it.\n\
- sure = false when the answer is a product or business decision that the ticket does not make, when it adds work outside the ticket, when it removes or changes data, accounts, secrets or a deployment, or when the agent asks for an approval. Then the question waits for the user; give in `reason` why you are not sure.\n\
- Never invent facts. When two answers are possible and the ticket does not choose, you are not sure.\n",
    );
    s
}

pub fn standin_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "sure": { "type": "boolean", "description": "True only when the ticket or the code gives the answer." },
            "answer": { "type": "string", "description": "The answer for the agent, in 1 to 4 sentences, with where you found it. Empty when not sure." },
            "reason": { "type": "string", "description": "One sentence: why you are sure, or why the user must decide." }
        },
        "required": ["sure", "answer", "reason"],
        "additionalProperties": false
    })
}

pub fn answer_message(text: &str) -> String {
    format!(
        "{}\n\n(When you finish, report the result in the required output.)",
        text.trim()
    )
}

/// A comment (Jira, or on a local task) the user sends to the implementation agent as more work.
pub fn comment_message(key: &str, author: &str, text: &str) -> String {
    format!(
        "New comment on {key}, from {author}:\n\n{}\n\n\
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
Use `done` if the work is committed, `no_change` if nothing needed a change, or `needs_input` with your question."
        )
    }
}

pub fn pr_message(key: &str) -> String {
    format!(
        "QA passed for {key}. Push your branch and open a pull request for it. Put {key} in the title."
    )
}

pub fn jira_pass_comment(
    credit: bool,
    round: u32,
    branch: &str,
    qa_summary: &str,
    impl_link: &str,
    qa_link: &str,
) -> String {
    let mut s = format!(
        "QA passed ({}round {round}).\n\n{}\n\nBranch: {branch}",
        if credit { "Prompt Factory, " } else { "" },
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

/// The Jira comment when the user marks a ticket done in Prompt Factory.
pub fn jira_done_comment(credit: bool, round: u32, branch: &str, notes: &[String], impl_link: &str) -> String {
    let mut s = format!(
        "Marked done by hand{} after {round} QA round(s).\n\nBranch: {branch}",
        if credit { " in Prompt Factory" } else { "" }
    );
    if !impl_link.is_empty() {
        s.push_str(&format!("\nImplementation thread: {impl_link}"));
    }
    if !notes.is_empty() {
        s.push_str("\n\nOpen QA notes:");
        for n in notes {
            s.push_str(&format!("\n- {n}"));
        }
    }
    s
}

/// The Jira comment when the user marks a ticket done that needed no code change.
pub fn jira_no_change_comment(credit: bool, summary: &str, impl_link: &str) -> String {
    let mut s = format!(
        "Marked done by hand{}: no code change was needed.",
        if credit { " in Prompt Factory" } else { "" }
    );
    if !summary.trim().is_empty() {
        s.push_str(&format!("\n\n{}", summary.trim()));
    }
    if !impl_link.is_empty() {
        s.push_str(&format!("\n\nImplementation thread: {impl_link}"));
    }
    s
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
        assert!(READINESS.contains("`already_done`"));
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
        assert!(d.contains("## This is QA round 2") && d.ends_with(QA_REPORT));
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
