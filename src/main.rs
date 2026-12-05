// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod config;
mod engine;
mod files;
mod gitlab;
mod jira;
mod prompts;
mod t3;

use config::{BoardFilter, Config};
use engine::{DispatchRequest, Draft, S, Shared, Snapshot};
use std::sync::Arc;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
fn get_state(sh: State<'_, S>) -> Snapshot {
    sh.snapshot()
}

#[tauri::command]
async fn connect_jira(
    sh: State<'_, S>,
    site: String,
    email: String,
    token: String,
) -> Res<Snapshot> {
    engine::connect(&sh, &site, &email, &token)
        .await
        .map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
fn disconnect_jira(sh: State<'_, S>) -> Snapshot {
    engine::disconnect(&sh);
    sh.snapshot()
}

#[tauri::command]
async fn refresh(sh: State<'_, S>) -> Res<Snapshot> {
    engine::sync(&sh).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn save_settings(sh: State<'_, S>, config: Config) -> Res<Snapshot> {
    let jql_changed;
    {
        let mut cur = sh.config.lock().unwrap();
        jql_changed = cur.jql != config.jql;
        // The Jira and GitLab connections and the board filter have their own commands.
        // So do the harnesses chosen per linked environment (start dialog).
        let (jira, gitlab, filter, remote) = (
            cur.jira.clone(),
            cur.gitlab.clone(),
            cur.filter.clone(),
            cur.remote_agents.clone(),
        );
        // A deleted action's secret goes too.
        for gone in cur.actions.iter().filter(|a| !config.actions.iter().any(|b| b.id == a.id)) {
            config::delete_secret(config::Vault::Action, &gone.id);
        }
        *cur = config;
        cur.jira = jira;
        cur.gitlab = gitlab;
        cur.filter = filter;
        cur.remote_agents = remote;
        if cur.jql.trim().is_empty() {
            cur.jql = config::default_jql();
        }
        // A template equal to the default is saved as "default".
        let same = |a: &str, b: &str| a.trim() == b.trim();
        if same(&cur.prompts.implement, prompts::DEFAULT_IMPLEMENT) {
            cur.prompts.implement.clear();
        }
        if same(&cur.prompts.qa, prompts::DEFAULT_QA) {
            cur.prompts.qa.clear();
        }
        cur.normalize();
        cur.save().map_err(err)?;
    }
    if jql_changed && sh.jira.lock().unwrap().is_some() {
        engine::sync(&sh).await.map_err(err)?;
    }
    sh.emit();
    Ok(sh.snapshot())
}

#[tauri::command]
fn list_projects(sh: State<'_, S>) -> Res<Vec<t3::Project>> {
    sh.t3.projects().map_err(err)
}

#[tauri::command]
async fn list_branches(sh: State<'_, S>, root: String) -> Res<t3::Branches> {
    sh.t3.branches(&root).await.map_err(err)
}

#[tauri::command]
fn list_harnesses(sh: State<'_, S>) -> Vec<t3::HarnessInfo> {
    sh.t3.harnesses()
}

#[tauri::command]
fn t3_theme(sh: State<'_, S>) -> serde_json::Value {
    sh.t3.theme()
}

#[tauri::command]
async fn jira_statuses(sh: State<'_, S>) -> Res<Vec<jira::StatusInfo>> {
    let jira = sh.jira().map_err(err)?;
    let mut keys: Vec<String> = sh
        .tickets
        .lock()
        .unwrap()
        .iter()
        .map(|t| t.project_key.clone())
        .collect();
    keys.sort();
    keys.dedup();
    jira.statuses(&keys).await.map_err(err)
}

#[tauri::command]
async fn draft_dispatch(sh: State<'_, S>, key: String) -> Res<Draft> {
    engine::draft(&sh, &key).await.map_err(err)
}

#[tauri::command]
async fn dispatch(sh: State<'_, S>, req: DispatchRequest) -> Res<Snapshot> {
    engine::dispatch(&sh, req).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn answer_agent(sh: State<'_, S>, key: String, text: String) -> Res<Snapshot> {
    engine::answer(&sh, &key, &text).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn ticket_details(sh: State<'_, S>, key: String) -> Res<jira::Details> {
    let d = sh.jira().map_err(err)?.details(&key).await.map_err(err)?;
    files::remember(&d.attachments);
    Ok(d)
}

#[tauri::command]
async fn add_comment(
    sh: State<'_, S>,
    key: String,
    text: String,
    reply_to: Option<jira::Mention>,
) -> Res<jira::Comment> {
    if text.trim().is_empty() {
        return Err("Write a comment first.".into());
    }
    let jira = sh.jira().map_err(err)?;
    jira.post_comment(&key, text.trim(), reply_to.as_ref())
        .await
        .map_err(err)
}

#[tauri::command]
async fn delete_comment(sh: State<'_, S>, key: String, id: String) -> Res<()> {
    let jira = sh.jira().map_err(err)?;
    jira.delete_comment(&key, &id).await.map_err(err)
}

#[tauri::command]
async fn forward_comment(sh: State<'_, S>, key: String, author: String, text: String) -> Res<Snapshot> {
    engine::forward_comment(&sh, &key, &author, &text)
        .await
        .map_err(err)?;
    Ok(sh.snapshot())
}

/// Opens an attachment in its own app. Files that run code open their folder instead.
#[tauri::command]
async fn open_attachment(app: tauri::AppHandle, sh: State<'_, S>, id: String) -> Res<String> {
    let jira = sh.jira().map_err(err)?;
    let (path, safe) = files::local_copy(&jira, &id).await.map_err(err)?;
    let target = if safe { path.clone() } else { path.parent().map(|p| p.to_path_buf()).unwrap_or(path.clone()) };
    app.opener()
        .open_path(target.to_string_lossy(), None::<&str>)
        .map_err(err)?;
    Ok(if safe { "opened".into() } else { "folder".into() })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaceholderInfo {
    name: &'static str,
    help: &'static str,
    qa_only: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PromptDefaults {
    implement: &'static str,
    qa: &'static str,
    placeholders: Vec<PlaceholderInfo>,
}

/// The default templates and the placeholders, for Settings → Prompts.
#[tauri::command]
fn prompt_defaults() -> PromptDefaults {
    PromptDefaults {
        implement: prompts::DEFAULT_IMPLEMENT,
        qa: prompts::DEFAULT_QA,
        placeholders: prompts::PLACEHOLDERS
            .iter()
            .map(|p| PlaceholderInfo { name: p.name, help: p.help, qa_only: p.qa_only })
            .collect(),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PromptPreview {
    /// The template with a real ticket in it.
    body: String,
    /// What Handoff adds after it.
    fixed: String,
}

/// A template with a real ticket in it, and the fixed part after it. The QA
/// preview uses example values for the branch and the developer's summary.
#[tauri::command]
async fn preview_prompt(sh: State<'_, S>, kind: String, template: String, key: String) -> Res<PromptPreview> {
    let jira = sh.jira().map_err(err)?;
    let ticket = jira.issue(&key).await.map_err(err)?;
    let comments = jira.comments(&key, 5).await.unwrap_or_default();
    let branch = prompts::branch_name(&ticket.key, &ticket.summary);
    if kind == "qa" {
        let findings = [prompts::Finding {
            text: "(Example) The empty state does not show when a filter hides all results.".into(),
            severity: "blocker".into(),
            requirement: "(Example) Show the empty state when there are no results.".into(),
            evidence: "(Example) Filter by a label that no item has: the list is blank.".into(),
            reply: "fixed".into(),
            ..Default::default()
        }];
        let ctx = prompts::QaContext {
            ticket: &ticket,
            comments: &comments,
            impl_branch: &branch,
            base_branch: "origin/main",
            impl_worktree: "",
            impl_summary: "(Example) Added the change and a test. All tests pass.",
            round: 2,
            previous_findings: &findings,
            last_reviewed: "(example SHA)",
            own_worktree_from: "",
        };
        let full = prompts::qa_prompt(&ctx, &template);
        let body = full.strip_suffix(prompts::QA_REPORT).unwrap_or(&full).to_string();
        return Ok(PromptPreview { body, fixed: prompts::QA_REPORT.trim().to_string() });
    }
    Ok(PromptPreview {
        body: prompts::implement_brief(&ticket, &comments, &template),
        fixed: prompts::workflow_find_repo(&ticket.key, &ticket.project_key, &ticket.project_name, &branch)
            .trim()
            .to_string(),
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: &'static str,
    /// Unix seconds.
    built: u64,
    commit: &'static str,
    profile: &'static str,
    tauri: &'static str,
    platform: String,
    data_dir: String,
    cache_dir: String,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        built: env!("HANDOFF_BUILT").parse().unwrap_or(0),
        commit: env!("HANDOFF_COMMIT"),
        profile: if cfg!(debug_assertions) { "debug" } else { "release" },
        tauri: tauri::VERSION,
        platform: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        data_dir: config::app_data_dir().to_string_lossy().into(),
        cache_dir: dirs::cache_dir()
            .map(|d| d.join("handoff").to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

#[tauri::command]
async fn move_ticket(sh: State<'_, S>, key: String, lane: String) -> Res<Snapshot> {
    engine::enter_lane(&sh, &key, &lane).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// Runs a custom action for the ticket now (ticket panel ⋯ menu).
#[tauri::command]
fn run_action(sh: State<'_, S>, key: String, action: String) -> Res<Snapshot> {
    actions::run_by_hand(&sh, &key, &action).map_err(err)?;
    Ok(sh.snapshot())
}

/// Saves the user's answers to a readiness check's questions (ticket panel).
#[tauri::command]
async fn answer_questions(
    sh: State<'_, S>,
    key: String,
    run_id: String,
    answers: Vec<String>,
    check_again: bool,
    to_jira: bool,
) -> Res<Snapshot> {
    actions::answer(&sh, &key, &run_id, answers, check_again, to_jira).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ActionInfo {
    /// Placeholders for agent prompts, webhook bodies and comments.
    placeholders: Vec<PlaceholderInfo>,
    /// Environment variables of shell commands.
    shell_vars: &'static [&'static str],
    /// Actions that have a secret header value saved.
    secrets: Vec<String>,
}

/// What Settings → Actions shows next to the editors.
#[tauri::command]
fn action_info(sh: State<'_, S>) -> ActionInfo {
    let mut placeholders: Vec<PlaceholderInfo> = prompts::PLACEHOLDERS
        .iter()
        .filter(|p| !p.qa_only)
        .map(|p| PlaceholderInfo { name: p.name, help: p.help, qa_only: false })
        .collect();
    placeholders.extend(actions::PLACEHOLDERS.iter().map(|(name, help)| PlaceholderInfo { name, help, qa_only: false }));
    let secrets = sh
        .config()
        .actions
        .iter()
        .filter(|a| !a.secret_header.is_empty() && config::load_secret(config::Vault::Action, &a.id).is_some())
        .map(|a| a.id.clone())
        .collect();
    ActionInfo { placeholders, shell_vars: actions::SHELL_VARS, secrets }
}

/// Saves (or, with an empty value, deletes) the secret header value of a webhook action.
#[tauri::command]
fn set_action_secret(id: String, value: String) -> Res<()> {
    if value.trim().is_empty() {
        config::delete_secret(config::Vault::Action, &id);
        Ok(())
    } else {
        config::store_secret(config::Vault::Action, &id, value.trim()).map_err(err)
    }
}

#[tauri::command]
async fn start_qa(sh: State<'_, S>, key: String) -> Res<Snapshot> {
    engine::start_qa(&sh, &key).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn retry_run(sh: State<'_, S>, key: String) -> Res<Snapshot> {
    engine::retry(&sh, &key).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// The user dismisses a QA finding with a reason, or takes it back (no reason).
#[tauri::command]
fn dismiss_finding(sh: State<'_, S>, key: String, index: usize, reason: Option<String>) -> Res<Snapshot> {
    engine::dismiss_finding(&sh, &key, index, reason).map_err(err)?;
    Ok(sh.snapshot())
}

/// Merge, rebase, merge train and more on the ticket's merge request.
#[tauri::command]
async fn mr_action(sh: State<'_, S>, key: String, action: String) -> Res<Snapshot> {
    engine::mr_action(&sh, &key, &action).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// The developer agent fixes the merge request's pipeline or conflicts.
#[tauri::command]
async fn fix_mr(sh: State<'_, S>, key: String, what: String) -> Res<Snapshot> {
    engine::fix_mr(&sh, &key, &what).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// The user says the ticket is done: no more QA rounds.
#[tauri::command]
async fn mark_done(sh: State<'_, S>, key: String) -> Res<Snapshot> {
    engine::mark_done(&sh, &key).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
fn forget_run(sh: State<'_, S>, key: String) -> Snapshot {
    sh.remove_run(&key);
    sh.snapshot()
}

#[tauri::command]
async fn set_filter(sh: State<'_, S>, filter: BoardFilter) -> Res<Snapshot> {
    engine::set_filter(&sh, filter).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn connect_gitlab(sh: State<'_, S>, url: String, token: String) -> Res<Snapshot> {
    engine::connect_gitlab(&sh, &url, &token)
        .await
        .map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
fn disconnect_gitlab(sh: State<'_, S>) -> Snapshot {
    engine::disconnect_gitlab(&sh);
    sh.snapshot()
}

#[tauri::command]
async fn open_mr(sh: State<'_, S>, key: String) -> Res<Snapshot> {
    engine::open_mr(&sh, &key).await.map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn list_environments(sh: State<'_, S>) -> Res<Vec<t3::Environment>> {
    sh.t3.environments().await.map_err(err)
}

/// Harness lists of linked environments that were read before.
#[tauri::command]
fn cached_environment_harnesses() -> std::collections::BTreeMap<String, t3::EnvHarnesses> {
    t3::cached_env_harnesses()
}

/// One reader at a time, so two dialogs do not start two scout agents.
static SCOUT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The harnesses of a linked environment. Uses the cache unless `refresh`.
#[tauri::command]
async fn environment_harnesses(
    sh: State<'_, S>,
    id: String,
    refresh: bool,
) -> Res<t3::EnvHarnesses> {
    let asked = chrono::Utc::now();
    let _one = SCOUT.lock().await;
    if let Some(c) = t3::cached_env_harness(&id) {
        // A read that finished while this call waited counts as fresh.
        let newer = chrono::DateTime::parse_from_rfc3339(&c.fetched_at).is_ok_and(|t| t > asked);
        if !refresh || newer {
            return Ok(c);
        }
    }
    let env = sh
        .t3
        .environments()
        .await
        .map_err(err)?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or("That environment is not linked any more.")?;
    let label = if env.label.is_empty() { env.id.clone() } else { env.label };
    let scout = sh.config.lock().unwrap().agents.coordinator.clone();
    sh.t3
        .discover_env_harnesses(&id, &label, &scout)
        .await
        .map_err(err)
}

#[tauri::command]
async fn link_environment(
    sh: State<'_, S>,
    url: String,
    code: String,
    access: String,
) -> Res<String> {
    const ACCESS: [&str; 5] = [
        "read-only",
        "approval-required",
        "auto-accept-edits",
        "auto",
        "full-access",
    ];
    if !ACCESS.contains(&access.as_str()) {
        return Err("Unknown access level.".into());
    }
    sh.t3
        .link_environment(&url, &code, &access)
        .await
        .map_err(err)
}

#[tauri::command]
async fn unlink_environment(sh: State<'_, S>, id: String) -> Res<String> {
    sh.t3.unlink_environment(&id).await.map_err(err)
}

#[tauri::command]
fn open_url(app: tauri::AppHandle, url: String) -> Res<()> {
    // A T3 thread link from an agent: open it through T3's hosted link.
    let url = if url.contains("t3-thread://") {
        engine::thread_url(&url, "", "")
    } else {
        url
    };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only web links can be opened.".into());
    }
    // A T3 thread: open it in the T3 Code app. The web link is the fallback
    // when no app takes the t3code:// scheme.
    if let Some(link) = engine::thread_app_link(&url)
        && t3_app_takes_links()
        && app.opener().open_url(link, None::<&str>).is_ok()
    {
        return Ok(());
    }
    app.opener().open_url(url, None::<&str>).map_err(err)
}

/// True when an app takes `t3code://` links. The opener only starts the
/// system launcher, so it cannot tell when no app takes the link. On Linux
/// ask xdg-mime; elsewhere the T3 Code app registers the scheme when installed.
fn t3_app_takes_links() -> bool {
    if cfg!(target_os = "linux") {
        std::process::Command::new("xdg-mime")
            .args(["query", "default", "x-scheme-handler/t3code"])
            .output()
            .is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
    } else {
        true
    }
}

/// Opens a local folder (an agent's worktree) in the file manager.
#[tauri::command]
fn open_path(app: tauri::AppHandle, path: String) -> Res<()> {
    let p = std::path::Path::new(&path);
    if !p.is_absolute() || !p.is_dir() {
        return Err(format!("The folder {path} does not exist on this machine."));
    }
    app.opener().open_path(path, None::<&str>).map_err(err)
}

/// "(2) Handoff" when tickets wait for the user; the task bar shows it.
#[tauri::command]
fn set_attention(app: tauri::AppHandle, count: u32, urgent: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_title(&if count > 0 {
            format!("({count}) Handoff")
        } else {
            "Handoff".into()
        });
        if urgent && !w.is_focused().unwrap_or(true) {
            let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
    }
}

/// A desktop notification. A click on it shows the window and opens the
/// ticket (event `open-ticket`). Linux: libnotify's notify-send.
#[tauri::command]
fn notify(app: tauri::AppHandle, key: String, title: String, body: String) {
    tauri::async_runtime::spawn(async move {
        let out = tokio::process::Command::new("notify-send")
            .args([
                "--app-name=Handoff",
                "--icon=dialog-information",
                "--action=default=Open ticket",
                "--wait",
                &title,
                &body,
            ])
            .output()
            .await;
        let Ok(out) = out else { return };
        if String::from_utf8_lossy(&out.stdout).trim() == "default"
            && let Some(w) = app.get_webview_window("main")
        {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            use tauri::Emitter;
            let _ = w.emit("open-ticket", key);
        }
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        // Jira attachments for <img>: the backend adds the Jira credentials (see files.rs).
        .register_asynchronous_uri_scheme_protocol("jira-file", |ctx, request, responder| {
            let sh: S = ctx.app_handle().state::<S>().inner().clone();
            let path = request.uri().path().to_string();
            tauri::async_runtime::spawn(async move {
                responder.respond(files::respond(sh.jira(), &path).await);
            });
        })
        .setup(|app| {
            let shared: S = Arc::new(Shared::new(app.handle().clone()));
            app.manage(shared.clone());
            engine::start_loops(shared);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            prompt_defaults,
            preview_prompt,
            app_info,
            ticket_details,
            add_comment,
            delete_comment,
            forward_comment,
            open_attachment,
            open_path,
            set_attention,
            notify,
            connect_jira,
            disconnect_jira,
            refresh,
            save_settings,
            list_projects,
            list_branches,
            list_harnesses,
            t3_theme,
            jira_statuses,
            draft_dispatch,
            dispatch,
            answer_agent,
            move_ticket,
            run_action,
            answer_questions,
            action_info,
            set_action_secret,
            start_qa,
            retry_run,
            mark_done,
            dismiss_finding,
            mr_action,
            fix_mr,
            forget_run,
            set_filter,
            connect_gitlab,
            disconnect_gitlab,
            open_mr,
            list_environments,
            cached_environment_harnesses,
            environment_harnesses,
            link_environment,
            unlink_environment,
            open_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Handoff");
}
