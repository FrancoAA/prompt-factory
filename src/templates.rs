//! The messages that Prompt Factory writes: to the agents, and the comments it
//! posts in Jira. Each one is a template file. The defaults are in
//! `defaults/prompts/<id>.md` (built into the app). The user can change one in
//! Settings → Messages; the changed text goes in
//! `<config dir>/prompts/<id>.md`, and the default is used again when that
//! file is removed.
//!
//! The templates use Jinja syntax (minijinja): `{{ name }}` for a value,
//! `{% if %}`, `{% for %}`, and `{% include "<id>" %}` for another template.
//! After the render, runs of blank lines become one blank line, so a part
//! that is empty leaves no gap.

use minijinja::{Environment, UndefinedBehavior};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;

/// A message template: its id (the file name), where Settings shows it, and
/// the values it gets.
pub struct Def {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    pub vars: &'static [(&'static str, &'static str)],
    pub default: &'static str,
}

macro_rules! defs {
    ($( $id:literal, $group:literal, $title:literal, $help:literal, [$( $v:literal => $vh:literal ),* $(,)?] ;)*) => {
        pub const DEFS: &[Def] = &[$(
            Def {
                id: $id,
                group: $group,
                title: $title,
                help: $help,
                vars: &[$(($v, $vh)),*],
                default: include_str!(concat!("../defaults/prompts/", $id, ".md")),
            },
        )*];
    };
}

defs! {
    "ticket", "Ticket", "The ticket", "How a ticket shows in a message: the {{ticket}} placeholder of the prompts, and the ticket part of the finding review and the stand-in.",
        ["key" => "The ticket key.", "summary" => "The title.", "url" => "The link to the ticket.", "local" => "True for a local task (not in Jira).",
         "type" => "The issue type.", "priority" => "The priority.", "project" => "The Jira project name.",
         "description" => "The description (cut at the limit in defaults.json).",
         "comments" => "The newest comments: a list with author, date and body."];
    "commit-rules", "Developer", "Commit rules", "The commit rules in the developer's first message. The two branch templates include it.",
        ["key" => "The ticket key.", "attribution" => "True when Settings → Git allows attribution lines."];
    "implement-in-project", "Developer", "Branch rules: in a project", "Added after the developer prompt when the user chose the T3 Code project: T3 Code made the worktree.",
        ["key" => "The ticket key.", "branch" => "The new branch.", "attribution" => "True when attribution lines are allowed."];
    "implement-find-repo", "Developer", "Branch rules: find the repository", "Added after the developer prompt when the agent must find the repository.",
        ["key" => "The ticket key.", "branch" => "The new branch.", "attribution" => "True when attribution lines are allowed.",
         "project_key" => "The Jira project key. Empty for a local task.", "project_name" => "The Jira project name."];
    "qa-implementation", "QA", "Where the change is", "The {{implementation}} placeholder of the QA prompt.",
        ["branch" => "The developer's branch.", "base_branch" => "The branch it started from.",
         "repository" => "The main checkout, when QA makes its own worktree. Else empty.",
         "worktree" => "The developer's worktree.", "developer_summary" => "The developer's summary."];
    "qa-previous-findings", "QA", "The last round's findings", "The {{previous_findings}} placeholder of the QA prompt. Empty in round 1.",
        ["round" => "The QA round number.", "findings" => "The last round's findings (text, requirement, evidence, reply, dismissed).",
         "last_reviewed" => "The commit that the last round reviewed. Can be empty."];
    "qa-report", "QA", "QA report rules", "Added after the QA prompt: what a blocker is, and what to report.", [];
    "findings-list", "QA", "Findings list", "A numbered list of findings. Other templates include it.",
        ["items" => "The findings.", "with_reply" => "True to show the developer's reply or the user's decision."];
    "findings", "Fixes", "QA findings to the developer", "Sends the blockers of a failed QA round back to the developer.",
        ["key" => "The ticket key.", "round" => "The QA round.", "summary" => "The QA summary.", "findings" => "The findings that go back.",
         "branch" => "The branch.", "push" => "True when the merge request is open, so the developer pushes too."];
    "fix-pipeline", "Fixes", "Fix the pipeline", "Asks the developer to fix a failed merge request pipeline.",
        ["key" => "The ticket key.", "iid" => "The merge request number.", "url" => "The pipeline link.", "branch" => "The branch.",
         "jobs" => "The failed jobs: name, stage, url and the end of the log."];
    "fix-conflicts", "Fixes", "Fix the merge conflicts", "Asks the developer to rebase and resolve the merge conflicts.",
        ["key" => "The ticket key.", "iid" => "The merge request number.", "url" => "The merge request link.", "branch" => "The branch.",
         "target" => "The target branch."];
    "finding-review", "QA", "Finding review", "The message for the finding reviewer: it checks each QA blocker before it goes back.",
        ["ticket" => "The ticket (the ticket template).", "round" => "The QA round.", "qa_summary" => "The QA summary.",
         "findings" => "The findings to decide (also repeat_of).", "previous" => "The last round's findings.",
         "has_replies" => "True when the developer replied to the last round."];
    "standin", "Questions", "Stand-in", "The message for the stand-in agent, which answers an agent's question when it is sure.",
        ["ticket" => "The ticket (the ticket template).", "asker" => "\"developer agent\" or \"QA agent\".", "question" => "The question.",
         "summary" => "The work so far.", "worktree" => "The agent's checkout.", "branch" => "Its branch."];
    "answer", "Questions", "Answer to an agent", "Sends the user's answer to a waiting agent.", ["text" => "The answer."];
    "comment", "Questions", "Comment to the developer", "Sends a ticket comment to the developer as more work.",
        ["key" => "The ticket key.", "author" => "The comment's author.", "text" => "The comment.", "quoted" => "The comment with \"> \" before each line."];
    "recovery", "Questions", "Ask for the report", "Asks an agent that ended without its report to give it now.",
        ["key" => "The ticket key.", "qa" => "True for a QA agent.", "remote" => "True for a coordinator."];
    "pull-request", "Fixes", "Open a pull request", "Asks the developer to push and open a pull request (projects without GitLab).", ["key" => "The ticket key."];
    "push", "Fixes", "Push the branch", "Asks the developer to push its branch, so Prompt Factory can open the merge request.",
        ["key" => "The ticket key.", "branch" => "The branch.", "repository" => "The main checkout. Can be empty.",
         "qa" => "\"passed\", \"draft\" (before QA) or empty (a board with no QA).", "remote" => "True for a coordinator.", "schema" => "The output schema (for a coordinator)."];
    "jira-pass", "Jira comments", "QA passed", "The Jira comment when QA passes. Leave it empty to post no comment.",
        ["credit" => "True when Settings → Git allows credit lines.", "round" => "The QA round.", "qa_summary" => "The QA summary.",
         "branch" => "The branch.", "impl_link" => "The developer thread link.", "qa_link" => "The QA thread link."];
    "jira-done", "Jira comments", "Marked done", "The Jira comment when the user marks a ticket done. Leave it empty to post no comment.",
        ["credit" => "True when credit lines are allowed.", "round" => "The QA rounds.", "branch" => "The branch.",
         "impl_link" => "The developer thread link.", "notes" => "The open QA notes."];
    "jira-no-change", "Jira comments", "Done, no change", "The Jira comment when the user marks done a ticket that needed no change. Leave it empty to post no comment.",
        ["credit" => "True when credit lines are allowed.", "summary" => "The developer's summary.", "impl_link" => "The developer thread link."];
    "action", "Actions and stages", "Action message", "Wraps the prompt of a custom agent action.",
        ["prompt" => "The action's prompt, with its placeholders filled.", "prompt_names_ticket" => "True when the prompt has {{ticket}} or {{key}}.",
         "key" => "The ticket key.", "summary" => "The title.", "url" => "The link.", "work" => "Where the ticket's work is: label and value.",
         "answers" => "The answers block.", "readiness" => "True for a readiness check."];
    "readiness", "Actions and stages", "Readiness check", "Added to an action that is a readiness check.", [];
    "answers", "Actions and stages", "Answers from the user", "The user's answers to an earlier readiness check.",
        ["answers" => "A list of question and answer."];
    "earlier-findings", "Actions and stages", "Earlier findings", "The results of earlier actions, for the developer.",
        ["items" => "A list of name, date and detail."];
    "stage", "Actions and stages", "Stage message", "Wraps the prompt of a stage.",
        ["prompt" => "The stage's prompt, with its placeholders filled.", "prompt_names_ticket" => "True when the prompt has {{ticket}} or {{key}}.",
         "key" => "The card key.", "summary" => "The title.", "url" => "The link.",
         "has_mr" => "True when the card has a merge request.",
         "mr" => "The merge request: iid, title, url, project, author, source_branch, target_branch, target, state, pipeline, clone_url.",
         "workspace" => "none, repository, branch, mergeRequest or ticket.", "project" => "The T3 Code project name.", "branch" => "The branch.",
         "work" => "Where the ticket's work is: label and value.", "earlier" => "Earlier stages: name, outcome, summary, fields.",
         "answers" => "The answers block.", "outcomes" => "The outcomes: name and when.", "has_fields" => "True when the stage has result fields."];
    "coordinator", "Linked machines", "Coordinator", "The first message for a coordinator that runs an agent on a linked machine.",
        ["kind" => "developer, qa or action.", "key" => "The ticket key.", "env_id" => "The environment id.", "env_label" => "The environment name.",
         "title" => "The thread title there.", "harness" => "provider, model and selection (JSON).", "project_key" => "The Jira project key.",
         "project_name" => "The Jira project name.", "project_id" => "The T3 project id there, when known.", "branch" => "The new branch (developer).",
         "impl_branch" => "The developer's branch (QA).", "qa_branch" => "The QA branch (QA).", "schema" => "The output schema.", "message" => "The agent's message."];
    "harnesses-scout", "Linked machines", "Read the harnesses", "Asks an agent to read the harnesses of a linked machine.",
        ["env_id" => "The environment id.", "env_label" => "The environment name."];
    "optimize", "Tools", "Optimize", "The message for the Optimize agent (Stats).",
        ["settings" => "The agent settings now.", "implement_template" => "The developer prompt now.", "qa_template" => "The QA prompt now.",
         "body" => "The digest of the tasks and the logs."];
    "board-draft", "Tools", "New board from a description", "The message for the agent that writes a board file.",
        ["description" => "The user's description.", "jira" => "True when Jira is connected.", "projects" => "The projects, in words.",
         "statuses" => "The Jira statuses: name and category.", "gitlab" => "True when GitLab is connected.", "boards" => "The board names.",
         "actions" => "The custom actions: id, name and kind.", "guide" => "The board guide."];
    "board-draft-change", "Tools", "Change the board draft", "Asks the board agent for a change.", ["text" => "The user's request."];
    "board-draft-fix", "Tools", "Fix the board draft", "Asks the board agent to fix a file that cannot be imported.", ["error" => "The import error."];
}

pub fn def(id: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.id == id)
}

/// Where the user's templates are. None in tests: they use the defaults only.
fn user_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::app_config_dir().join("prompts"))
}

fn user_file(id: &str) -> Option<PathBuf> {
    user_dir().map(|d| d.join(format!("{id}.md")))
}

/// The user's text of the template, if the user changed it.
fn user_text(id: &str) -> Option<String> {
    std::fs::read_to_string(user_file(id)?).ok()
}

/// The text that is used now: the user's, else the default.
pub fn source(id: &str) -> String {
    let default = def(id).map(|d| d.default).unwrap_or_default();
    user_text(id).unwrap_or_else(|| default.to_string())
}

/// An environment that loads the templates by id. `user`: with the user's
/// changes; else the defaults only.
fn env(user: bool) -> Environment<'static> {
    let mut env = Environment::new();
    env.set_trim_blocks(true);
    env.set_lstrip_blocks(true);
    env.set_keep_trailing_newline(true);
    env.set_undefined_behavior(UndefinedBehavior::Lenient);
    env.set_auto_escape_callback(|_| minijinja::AutoEscape::None);
    env.set_loader(move |name| {
        let Some(d) = def(name) else { return Ok(None) };
        Ok(Some(if user { source(name) } else { d.default.to_string() }))
    });
    env
}

/// The message from the template `id` with these values. When the user's
/// template has an error, the error goes in the debug log and the default is
/// used, so a bad edit cannot stop the work.
pub fn render(id: &str, ctx: Value) -> String {
    let try_render = |user: bool| -> Result<String, minijinja::Error> {
        let env = env(user);
        let t = env.get_template(id)?;
        t.render(&ctx)
    };
    let text = match try_render(true) {
        Ok(t) => t,
        Err(e) => {
            crate::debug::log("templates", &format!("{id}: {e:#}. The default is used."));
            try_render(false).unwrap_or_default()
        }
    };
    tidy(&text)
}

/// Trims the line ends, makes each run of blank lines one blank line, and
/// trims the start and the end. The text ends in a newline, unless it is empty.
pub fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    let t = out.trim();
    if t.is_empty() { String::new() } else { format!("{t}\n") }
}

/// Checks the syntax of a template text. The error says where the problem is.
pub fn check(text: &str) -> Result<(), String> {
    let env = env(true);
    env.template_from_str(text).map(|_| ()).map_err(|e| {
        let mut s = e.to_string();
        if let Some(i) = s.find(" (in <string>") {
            s.truncate(i);
        }
        if let Some(line) = e.line() {
            s = format!("Line {line}: {s}");
        }
        s
    })
}

/// A template for Settings → Messages.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    pub vars: Vec<Var>,
    pub text: String,
    pub default: &'static str,
    pub edited: bool,
    /// The syntax error of the user's text. Empty when it is good.
    pub error: String,
}

#[derive(Serialize)]
pub struct Var {
    pub name: &'static str,
    pub help: &'static str,
}

pub fn list() -> Vec<Info> {
    DEFS.iter()
        .map(|d| {
            let user = user_text(d.id);
            let text = user.clone().unwrap_or_else(|| d.default.to_string());
            Info {
                id: d.id,
                group: d.group,
                title: d.title,
                help: d.help,
                vars: d.vars.iter().map(|(name, help)| Var { name, help }).collect(),
                error: if user.is_some() { check(&text).err().unwrap_or_default() } else { String::new() },
                edited: user.is_some(),
                text,
                default: d.default,
            }
        })
        .collect()
}

/// Saves the user's text. A text equal to the default removes the user's file.
pub fn save(id: &str, text: &str) -> anyhow::Result<()> {
    let d = def(id).ok_or_else(|| anyhow::anyhow!("There is no message template \"{id}\"."))?;
    if text.trim() == d.default.trim() {
        return reset(id);
    }
    check(text).map_err(anyhow::Error::msg)?;
    let path = user_file(id).ok_or_else(|| anyhow::anyhow!("No config folder."))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}

/// Removes the user's text, so the default is used again.
pub fn reset(id: &str) -> anyhow::Result<()> {
    if let Some(path) = user_file(id)
        && path.exists()
    {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// The folder of the user's templates, for the "Open folder" button.
pub fn folder() -> PathBuf {
    user_dir().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_default_parses_and_renders() {
        for d in DEFS {
            check(d.default).unwrap_or_else(|e| panic!("{}: {e}", d.id));
            // With no values, a template renders (lenient) and has no "{%".
            let out = render(d.id, json!({}));
            assert!(!out.contains("{%") && !out.contains("\n\n\n"), "{}: {out}", d.id);
        }
        // Each default file has a definition.
        let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/defaults/prompts")).unwrap();
        for f in files {
            let name = f.unwrap().file_name().to_string_lossy().trim_end_matches(".md").to_string();
            assert!(def(&name).is_some(), "no definition for {name}");
        }
    }

    #[test]
    fn tidy_and_errors() {
        assert_eq!(tidy("\n\na  \n\n\n\nb\n\n"), "a\n\nb\n");
        assert_eq!(tidy("  \n"), "");
        assert!(check("{% if x %}").is_err());
        assert!(check("{{ x }} and {% include \"commit-rules\" %}").is_ok());
    }
}
