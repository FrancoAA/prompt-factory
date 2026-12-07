// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod autopilot;
mod boardfile;
mod boarddraft;
mod config;
mod debug;
mod engine;
mod files;
mod gitlab;
mod jira;
mod prompts;
mod setup;
mod effects;
mod sources;
mod stages;
mod stats;
mod store;
mod tasks;
mod t3;
mod themes;
mod web;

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
    // With no Jira there is nothing to load: the local tasks are in memory.
    if sh.jira.lock().unwrap().is_some() {
        engine::sync(&sh).await.map_err(err)?;
    }
    Ok(sh.snapshot())
}

/// The theme files in the theme folders (Settings → Appearance).
#[tauri::command]
fn list_themes(sh: State<'_, S>) -> themes::ThemeList {
    themes::list(&sh.t3.userdata())
}

/// Opens the user's theme folder in the file manager.
#[tauri::command]
fn open_themes_folder(app: tauri::AppHandle) -> Res<()> {
    let dir = themes::user_dir();
    std::fs::create_dir_all(&dir).map_err(err)?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(err)
}

/// The interface size of the desktop app: the webview zoom (Settings → Appearance).
#[tauri::command]
fn set_zoom(app: tauri::AppHandle, scale: f64) -> Res<()> {
    let Some(w) = app.get_webview_window("main") else { return Ok(()) };
    w.set_zoom(scale.clamp(0.7, 1.3)).map_err(err)
}

#[tauri::command]
async fn save_settings(sh: State<'_, S>, config: Config) -> Res<Snapshot> {
    let mut config = config;
    config.appearance = config.appearance.clean();
    let jql_changed;
    let sources_changed;
    let autopilot_changed;
    let first;
    let old_lanes;
    {
        let mut cur = sh.config.lock().unwrap();
        old_lanes = cur.boards.iter().map(|b| (b.id.clone(), b.lanes.iter().map(|l| l.id.clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
        // A new board, a board that is gone, or a changed JQL: read Jira again.
        let jqls = |c: &Config| c.boards.iter().map(|b| (b.id.clone(), b.jql.trim().to_string())).collect::<Vec<_>>();
        jql_changed = jqls(&cur) != jqls(&config);
        let sources = |c: &Config| c.boards.iter().map(|b| (b.id.clone(), b.sources.clone())).collect::<Vec<_>>();
        sources_changed = sources(&cur) != sources(&config);
        // Autopilot turned on or changed: its first step runs now, not in up to 30 s.
        let autopilots = |c: &Config| c.boards.iter().map(|b| (b.id.clone(), b.autopilot.clone())).collect::<Vec<_>>();
        autopilot_changed = autopilots(&cur) != autopilots(&config);
        // The Jira and GitLab connections and the board filters have their own commands.
        // So do the harnesses chosen per linked environment (start dialog).
        // Web access too (Settings → Web access applies at once).
        let (jira, gitlab, remote, web) = (cur.jira.clone(), cur.gitlab.clone(), cur.remote_agents.clone(), cur.web.clone());
        let filters: Vec<(String, config::BoardFilter)> = cur.boards.iter().map(|b| (b.id.clone(), b.filter.clone())).collect();
        // A deleted action's secret goes too.
        for gone in cur.actions.iter().filter(|a| !config.actions.iter().any(|b| b.id == a.id)) {
            config::delete_secret(config::Vault::Action, &gone.id);
        }
        *cur = config;
        cur.jira = jira;
        cur.gitlab = gitlab;
        for (id, f) in filters {
            if let Some(b) = cur.board_mut(&id) {
                b.filter = f;
            }
        }
        cur.remote_agents = remote;
        cur.web = web;
        cur.git.branch_prefix = prompts::clean_prefix(&cur.git.branch_prefix);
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
        first = cur.first_board();
    }
    // The runs of a board that is gone go to the first board.
    let ids: Vec<String> = sh.config().boards.iter().map(|b| b.id.clone()).collect();
    let moved: Vec<String> = sh.runs.lock().unwrap().values().filter(|r| !ids.contains(&r.board)).map(|r| r.key.clone()).collect();
    for key in moved {
        sh.update(&key, |r| r.board = first.clone());
    }
    tasks::fit_lanes(sh.inner(), &old_lanes);
    if sources_changed {
        let sh2 = sh.inner().clone();
        tauri::async_runtime::spawn(async move { sources::sync(&sh2).await });
    }
    // The settings are saved now. A sync that fails (Jira cannot be reached,
    // a JQL that Jira refuses) shows as "Jira sync failed" on the board; it
    // does not make the save look failed, which made a second click save twice.
    if jql_changed && sh.jira.lock().unwrap().is_some() {
        let _ = engine::sync(&sh).await;
    }
    if autopilot_changed {
        let sh2 = sh.inner().clone();
        tauri::async_runtime::spawn(async move { autopilot::tick(&sh2).await });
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
async fn jira_statuses(sh: State<'_, S>, board: Option<String>) -> Res<Vec<jira::StatusInfo>> {
    let jira = sh.jira().map_err(err)?;
    // The projects of the board's tickets (else of all tickets): other projects have other workflows.
    let on_board: Vec<String> = board
        .and_then(|b| sh.board_keys.lock().unwrap().get(&b).cloned())
        .unwrap_or_default();
    let tickets = sh.tickets.lock().unwrap().clone();
    let mine: Vec<&jira::Ticket> = tickets.iter().filter(|t| on_board.contains(&t.key)).collect();
    let pool: Vec<&jira::Ticket> = if mine.is_empty() { tickets.iter().collect() } else { mine };
    let mut keys: Vec<String> = pool.iter().map(|t| t.project_key.clone()).collect();
    keys.sort();
    keys.dedup();
    jira.statuses(&keys).await.map_err(err)
}

#[tauri::command]
async fn draft_dispatch(sh: State<'_, S>, key: String, board: Option<String>) -> Res<Draft> {
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    engine::draft(&sh, &board, &key).await.map_err(err)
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
    if sh.is_local(&key) {
        return tasks::details(&sh, &key).map_err(err);
    }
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
    if sh.is_local(&key) {
        return tasks::add_comment(&sh, &key, &text).map_err(err);
    }
    let jira = sh.jira().map_err(err)?;
    jira.post_comment(&key, text.trim(), reply_to.as_ref())
        .await
        .map_err(err)
}

#[tauri::command]
async fn delete_comment(sh: State<'_, S>, key: String, id: String) -> Res<()> {
    if sh.is_local(&key) {
        return tasks::delete_comment(&sh, &key, &id).map_err(err);
    }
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
    /// What Prompt Factory adds after it.
    fixed: String,
}

/// A template with a real ticket in it, and the fixed part after it. The QA
/// preview uses example values for the branch and the developer's summary.
#[tauri::command]
async fn preview_prompt(sh: State<'_, S>, kind: String, template: String, key: String) -> Res<PromptPreview> {
    let (ticket, comments) = engine::ticket_and_comments(&sh, &key).await.map_err(err)?;
    let git = sh.config().git;
    let branch = prompts::branch_name(&git.branch_prefix, &ticket.key, &ticket.summary);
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
        fixed: prompts::workflow_find_repo(&ticket.key, &ticket.project_key, &ticket.project_name, &branch, git.attribution)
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
        cache_dir: config::app_cache_dir()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

#[tauri::command]
async fn move_ticket(sh: State<'_, S>, key: String, lane: String, board: Option<String>) -> Res<Snapshot> {
    // When Jira does not follow, the card's `hold` says why.
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    engine::enter_lane(&sh, &board, &key, &lane).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// "Try Jira again" for a card that the board holds in a lane.
#[tauri::command]
async fn retry_hold(sh: State<'_, S>, key: String, board: Option<String>) -> Res<Snapshot> {
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    engine::retry_hold(&sh, &board, &key).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// The statuses Jira allows from the ticket's status, for "Set a Jira status…".
#[tauri::command]
async fn status_moves(sh: State<'_, S>, key: String, board: Option<String>) -> Res<Vec<engine::StatusMove>> {
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    engine::status_moves(&sh, &board, &key).await.map_err(err)
}

#[tauri::command]
async fn set_jira_status(sh: State<'_, S>, key: String, transition: String, board: Option<String>) -> Res<Snapshot> {
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    engine::set_jira_status(&sh, &board, &key, &transition).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// Turns the Jira status sync of one ticket off or on, on one board.
#[tauri::command]
async fn set_status_sync(sh: State<'_, S>, key: String, on: bool, board: Option<String>) -> Res<Snapshot> {
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    engine::set_status_sync(&sh, &board, &key, on).await.map_err(err)?;
    Ok(sh.snapshot())
}

/// Runs a custom action for the ticket now (ticket panel ⋯ menu).
#[tauri::command]
fn run_action(sh: State<'_, S>, key: String, action: String) -> Res<Snapshot> {
    actions::run_by_hand(&sh, &key, &action).map_err(err)?;
    Ok(sh.snapshot())
}

/// Runs a stage of the card's board by hand (ticket panel).
#[tauri::command]
fn run_stage(sh: State<'_, S>, key: String, stage: String, board: Option<String>) -> Res<Snapshot> {
    let board = board.unwrap_or_else(|| sh.board_of(&key));
    stages::run_by_hand(&sh, &board, &key, &stage).map_err(err)?;
    Ok(sh.snapshot())
}

/// The user handled a stage result that waited for them.
#[tauri::command]
fn stage_done(sh: State<'_, S>, id: String) -> Res<Snapshot> {
    stages::done(&sh, &id).map_err(err)?;
    Ok(sh.snapshot())
}

/// The board as a board file (JSON).
#[tauri::command]
fn board_export(sh: State<'_, S>, id: String) -> Res<String> {
    boardfile::export(&sh.config(), &id).map_err(err)
}

/// Saves the board file where the user chooses. None: the user closed the dialog.
#[tauri::command]
async fn board_export_save(app: tauri::AppHandle, sh: State<'_, S>, id: String) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let cfg = sh.config();
    let text = boardfile::export(&cfg, &id).map_err(err)?;
    let name = boardfile::file_name(&cfg.board(&id).name);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut d = app.dialog().file().set_title("Export the board").set_file_name(&name).add_filter("Board file", &["json"]);
    if let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) {
        d = d.set_directory(dir);
    }
    d.save_file(move |f| {
        let _ = tx.send(f.and_then(|f| f.into_path().ok()));
    });
    let Some(path) = rx.await.map_err(err)? else { return Ok(None) };
    std::fs::write(&path, text).map_err(err)?;
    Ok(Some(path.display().to_string()))
}

/// The text of a board file that the user chooses. None: the user closed the dialog.
#[tauri::command]
async fn board_file_pick(app: tauri::AppHandle) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut d = app.dialog().file().set_title("Import a board").add_filter("Board file", &["json"]);
    if let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) {
        d = d.set_directory(dir);
    }
    d.pick_file(move |f| {
        let _ = tx.send(f.and_then(|f| f.into_path().ok()));
    });
    let Some(path) = rx.await.map_err(err)? else { return Ok(None) };
    if std::fs::metadata(&path).map_err(err)?.len() > boardfile::MAX_BYTES as u64 {
        return Err("The file is too large for a board file.".into());
    }
    Ok(Some(std::fs::read_to_string(&path).map_err(|_| "Could not read the file as text.".to_string())?))
}

/// A board from a board file, made to fit these settings, with notes for the preview. Nothing is saved.
#[tauri::command]
fn board_import(sh: State<'_, S>, text: String) -> Res<boardfile::Imported> {
    boardfile::import(&sh.config(), &text).map_err(err)
}

/// A built-in template, as `board_import` gives it.
/// New board → Describe it: starts the agent (`change`: a change to the last draft).
#[tauri::command]
fn board_draft_start(sh: State<'_, S>, description: String, projects: Option<Vec<String>>, change: Option<bool>) -> Res<boarddraft::Draft> {
    boarddraft::start(&sh, description, projects.unwrap_or_default(), change.unwrap_or(false)).map_err(err)
}

#[tauri::command]
fn board_draft_state() -> boarddraft::Draft {
    boarddraft::state()
}

#[tauri::command]
fn board_draft_discard() -> Res<()> {
    boarddraft::discard().map_err(err)
}

#[tauri::command]
fn board_template(sh: State<'_, S>, id: String) -> Res<boardfile::Imported> {
    boardfile::template(&sh.config(), &id).map_err(err)
}

/// Sends the chosen items of a stage result's effect: merge request comments
/// or Jira issues. Items that fail stay in the effect's error.
#[tauri::command]
async fn stage_effect_send(sh: State<'_, S>, id: String, effect: String, items: Vec<usize>) -> Res<Snapshot> {
    effects::send(&sh, &id, &effect, &items).await.map_err(err)?;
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

/// "Use local tasks" on the first screen (setup step 5).
#[tauri::command]
fn use_without_jira(sh: State<'_, S>) -> Res<Snapshot> {
    engine::use_without_jira(&sh).map_err(err)?;
    Ok(sh.snapshot())
}

/// The key of the new local task.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    key: String,
    snapshot: Snapshot,
    /// What did not work after the ticket was made.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
}

#[tauri::command]
fn create_task(sh: State<'_, S>, fields: tasks::TaskFields) -> Res<Created> {
    let key = tasks::create(&sh, &fields).map_err(err)?;
    Ok(Created { key, problem: None, snapshot: sh.snapshot() })
}

#[tauri::command]
fn edit_task(sh: State<'_, S>, key: String, fields: tasks::TaskFields) -> Res<Snapshot> {
    tasks::edit(&sh, &key, &fields).map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
fn delete_task(sh: State<'_, S>, key: String) -> Res<Snapshot> {
    engine::delete_task(&sh, &key).map_err(err)?;
    Ok(sh.snapshot())
}

#[tauri::command]
async fn jira_projects(sh: State<'_, S>) -> Res<Vec<jira::JiraProject>> {
    sh.jira().map_err(err)?.projects().await.map_err(err)
}

#[tauri::command]
async fn jira_issue_types(sh: State<'_, S>, project: String) -> Res<Vec<jira::IssueType>> {
    sh.jira().map_err(err)?.issue_types(&project).await.map_err(err)
}

#[tauri::command]
async fn jira_create_fields(sh: State<'_, S>, project: String, issue_type: String) -> Res<jira::CreateScreen> {
    sh.jira().map_err(err)?.create_fields(&project, &issue_type).await.map_err(err)
}

#[tauri::command]
async fn create_jira_issue(sh: State<'_, S>, issue: jira::NewIssue) -> Res<Created> {
    let m = engine::create_jira_issue(&sh, &issue).await.map_err(err)?;
    Ok(Created { key: m.key, problem: m.problem, snapshot: sh.snapshot() })
}

#[tauri::command]
async fn task_to_jira(sh: State<'_, S>, key: String, issue: jira::NewIssue) -> Res<Created> {
    let m = engine::task_to_jira(&sh, &key, &issue).await.map_err(err)?;
    Ok(Created { key: m.key, problem: m.problem, snapshot: sh.snapshot() })
}

#[tauri::command]
async fn stats_data(sh: State<'_, S>) -> Res<stats::StatsData> {
    let sh = sh.inner().clone();
    tokio::task::spawn_blocking(move || stats::collect(&sh)).await.map_err(err)
}

#[tauri::command]
async fn stats_digest(sh: State<'_, S>, key: String, started: String) -> Res<stats::Digest> {
    let sh = sh.inner().clone();
    tokio::task::spawn_blocking(move || stats::digest(&sh, &key, &started)).await.map_err(err)?.map_err(err)
}

#[tauri::command]
async fn stats_period_digest(sh: State<'_, S>, days: u32) -> Res<stats::PeriodDigest> {
    let sh = sh.inner().clone();
    tokio::task::spawn_blocking(move || stats::period_digest(&sh, days)).await.map_err(err)?.map_err(err)
}

#[tauri::command]
fn optimize_state(sh: State<'_, S>) -> stats::OptStore {
    stats::opt_state(&sh)
}

#[tauri::command]
fn optimize_start(sh: State<'_, S>, scope: String) -> Res<stats::OptStore> {
    stats::opt_start(&sh, scope).map_err(err)?;
    Ok(stats::opt_state(&sh))
}

#[tauri::command]
fn optimize_decide(sh: State<'_, S>, scope: String, id: String, decision: String) -> Res<stats::OptStore> {
    stats::opt_decide(&sh, &scope, &id, &decision).map_err(err)?;
    Ok(stats::opt_state(&sh))
}

#[tauri::command]
async fn set_filter(sh: State<'_, S>, filter: BoardFilter, board: Option<String>) -> Res<Snapshot> {
    let board = board.unwrap_or_else(|| sh.config().first_board());
    engine::set_filter(&sh, &board, filter).await.map_err(err)?;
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

/// A link to open: a T3 thread link from an agent becomes T3's hosted link.
/// Only web links. The browser (web access) opens the result itself.
fn resolve_link(url: String) -> Res<String> {
    let url = if url.contains("t3-thread://") {
        engine::thread_url(&url, "", "")
    } else {
        url
    };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only web links can be opened.".into());
    }
    Ok(url)
}

#[tauri::command]
fn open_url(app: tauri::AppHandle, url: String) -> Res<()> {
    let url = resolve_link(url)?;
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

/// "(2) Prompt Factory" when tickets wait for the user; the task bar shows it.
#[tauri::command]
fn set_attention(app: tauri::AppHandle, count: u32, urgent: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_title(&if count > 0 {
            format!("({count}) Prompt Factory")
        } else {
            "Prompt Factory".into()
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
                "--app-name=Prompt Factory",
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

/// Settings → Web access. Only the window can change it, not a browser.
#[tauri::command]
fn web_status(sh: State<'_, S>) -> web::WebStatus {
    web::status(&sh)
}

#[tauri::command]
async fn set_web(sh: State<'_, S>, enabled: bool, address: String, port: u16) -> Res<web::WebStatus> {
    let address = address.trim().to_string();
    if address.parse::<std::net::IpAddr>().is_err() {
        return Err("Use an IP address, for example 0.0.0.0 or 127.0.0.1.".into());
    }
    if port < 1024 {
        return Err("Use a port from 1024 to 65535.".into());
    }
    {
        let mut c = sh.config.lock().unwrap();
        c.web = config::WebSettings { enabled, address, port };
        c.save().map_err(err)?;
    }
    web::apply(&sh).await;
    Ok(web::status(&sh))
}

/// A new access token: browsers with the old one must sign in again.
#[tauri::command]
fn new_web_token(sh: State<'_, S>) -> Res<web::WebStatus> {
    web::new_token().map_err(err)?;
    Ok(web::status(&sh))
}

// ---------- debug mode (see debug.rs) ----------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DebugInfo {
    on: bool,
    log_file: String,
    log_dir: String,
    credentials_file: String,
    config_dir: String,
    data_dir: String,
    /// Which logins have a token in credentials.json.
    jira_login: bool,
    gitlab_login: bool,
}

#[tauri::command]
fn debug_info() -> DebugInfo {
    let on = debug::on();
    let c = if on { debug::credentials() } else { Default::default() };
    let s = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    DebugInfo {
        on,
        log_file: if on { s(debug::log_file()) } else { String::new() },
        log_dir: if on { s(debug::log_dir()) } else { String::new() },
        credentials_file: if on { s(debug::credentials_path()) } else { String::new() },
        config_dir: s(config::app_config_dir()),
        data_dir: s(config::app_data_dir()),
        jira_login: !c.jira.token.trim().is_empty(),
        gitlab_login: !c.gitlab.token.trim().is_empty(),
    }
}

/// The log lines after `after`, at most 500.
#[tauri::command]
fn debug_tail(after: u64) -> Vec<debug::Line> {
    debug::tail(after, 500)
}

#[derive(serde::Deserialize)]
struct UiLine {
    level: String,
    text: String,
}

/// Lines from the UI: errors, failed commands, slow commands.
#[tauri::command]
fn debug_log(lines: Vec<UiLine>) {
    for l in lines.into_iter().take(100) {
        let text: String = l.text.chars().take(4000).collect();
        if l.level == "error" { debug::error("ui", &text) } else { debug::log("ui", &text) }
    }
}

/// A text to paste into a bug report: versions, connections, runs, settings
/// and the last log lines. Secrets are removed.
#[tauri::command]
fn debug_report(sh: State<'_, S>) -> String {
    let snap = sh.snapshot();
    let info = app_info();
    let mut r = String::new();
    let mut line = |s: String| {
        r.push_str(&s);
        r.push('\n');
    };
    line(format!("# Prompt Factory debug report, {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S %Z")));
    line(format!(
        "Prompt Factory {} ({} build, commit {}, built {}), Tauri {}, {}",
        info.version,
        info.profile,
        if info.commit.is_empty() { "none" } else { info.commit },
        chrono::DateTime::from_timestamp(info.built as i64, 0).map_or("unknown".into(), |d| d.to_rfc3339()),
        info.tauri,
        info.platform
    ));
    line(format!("Debug mode: {}. Config: {}. Data: {}.", if debug::on() { "on" } else { "off" }, config::app_config_dir().display(), config::app_data_dir().display()));
    line(String::new());
    line("## Connections".into());
    line(format!(
        "Jira: {}{}{}",
        if snap.connected { format!("connected to {} as {}", snap.config.jira.site, snap.me.as_ref().map_or("?", |m| m.display_name.as_str())) } else { "not connected".into() },
        snap.last_sync.as_ref().map_or(String::new(), |t| format!(", last sync {t}")),
        snap.sync_error.as_ref().map_or(String::new(), |e| format!(", sync error: {e}"))
    ));
    line(format!(
        "GitLab: {}",
        snap.gitlab.as_ref().map_or("not connected".into(), |g| format!("{}{}", g.url, g.error.as_ref().map_or(String::new(), |e| format!(", error: {e}"))))
    ));
    line(format!("T3 Code: {}, CLI {}", if snap.t3_online { "online" } else { "offline" }, sh.t3.cli_path().display()));
    let w = web::status(&sh);
    line(format!(
        "Web access: {}",
        if !w.enabled { "off".to_string() } else if w.running { format!("on, {}:{}, {} browser pages", w.address, w.port, w.clients) } else { format!("not running: {}", w.error) }
    ));
    line(format!("Tickets on the board: {}", snap.tickets.len()));
    line(String::new());
    line("## Runs".into());
    if snap.runs.is_empty() {
        line("None".into());
    }
    for run in snap.runs.values() {
        let last = run.events.last().map_or(String::new(), |e| format!(", last event [{}] {}", e.kind, e.text));
        line(format!("- {}: {:?}, round {}, since {}{}{}", run.key, run.phase, run.round, run.phase_since, if run.live { ", live" } else { "" }, last));
    }
    let running: Vec<_> = snap.action_runs.iter().filter(|a| a.state == "running").collect();
    if !running.is_empty() {
        line(String::new());
        line("## Running actions".into());
        for a in running {
            line(format!("- {}: {} since {}", a.key, a.name, a.started));
        }
    }
    line(String::new());
    line("## Settings".into());
    let mut cfg = serde_json::to_value(&snap.config).unwrap_or_default();
    // Prompt texts are long: only their size goes in.
    if let Some(p) = cfg.get_mut("prompts").and_then(|p| p.as_object_mut()) {
        for v in p.values_mut() {
            if let Some(s) = v.as_str() {
                *v = if s.is_empty() { "default".into() } else { format!("custom, {} characters", s.chars().count()).into() };
            }
        }
    }
    line(format!("```json\n{}\n```", serde_json::to_string_pretty(&cfg).unwrap_or_default()));
    line(String::new());
    line("## Log (last 300 lines)".into());
    let lines = debug::tail(0, 300);
    if lines.is_empty() {
        line(if debug::on() { "Empty".into() } else { "Start Prompt Factory with --debug to get a log.".into() });
    } else {
        line("```".into());
        for l in lines {
            line(format!("{} {:5} {:6} {}", l.time, l.level.to_uppercase(), l.area, l.text));
        }
        line("```".into());
    }
    debug::redact(&r)
}

/// Opens the WebKit inspector of the window. Debug mode only.
#[tauri::command]
fn debug_inspector(window: tauri::WebviewWindow) -> Res<()> {
    if !debug::on() {
        return Err("The inspector opens only in debug mode. Start Prompt Factory with --debug.".into());
    }
    window.open_devtools();
    Ok(())
}

// ---------------------------------------------------------------- autopilot

/// The switch and the Pause button in the Autopilot panel.
#[tauri::command]
fn autopilot_pause(sh: State<'_, S>, paused: bool, board: Option<String>) -> Res<Snapshot> {
    let board = board.unwrap_or_else(|| sh.config().first_board());
    autopilot::set_paused(&sh, &board, paused).map_err(err)?;
    Ok(sh.snapshot())
}

/// The full Autopilot log, newest first.
#[tauri::command]
fn autopilot_log() -> Vec<autopilot::LogEntry> {
    let mut l = autopilot::read_log();
    l.reverse();
    l
}

// ---------------------------------------------------------------- setup checklist

#[tauri::command]
async fn setup_state(sh: State<'_, S>) -> Res<setup::SetupState> {
    let sh = sh.inner().clone();
    Ok(setup::state(&sh).await)
}

/// Runs the official T3 Code installer. Output lines come as `setup-log` events.
#[tauri::command]
async fn setup_install(sh: State<'_, S>) -> Res<String> {
    let sh = sh.inner().clone();
    setup::install(&sh).await.map_err(err)
}

#[tauri::command]
fn setup_cancel_install() -> bool {
    setup::cancel_install()
}

/// `install`, `restart` or `uninstall` the T3 Code background service.
#[tauri::command]
async fn setup_service(sh: State<'_, S>, action: String) -> Res<String> {
    let sh = sh.inner().clone();
    setup::service(&sh, &action).await.map_err(err)
}

#[tauri::command]
async fn setup_doctor(sh: State<'_, S>, fix: bool) -> Res<String> {
    let sh = sh.inner().clone();
    setup::doctor(&sh, fix).await.map_err(err)
}

#[tauri::command]
fn setup_guess_folder() -> String {
    setup::guess_folder()
}

/// The system folder dialog. None: the user closed it.
#[tauri::command]
async fn setup_pick_folder(app: tauri::AppHandle, start: String) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut d = app.dialog().file().set_title("Choose the folder that has your repositories");
    let dir = setup::expand(&start);
    if dir.is_dir() {
        d = d.set_directory(dir);
    }
    d.pick_folder(move |f| {
        let _ = tx.send(f.and_then(|f| f.into_path().ok()));
    });
    let picked = rx.await.map_err(err)?;
    Ok(picked.map(|p| setup::tilde(&p)))
}

#[tauri::command]
async fn setup_scan(sh: State<'_, S>, folder: String) -> Res<Vec<setup::FoundRepo>> {
    let sh = sh.inner().clone();
    tokio::task::spawn_blocking(move || setup::scan_folder(&sh, &folder))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
async fn setup_add_projects(sh: State<'_, S>, paths: Vec<String>) -> Res<setup::AddResult> {
    let sh = sh.inner().clone();
    setup::add_projects(&sh, &paths).await.map_err(err)
}

#[tauri::command]
fn setup_open_terminal(sh: State<'_, S>, agent: String) -> Res<()> {
    setup::open_terminal(&sh, &agent).map_err(err)
}

/// "Skip for now" (true), or show the checklist again (false).
#[tauri::command]
fn setup_skip(sh: State<'_, S>, skipped: bool) -> Res<Snapshot> {
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.setup.skipped = skipped;
        cfg.save().map_err(err)?;
    }
    sh.emit();
    Ok(sh.snapshot())
}

fn arg<T: serde::de::DeserializeOwned>(a: &serde_json::Value, name: &str) -> Res<T> {
    serde_json::from_value(a.get(name).cloned().unwrap_or(serde_json::Value::Null))
        .map_err(|e| format!("Bad value for {name}: {e}"))
}

fn out<T: serde::Serialize>(v: T) -> Res<serde_json::Value> {
    serde_json::to_value(v).map_err(err)
}

/// A command from a browser (web access): the same functions as the window,
/// with the same argument names. Commands that act on this computer's
/// desktop (open a file, a folder or a link, notifications) and the web
/// access settings are not here.
async fn web_invoke(app: &tauri::AppHandle, cmd: &str, a: serde_json::Value) -> Res<serde_json::Value> {
    let st = || app.state::<S>();
    let key = || arg::<String>(&a, "key");
    match cmd {
        "get_state" => out(get_state(st())),
        "prompt_defaults" => out(prompt_defaults()),
        "preview_prompt" => out(preview_prompt(st(), arg(&a, "kind")?, arg(&a, "template")?, key()?).await?),
        "app_info" => out(app_info()),
        "debug_info" => out(debug_info()),
        "debug_tail" => out(debug_tail(arg(&a, "after")?)),
        "debug_log" => {
            debug_log(arg(&a, "lines")?);
            out(())
        }
        "debug_report" => out(debug_report(st())),
        "ticket_details" => out(ticket_details(st(), key()?).await?),
        "add_comment" => out(add_comment(st(), key()?, arg(&a, "text")?, arg(&a, "replyTo")?).await?),
        "delete_comment" => out(delete_comment(st(), key()?, arg(&a, "id")?).await?),
        "forward_comment" => out(forward_comment(st(), key()?, arg(&a, "author")?, arg(&a, "text")?).await?),
        "connect_jira" => out(connect_jira(st(), arg(&a, "site")?, arg(&a, "email")?, arg(&a, "token")?).await?),
        "disconnect_jira" => out(disconnect_jira(st())),
        "refresh" => out(refresh(st()).await?),
        "save_settings" => out(save_settings(st(), arg(&a, "config")?).await?),
        "stats_data" => out(stats_data(st()).await?),
        "stats_digest" => out(stats_digest(st(), key()?, arg(&a, "started")?).await?),
        "stats_period_digest" => out(stats_period_digest(st(), arg(&a, "days")?).await?),
        "optimize_state" => out(optimize_state(st())),
        "optimize_start" => out(optimize_start(st(), arg(&a, "scope")?)?),
        "optimize_decide" => out(optimize_decide(st(), arg(&a, "scope")?, arg(&a, "id")?, arg(&a, "decision")?)?),
        "list_projects" => out(list_projects(st())?),
        "list_branches" => out(list_branches(st(), arg(&a, "root")?).await?),
        "list_harnesses" => out(list_harnesses(st())),
        "t3_theme" => out(t3_theme(st())),
        "list_themes" => out(list_themes(st())),
        "jira_statuses" => out(jira_statuses(st(), arg(&a, "board")?).await?),
        "draft_dispatch" => out(draft_dispatch(st(), key()?, arg(&a, "board")?).await?),
        "dispatch" => out(dispatch(st(), arg(&a, "req")?).await?),
        "answer_agent" => out(answer_agent(st(), key()?, arg(&a, "text")?).await?),
        "move_ticket" => out(move_ticket(st(), key()?, arg(&a, "lane")?, arg(&a, "board")?).await?),
        "retry_hold" => out(retry_hold(st(), key()?, arg(&a, "board")?).await?),
        "status_moves" => out(status_moves(st(), key()?, arg(&a, "board")?).await?),
        "set_jira_status" => out(set_jira_status(st(), key()?, arg(&a, "transition")?, arg(&a, "board")?).await?),
        "set_status_sync" => out(set_status_sync(st(), key()?, arg(&a, "on")?, arg(&a, "board")?).await?),
        "run_action" => out(run_action(st(), key()?, arg(&a, "action")?)?),
        "run_stage" => out(run_stage(st(), key()?, arg(&a, "stage")?, arg(&a, "board")?)?),
        "stage_done" => out(stage_done(st(), arg(&a, "id")?)?),
        "board_export" => out(board_export(st(), arg(&a, "id")?)?),
        "board_import" => out(board_import(st(), arg(&a, "text")?)?),
        "board_template" => out(board_template(st(), arg(&a, "id")?)?),
        "board_draft_start" => out(board_draft_start(st(), arg(&a, "description")?, arg(&a, "projects")?, arg(&a, "change")?)?),
        "board_draft_state" => out(board_draft_state()),
        "board_draft_discard" => out(board_draft_discard()?),
        "stage_effect_send" => out(stage_effect_send(st(), arg(&a, "id")?, arg(&a, "effect")?, arg(&a, "items")?).await?),
        "answer_questions" => out(answer_questions(
            st(),
            key()?,
            arg(&a, "runId")?,
            arg(&a, "answers")?,
            arg(&a, "checkAgain")?,
            arg(&a, "toJira")?,
        )
        .await?),
        "action_info" => out(action_info(st())),
        "set_action_secret" => out(set_action_secret(arg(&a, "id")?, arg(&a, "value")?)?),
        "start_qa" => out(start_qa(st(), key()?).await?),
        "retry_run" => out(retry_run(st(), key()?).await?),
        "mark_done" => out(mark_done(st(), key()?).await?),
        "dismiss_finding" => out(dismiss_finding(st(), key()?, arg(&a, "index")?, arg(&a, "reason")?)?),
        "mr_action" => out(mr_action(st(), key()?, arg(&a, "action")?).await?),
        "fix_mr" => out(fix_mr(st(), key()?, arg(&a, "what")?).await?),
        "forget_run" => out(forget_run(st(), key()?)),
        "use_without_jira" => out(use_without_jira(st())?),
        "create_task" => out(create_task(st(), arg(&a, "fields")?)?),
        "edit_task" => out(edit_task(st(), key()?, arg(&a, "fields")?)?),
        "delete_task" => out(delete_task(st(), key()?)?),
        "jira_projects" => out(jira_projects(st()).await?),
        "jira_issue_types" => out(jira_issue_types(st(), arg(&a, "project")?).await?),
        "jira_create_fields" => out(jira_create_fields(st(), arg(&a, "project")?, arg(&a, "issueType")?).await?),
        "create_jira_issue" => out(create_jira_issue(st(), arg(&a, "issue")?).await?),
        "task_to_jira" => out(task_to_jira(st(), key()?, arg(&a, "issue")?).await?),
        "set_filter" => out(set_filter(st(), arg(&a, "filter")?, arg(&a, "board")?).await?),
        "connect_gitlab" => out(connect_gitlab(st(), arg(&a, "url")?, arg(&a, "token")?).await?),
        "disconnect_gitlab" => out(disconnect_gitlab(st())),
        "open_mr" => out(open_mr(st(), key()?).await?),
        "list_environments" => out(list_environments(st()).await?),
        "cached_environment_harnesses" => out(cached_environment_harnesses()),
        "environment_harnesses" => out(environment_harnesses(st(), arg(&a, "id")?, arg(&a, "refresh")?).await?),
        "link_environment" => out(link_environment(st(), arg(&a, "url")?, arg(&a, "code")?, arg(&a, "access")?).await?),
        "unlink_environment" => out(unlink_environment(st(), arg(&a, "id")?).await?),
        "resolve_link" => out(resolve_link(arg(&a, "url")?)?),
        // Setup: the checks only. Installs and terminals need the window.
        "setup_state" => out(setup_state(st()).await?),
        "autopilot_pause" => out(autopilot_pause(st(), arg(&a, "paused")?, arg(&a, "board")?)?),
        "autopilot_log" => out(autopilot_log()),
        "setup_skip" => out(setup_skip(st(), arg(&a, "skipped")?)?),
        _ => Err(format!("\"{cmd}\" works only in the Prompt Factory window.")),
    }
}

/// `prompt-factory board guide` and `prompt-factory board check <file>`: for
/// people and agents that write board files (see docs/board-guide.md).
fn board_cli(args: &[String]) -> Option<i32> {
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).filter(|a| *a != "--debug").collect();
    match rest.as_slice() {
        ["board", "guide"] => {
            print!("{}", boarddraft::GUIDE);
            Some(0)
        }
        ["board", "check", path] => {
            let text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("Cannot read {path}: {e}");
                    return Some(2);
                }
            };
            match boarddraft::check(&config::Config::load(), &text, &[]) {
                Ok(imp) => {
                    let b = &imp.board;
                    println!("OK: \"{}\" with {} lanes, {} stages and {} sources.", b.name, b.lanes.len(), b.stages.len(), b.sources.len());
                    for l in &b.lanes {
                        let steps: Vec<&str> = l.actions.iter().map(|s| s.action.as_str()).collect();
                        println!("  {}: statuses [{}], steps [{}]", l.name, l.statuses.join(", "), steps.join(", "));
                    }
                    for n in &imp.notes {
                        println!("{} {}", if n.warn { "WARN" } else { "NOTE" }, n.text);
                        if !n.code.is_empty() {
                            println!("    {}", n.code.replace('\n', "\n    "));
                        }
                    }
                    Some(0)
                }
                Err(e) => {
                    eprintln!("Not valid: {e}");
                    Some(1)
                }
            }
        }
        ["board", ..] => {
            eprintln!("Use: prompt-factory board guide | prompt-factory board check <file>");
            Some(2)
        }
        _ => None,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = board_cli(&args) {
        std::process::exit(code);
    }
    debug::init();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // Jira attachments for <img>: the backend adds the Jira credentials (see files.rs).
        .register_asynchronous_uri_scheme_protocol("jira-file", |ctx, request, responder| {
            let sh: S = ctx.app_handle().state::<S>().inner().clone();
            let path = request.uri().path().to_string();
            tauri::async_runtime::spawn(async move {
                responder.respond(files::respond(sh.jira(), &path).await);
            });
        })
        .setup(|app| {
            // The window: made here, so debug mode can change it. The inspector
            // is on in debug mode and in debug builds. Debug mode keeps its
            // own web storage, next to its other data.
            if let Some(conf) = app.config().app.windows.first() {
                let mut b = tauri::WebviewWindowBuilder::from_config(app.handle(), conf)?
                    .devtools(debug::on() || cfg!(debug_assertions));
                if debug::on() {
                    b = b.title("Prompt Factory (debug)").data_directory(config::app_data_dir().join("webview"));
                }
                b.build()?;
            }
            let shared: S = Arc::new(Shared::new(app.handle().clone()));
            app.manage(shared.clone());
            let web = shared.clone();
            tauri::async_runtime::spawn(async move { web::apply(&web).await });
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
            use_without_jira,
            create_task,
            edit_task,
            delete_task,
            jira_projects,
            jira_issue_types,
            jira_create_fields,
            create_jira_issue,
            task_to_jira,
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
            list_themes,
            open_themes_folder,
            set_zoom,
            jira_statuses,
            draft_dispatch,
            dispatch,
            answer_agent,
            move_ticket,
            retry_hold,
            status_moves,
            set_jira_status,
            set_status_sync,
            run_action,
            run_stage,
            stage_done,
            stage_effect_send,
            board_export,
            board_export_save,
            board_file_pick,
            board_import,
            board_draft_start,
            board_draft_state,
            board_draft_discard,
            board_template,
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
            web_status,
            set_web,
            new_web_token,
            debug_info,
            debug_tail,
            debug_log,
            debug_report,
            debug_inspector,
            stats_data,
            stats_digest,
            stats_period_digest,
            optimize_state,
            optimize_start,
            optimize_decide,
            autopilot_pause,
            autopilot_log,
            setup_state,
            setup_install,
            setup_cancel_install,
            setup_service,
            setup_doctor,
            setup_guess_folder,
            setup_pick_folder,
            setup_scan,
            setup_add_projects,
            setup_open_terminal,
            setup_skip,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Prompt Factory");
}
