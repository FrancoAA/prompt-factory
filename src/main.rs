// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod adding;
mod adding_mrs;
mod autopilot;
mod background;
mod boardfile;
mod config;
mod debug;
mod effects;
mod engine;
mod files;
mod gitlab;
mod http;
mod jira;
mod mcp;
mod notices;
mod prompts;
mod removing;
mod settle;
mod setup;
mod sources;
mod stages;
mod stats;
mod store;
mod t3;
mod tasks;
mod themes;
mod threads;
mod updates;
mod web;
mod worktrees;

use config::Config;
use engine::{DispatchRequest, Draft, S, Shared, Snapshot};
use std::sync::Arc;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The new snapshot after a step that can fail.
fn snap<T, E: std::fmt::Display>(sh: &S, step: Result<T, E>) -> Res<Snapshot> {
    step.map_err(err)?;
    Ok(sh.snapshot())
}

/// A web argument. Tauri gives the window's arguments in camelCase
/// (`reply_to` is `replyTo`), so a browser sends the same names.
fn arg<T: serde::de::DeserializeOwned>(a: &serde_json::Value, snake: &str) -> Res<T> {
    let mut name = String::new();
    let mut up = false;
    for c in snake.chars() {
        match c {
            '_' => up = true,
            c if up => {
                name.extend(c.to_uppercase());
                up = false;
            }
            c => name.push(c),
        }
    }
    serde_json::from_value(a.get(&name).cloned().unwrap_or(serde_json::Value::Null))
        .map_err(|e| format!("Bad value for {name}: {e}"))
}

/// The answer as JSON text, with the fields in the order of the live updates:
/// the page compares settings as text. (A `Value` sorts the fields by name.)
fn out<T: serde::Serialize>(v: T) -> Res<String> {
    serde_json::to_string(&v).map_err(err)
}

/// One command of `commands!`: a Tauri command with or without `async`.
macro_rules! command {
    (async [$($m:tt)*] $name:ident [$($p:tt)*] $ret:ty, $body:block) => {
        $($m)* #[tauri::command] async fn $name($($p)*) -> Res<$ret> $body
    };
    (sync [$($m:tt)*] $name:ident [$($p:tt)*] $ret:ty, $body:block) => {
        $($m)* #[tauri::command] fn $name($($p)*) -> Res<$ret> $body
    };
}

/// A call of a `commands!` command in `web_invoke`.
macro_rules! awaited {
    (async, $e:expr) => {
        $e.await
    };
    (sync, $e:expr) => {
        $e
    };
}

/// The commands of the window. Each one in the list after `window` works only
/// in the window: it acts on this computer's desktop (a file, a folder, a
/// link, a dialog, a notification) or changes the web access settings. Each
/// other command is written once here: it is a Tauri command, and a browser
/// (web access) calls it through `web_invoke` with the same argument names.
/// `&sh` gives a command the app state.
macro_rules! commands {
    (
        window: [$($win:ident),* $(,)?]
        $(
            $(#[$m:meta])*
            $kind:ident fn $name:ident($(&$sh:ident)? $(,)? $($arg:ident: $ty:ty),*) -> $ret:ty $body:block
        )*
    ) => {
        $(command!($kind [$(#[$m])*] $name [$($sh: State<'_, S>,)? $($arg: $ty),*] $ret, $body);)*

        fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($name,)* $($win,)*]
        }

        /// A command from a browser (web access): the same functions as the
        /// window, with the same argument names.
        async fn web_invoke(app: &tauri::AppHandle, cmd: &str, a: serde_json::Value) -> Res<String> {
            match cmd {
                $(stringify!($name) => out(awaited!(
                    $kind,
                    $name($({ let $sh = app.state::<S>(); $sh },)? $(arg::<$ty>(&a, stringify!($arg))?),*)
                )?),)*
                "resolve_link" => out(resolve_link(arg(&a, "url")?)?),
                _ => Err(format!("\"{cmd}\" works only in the Prompt Factory window.")),
            }
        }
    };
}

commands! {
    window: [
        open_attachment,
        open_path,
        system_status,
        set_system,
        test_notification,
        action_secret,
        close_answer,
        open_themes_folder,
        set_zoom,
        board_export_save,
        board_file_pick,
        open_url,
        web_status,
        set_web,
        new_web_token,
        new_mcp_token,
        debug_inspector,
        setup_install,
        setup_cancel_install,
        setup_service,
        setup_doctor,
        setup_guess_folder,
        setup_pick_folder,
        setup_scan,
        setup_add_projects,
        setup_open_terminal,
    ]

    sync fn get_state(&sh) -> Snapshot {
        Ok(sh.snapshot())
    }

    async fn connect_jira(&sh, site: String, email: String, token: String) -> Snapshot {
        snap(&sh, engine::connect(&sh, &site, &email, &token).await)
    }

    sync fn disconnect_jira(&sh) -> Snapshot {
        engine::disconnect(&sh);
        Ok(sh.snapshot())
    }

    async fn refresh(&sh) -> Snapshot {
        // At the same time: a GitLab that does not answer must not hold Jira back.
        let jira = async {
            // With no Jira there are no tickets to load: the local tasks are in memory.
            if sh.jira.lock().unwrap().is_some() { engine::sync(&sh).await } else { Ok(()) }
        };
        let (res, ()) = futures_util::future::join(jira, sources::sync(&sh)).await;
        res.map_err(err)?;
        Ok(sh.snapshot())
    }

    /// The theme files in the theme folders (Settings → App → Appearance).
    sync fn list_themes(&sh) -> themes::ThemeList {
        Ok(themes::list(&sh.t3.userdata()))
    }

    async fn save_settings(&sh, config: Config) -> Snapshot {
        let mut config = config;
        config.appearance = config.appearance.clean();
        let boards_changed;
        let sources_changed;
        let autopilot_changed;
        let first;
        let old_lanes;
        {
            let mut cur = sh.config.lock().unwrap();
            old_lanes = cur.boards.iter().map(|b| (b.id.clone(), b.lanes.iter().map(|l| l.id.clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
            // A new board or a board that is gone: read Jira again.
            boards_changed = boards_differ(&cur, &config, |_| ());
            sources_changed = boards_differ(&cur, &config, |b| b.sources.clone());
            // Autopilot turned on or changed: its first step runs now, not in up to 30 s.
            autopilot_changed = boards_differ(&cur, &config, |b| b.autopilot.clone());
            // The Jira and GitLab connections have their own commands.
            // Web access, System and Worktrees too (their pages apply at once).
            let (jira, gitlab, web, system, worktrees) = (cur.jira.clone(), cur.gitlab.clone(), cur.web.clone(), cur.system.clone(), cur.worktrees.clone());
            // A deleted action's secret goes too.
            for gone in cur.actions.iter().filter(|a| !config.actions.iter().any(|b| b.id == a.id)) {
                config::delete_secret(config::Vault::Action, &gone.id);
            }
            *cur = config;
            cur.jira = jira;
            cur.gitlab = gitlab;
            cur.web = web;
            cur.system = system;
            cur.worktrees = worktrees;
            cur.git.branch_prefix = prompts::clean_prefix(&cur.git.branch_prefix);
            // A template equal to the default is saved as "default".
            let p = &mut cur.prompts;
            for (own, default) in [
                (&mut p.implement, prompts::DEFAULT_IMPLEMENT),
                (&mut p.qa, prompts::DEFAULT_QA),
                (&mut p.review, prompts::DEFAULT_REVIEW),
                (&mut p.standin, prompts::DEFAULT_STANDIN),
            ] {
                if own.trim() == default.trim() {
                    own.clear();
                }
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
        // The settings are saved now. A sync that fails (Jira cannot be reached)
        // shows as "Jira sync failed" on the board; it does not make the save
        // look failed, which made a second click save twice.
        if boards_changed && sh.jira.lock().unwrap().is_some() {
            let _ = engine::sync(&sh).await;
        }
        if autopilot_changed {
            let sh2 = sh.inner().clone();
            tauri::async_runtime::spawn(async move { autopilot::tick(&sh2).await });
        }
        sh.emit();
        Ok(sh.snapshot())
    }

    sync fn list_projects(&sh) -> Vec<t3::Project> {
        sh.t3.projects().map_err(err)
    }

    async fn list_branches(&sh, root: String) -> t3::Branches {
        sh.t3.branches(&root).await.map_err(err)
    }

    sync fn list_harnesses(&sh) -> Vec<t3::HarnessInfo> {
        Ok(sh.t3.harnesses())
    }

    sync fn t3_theme(&sh) -> serde_json::Value {
        Ok(sh.t3.theme())
    }

    async fn jira_statuses(&sh, board: Option<String>) -> Vec<jira::StatusInfo> {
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

    async fn draft_dispatch(&sh, key: String, board: Option<String>) -> Draft {
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        engine::draft(&sh, &board, &key).await.map_err(err)
    }

    async fn dispatch(&sh, req: DispatchRequest) -> Snapshot {
        snap(&sh, engine::dispatch(&sh, req).await)
    }

    /// The Add from Jira dialog: the tickets of the keys and links in the
    /// text, else a Jira search of its words and filters.
    async fn jira_find(&sh, board: String, query: adding::Query, limit: usize) -> adding::Lookup {
        adding::find(&sh, &board, &query, limit).await.map_err(|e| err(format!("{e:#}")))
    }

    /// The values of the Add from Jira dialog's filter menus.
    async fn jira_filter_options(&sh) -> adding::Options {
        adding::options(&sh).await.map_err(|e| err(format!("{e:#}")))
    }

    /// Jira's values for the dialog's Assignee, Label and Component filters.
    async fn jira_suggest(&sh, field: String, text: String) -> Vec<adding::Choice> {
        adding::suggest(&sh, &field, &text).await.map_err(|e| err(format!("{e:#}")))
    }

    /// Puts the Jira tickets of the keys and links in the text on the board,
    /// in the lane (empty: the lane of the Jira status).
    async fn add_jira_tickets(&sh, board: String, text: String, lane: String) -> adding::Added {
        adding::add(&sh, &board, &text, &lane, None).await.map_err(|e| err(format!("{e:#}")))
    }

    /// The Add merge requests dialog: the merge requests of the links in the
    /// text, else a GitLab search of its words and filters.
    async fn gitlab_find(&sh, board: String, query: adding_mrs::Query, limit: usize) -> adding_mrs::Lookup {
        adding_mrs::find(&sh, &board, &query, limit).await.map_err(|e| err(format!("{e:#}")))
    }

    /// GitLab's values for the dialog's Project, people and Label filters.
    async fn gitlab_suggest(&sh, field: String, text: String, projects: Vec<String>) -> Vec<adding::Choice> {
        adding_mrs::suggest(&sh, &field, &text, &projects).await.map_err(|e| err(format!("{e:#}")))
    }

    /// Puts the merge requests of the links in the text on the board, in the
    /// lane (empty: the first lane).
    async fn add_merge_requests(&sh, board: String, text: String, lane: String) -> adding::Added {
        adding_mrs::add(&sh, &board, &text, &lane).await.map_err(|e| err(format!("{e:#}")))
    }

    /// Takes cards off the board: the card's ×, the Delete key, Clear done cards.
    sync fn remove_cards(&sh, board: String, keys: Vec<String>) -> Removed {
        let r = removing::remove(&sh, &board, &keys).map_err(err)?;
        Ok(Removed { undo: r.id, keys: r.keys, busy: r.busy, snapshot: sh.snapshot() })
    }

    sync fn undo_remove(&sh, undo: u64) -> Snapshot {
        snap(&sh, removing::undo(&sh, undo))
    }

    /// The Thread tab: the thread's newest steps.
    async fn thread_view(&sh, key: String, thread: String) -> threads::ThreadView {
        threads::read(&sh, &key, &thread).await.map_err(|e| err(format!("{e:#}")))
    }

    /// The Thread tab's message box: answers, continues or steers the agent.
    async fn thread_send(&sh, key: String, thread: String, text: String) -> Snapshot {
        snap(&sh, threads::send(&sh, &key, &thread, &text).await.map_err(|e| format!("{e:#}")))
    }

    /// Stops the agent of the thread. Its work stays.
    async fn thread_stop(&sh, key: String, thread: String) -> Snapshot {
        snap(&sh, threads::stop(&sh, &key, &thread).await.map_err(|e| format!("{e:#}")))
    }

    async fn ticket_details(&sh, key: String) -> jira::Details {
        if sh.is_local(&key) {
            return tasks::details(&sh, &key).map_err(err);
        }
        let d = sh.jira().map_err(err)?.details(&key).await.map_err(err)?;
        files::remember(&d.attachments);
        Ok(d)
    }

    async fn add_comment(&sh, key: String, text: String, reply_to: Option<jira::Mention>) -> jira::Comment {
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

    async fn delete_comment(&sh, key: String, id: String) -> () {
        if sh.is_local(&key) {
            return tasks::delete_comment(&sh, &key, &id).map_err(err);
        }
        let jira = sh.jira().map_err(err)?;
        jira.delete_comment(&key, &id).await.map_err(err)
    }

    async fn forward_comment(&sh, key: String, author: String, text: String) -> Snapshot {
        snap(&sh, engine::forward_comment(&sh, &key, &author, &text).await)
    }

    /// The default templates and the placeholders, for Settings → Agents → Prompts.
    sync fn prompt_defaults() -> PromptDefaults {
        Ok(PromptDefaults {
            implement: prompts::DEFAULT_IMPLEMENT,
            qa: prompts::DEFAULT_QA,
            review: prompts::DEFAULT_REVIEW,
            standin: prompts::DEFAULT_STANDIN,
            placeholders: prompts::PLACEHOLDERS
                .iter()
                .map(|p| PlaceholderInfo { name: p.name, help: p.help, only: p.only })
                .collect(),
        })
    }

    /// A template with a real ticket in it, and the fixed part after it. Only
    /// the implementation agent's is complete; the others use example values.
    async fn preview_prompt(&sh, kind: String, template: String, key: String) -> PromptPreview {
        let (ticket, comments) = engine::ticket_to_decide(&sh, &key).await.map_err(err)?;
        let git = sh.config().git;
        let branch = prompts::branch_name(&git.branch_prefix, &ticket.key, &ticket.summary);
        let split = |full: String, fixed: &str| PromptPreview {
            body: full.strip_suffix(fixed).unwrap_or(&full).to_string(),
            fixed: fixed.trim().to_string(),
        };
        let findings = [prompts::Finding {
            text: "(Example) The empty state does not show when a filter hides all results.".into(),
            severity: "blocker".into(),
            requirement: "(Example) Show the empty state when there are no results.".into(),
            evidence: "(Example) Filter by a label that no item has: the list is blank.".into(),
            reply: "fixed".into(),
            ..Default::default()
        }];
        if kind == "review" {
            let again = [prompts::Finding { repeat_of: 1, ..findings[0].clone() }];
            let full = prompts::review_message(&ticket, &comments, 2, "(Example) One finding is not fixed.", &again, &findings, &template);
            return Ok(split(full, prompts::REVIEW_REPORT));
        }
        if kind == "standin" {
            let q = prompts::Question {
                asker: "developer agent",
                text: "(Example) The list has two empty states. Which one do I use?",
                worktree: "(the agent's folder)",
                branch: &branch,
                summary: "(Example) I found the list and its two empty states.",
            };
            return Ok(split(prompts::standin_message(&ticket, &comments, &q, &template), prompts::STANDIN_REPORT));
        }
        if kind == "qa" {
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
                same_thread: false,
            };
            return Ok(split(prompts::qa_prompt(&ctx, &template), prompts::QA_REPORT));
        }
        Ok(PromptPreview {
            body: prompts::implement_brief(&ticket, &comments, &template),
            fixed: prompts::workflow_find_repo(&ticket.key, &ticket.project_key, &ticket.project_name, &branch, git.attribution)
                .trim()
                .to_string(),
        })
    }

    sync fn app_info() -> AppInfo {
        Ok(AppInfo {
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
        })
    }

    /// Asks GitHub now for a newer version.
    async fn check_updates(&sh) -> Snapshot {
        updates::check(&sh).await;
        Ok(sh.snapshot())
    }

    /// `before`: the card's place in Autopilot's lane (see `order_cards`).
    async fn move_ticket(&sh, key: String, lane: String, board: Option<String>, before: Option<String>) -> Snapshot {
        // When Jira does not follow, the card's `hold` says why.
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        let res = engine::enter_lane(&sh, &board, &key, &lane).await;
        if res.is_ok() {
            autopilot::moved_by_hand(&sh, &board, &key, &lane, &before.unwrap_or_default());
        }
        snap(&sh, res)
    }

    /// Cards of Autopilot's lane, put before the card `before` (empty: at the end).
    sync fn order_cards(&sh, keys: Vec<String>, before: String, board: String) -> Snapshot {
        snap(&sh, autopilot::order_by_hand(&sh, &board, &keys, &before))
    }

    /// Starts an agent with no start dialog, for one of many cards. A ticket that
    /// had an agent needs the dialog.
    async fn start_agent(&sh, key: String, lane: Option<String>, board: String) -> Snapshot {
        if sh.get_run(&key).is_some() {
            return Err(format!("{key} had an agent. Start it from its card."));
        }
        if !sh.t3.server_running() {
            return Err("T3 Code is not running.".into());
        }
        snap(&sh, engine::dispatch_default(&sh, &board, &key, lane).await)
    }

    /// "Try Jira again" for a card that the board holds in a lane.
    async fn retry_hold(&sh, key: String, board: Option<String>) -> Snapshot {
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        snap(&sh, engine::retry_hold(&sh, &board, &key).await)
    }

    /// The statuses Jira allows from the ticket's status, for "Set a Jira status…".
    async fn status_moves(&sh, key: String, board: Option<String>) -> Vec<engine::StatusMove> {
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        engine::status_moves(&sh, &board, &key).await.map_err(err)
    }

    async fn set_jira_status(&sh, key: String, transition: String, board: Option<String>) -> Snapshot {
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        snap(&sh, engine::set_jira_status(&sh, &board, &key, &transition).await)
    }

    /// Turns the Jira status sync of one ticket off or on, on one board.
    async fn set_status_sync(&sh, key: String, on: bool, board: Option<String>) -> Snapshot {
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        snap(&sh, engine::set_status_sync(&sh, &board, &key, on).await)
    }

    /// Runs a custom action for the ticket now (ticket panel ⋯ menu).
    sync fn run_action(&sh, key: String, action: String) -> Snapshot {
        snap(&sh, actions::run_by_hand(&sh, &key, &action))
    }

    /// Settings → Actions: the request of a webhook for a ticket, and with
    /// `send`, a test send. Nothing goes to the action log.
    async fn test_webhook(&sh, action: config::CustomAction, key: String, send: bool, secret: Option<String>) -> actions::WebhookTest {
        actions::test_webhook(&sh, &action, &key, send, secret).await.map_err(|e| err(format!("{e:#}")))
    }

    /// Runs a stage of the card's board by hand (ticket panel).
    sync fn run_stage(&sh, key: String, stage: String, board: Option<String>) -> Snapshot {
        let board = board.unwrap_or_else(|| sh.board_of(&key));
        snap(&sh, stages::run_by_hand(&sh, &board, &key, &stage))
    }

    /// The user handled a stage result that waited for them.
    sync fn stage_done(&sh, id: String) -> Snapshot {
        snap(&sh, stages::done(&sh, &id))
    }

    /// The board as a board file (JSON).
    sync fn board_export(&sh, id: String) -> String {
        boardfile::export(&sh.config(), &id).map_err(err)
    }

    /// A board from a board file, made to fit these settings, with notes for the preview. Nothing is saved.
    sync fn board_import(&sh, text: String) -> boardfile::Imported {
        boardfile::import(&sh.config(), &text).map_err(err)
    }

    /// A built-in template, as `board_import` gives it.
    sync fn board_template(&sh, id: String) -> boardfile::Imported {
        boardfile::template(&sh.config(), &id).map_err(err)
    }

    /// Sends the chosen items of a stage result's effect: merge request comments
    /// or Jira issues. Items that fail stay in the effect's error.
    async fn stage_effect_send(&sh, id: String, effect: String, items: Vec<usize>) -> Snapshot {
        snap(&sh, effects::send(&sh, &id, &effect, &items).await)
    }

    /// Saves the user's answers to a readiness check's questions (ticket panel).
    async fn answer_questions(&sh, key: String, run_id: String, answers: Vec<String>, check_again: bool, to_jira: bool) -> Snapshot {
        snap(&sh, actions::answer(&sh, &key, &run_id, answers, check_again, to_jira).await)
    }

    /// What Settings → Actions shows next to the editors.
    sync fn action_info(&sh) -> ActionInfo {
        let mut placeholders: Vec<PlaceholderInfo> = prompts::PLACEHOLDERS
            .iter()
            .filter(|p| p.only.is_empty())
            .map(|p| PlaceholderInfo { name: p.name, help: p.help, only: p.only })
            .collect();
        placeholders.extend(actions::PLACEHOLDERS.iter().map(|(name, help)| PlaceholderInfo { name, help, only: &[] }));
        let secrets = sh
            .config()
            .actions
            .iter()
            .filter(|a| !a.secret_header.is_empty() && config::load_secret(config::Vault::Action, &a.id).is_some())
            .map(|a| a.id.clone())
            .collect();
        Ok(ActionInfo { placeholders, shell_vars: actions::SHELL_VARS, secrets })
    }

    /// Saves (or, with an empty value, deletes) the secret header value of a webhook action.
    sync fn set_action_secret(id: String, value: String) -> () {
        if value.trim().is_empty() {
            config::delete_secret(config::Vault::Action, &id);
            Ok(())
        } else {
            config::store_secret(config::Vault::Action, &id, value.trim()).map_err(err)
        }
    }

    async fn start_qa(&sh, key: String) -> Snapshot {
        snap(&sh, engine::start_qa(&sh, &key).await)
    }

    async fn retry_run(&sh, key: String) -> Snapshot {
        snap(&sh, engine::retry(&sh, &key).await)
    }

    /// The user dismisses a QA finding with a reason, or takes it back (no reason).
    sync fn dismiss_finding(&sh, key: String, index: usize, reason: Option<String>) -> Snapshot {
        snap(&sh, engine::dismiss_finding(&sh, &key, index, reason))
    }

    /// Merge, rebase, merge train and more on the ticket's merge request.
    async fn mr_action(&sh, key: String, action: String) -> Snapshot {
        snap(&sh, engine::mr_action(&sh, &key, &action).await)
    }

    /// The developer agent fixes the merge request's pipeline or conflicts.
    async fn fix_mr(&sh, key: String, what: String) -> Snapshot {
        snap(&sh, engine::fix_mr(&sh, &key, &what).await)
    }

    /// The developer agent answers the review comments with these ids.
    async fn send_review(&sh, key: String, ids: Vec<String>, note: String) -> Snapshot {
        snap(&sh, engine::send_review(&sh, &key, &ids, &note).await)
    }

    /// The user says the ticket is done: no more QA rounds.
    async fn mark_done(&sh, key: String) -> Snapshot {
        snap(&sh, engine::mark_done(&sh, &key).await)
    }

    /// Settles the ticket's agent threads in T3 Code (⋯ menu).
    async fn settle_threads(&sh, key: String) -> Settled {
        let text = settle::settle_ticket(&sh, &key).await.map_err(|e| err(format!("{e:#}")))?;
        Ok(Settled { text, snapshot: sh.snapshot() })
    }

    /// Settings → App → Worktrees. The page asks for the size of each one after this.
    async fn list_worktrees(&sh) -> Vec<worktrees::Worktree> {
        worktrees::list(&sh).await.map_err(err)
    }

    async fn worktree_size(path: String) -> u64 {
        worktrees::size(path).await.map_err(err)
    }

    async fn remove_worktree(&sh, path: String) -> () {
        worktrees::remove(&sh, &path).await.map_err(err)
    }

    sync fn set_remove_worktrees(&sh, on: bool) -> Snapshot {
        snap(&sh, worktrees::set_after_merge(&sh, on))
    }

    /// "Use local tasks" on the first screen (setup step 5).
    sync fn use_without_jira(&sh) -> Snapshot {
        snap(&sh, engine::use_without_jira(&sh))
    }

    sync fn create_task(&sh, fields: tasks::TaskFields) -> Created {
        let key = tasks::create(&sh, &fields).map_err(err)?;
        Ok(Created { key, problem: None, snapshot: sh.snapshot() })
    }

    sync fn edit_task(&sh, key: String, fields: tasks::TaskFields) -> Snapshot {
        snap(&sh, tasks::edit(&sh, &key, &fields))
    }

    async fn jira_projects(&sh) -> Vec<jira::JiraProject> {
        sh.jira().map_err(err)?.projects().await.map_err(err)
    }

    async fn jira_issue_types(&sh, project: String) -> Vec<jira::IssueType> {
        sh.jira().map_err(err)?.issue_types(&project).await.map_err(err)
    }

    async fn jira_create_fields(&sh, project: String, issue_type: String) -> jira::CreateScreen {
        sh.jira().map_err(err)?.create_fields(&project, &issue_type).await.map_err(err)
    }

    async fn create_jira_issue(&sh, issue: jira::NewIssue) -> Created {
        let m = engine::create_jira_issue(&sh, &issue).await.map_err(err)?;
        Ok(Created { key: m.key, problem: m.problem, snapshot: sh.snapshot() })
    }

    async fn task_to_jira(&sh, key: String, issue: jira::NewIssue) -> Created {
        let m = engine::task_to_jira(&sh, &key, &issue).await.map_err(err)?;
        Ok(Created { key: m.key, problem: m.problem, snapshot: sh.snapshot() })
    }

    async fn stats_data(&sh) -> stats::StatsData {
        let sh = sh.inner().clone();
        tokio::task::spawn_blocking(move || stats::collect(&sh)).await.map_err(err)
    }

    async fn connect_gitlab(&sh, url: String, token: String) -> Snapshot {
        snap(&sh, engine::connect_gitlab(&sh, &url, &token).await)
    }

    sync fn disconnect_gitlab(&sh) -> Snapshot {
        engine::disconnect_gitlab(&sh);
        Ok(sh.snapshot())
    }

    async fn open_mr(&sh, key: String) -> Snapshot {
        snap(&sh, engine::open_mr(&sh, &key).await)
    }

    sync fn debug_info() -> DebugInfo {
        let on = debug::on();
        let s = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        Ok(DebugInfo {
            on,
            log_file: if on { s(debug::log_file()) } else { String::new() },
            log_dir: if on { s(debug::log_dir()) } else { String::new() },
            config_dir: s(config::app_config_dir()),
            data_dir: s(config::app_data_dir()),
        })
    }

    /// The log lines after `after`, at most 500.
    sync fn debug_tail(after: u64) -> Vec<debug::Line> {
        Ok(debug::tail(after, 500))
    }

    /// Lines from the UI: errors, failed commands, slow commands.
    sync fn debug_log(lines: Vec<UiLine>) -> () {
        for l in lines.into_iter().take(100) {
            let text: String = l.text.chars().take(4000).collect();
            if l.level == "error" { debug::error("ui", &text) } else { debug::log("ui", &text) }
        }
        Ok(())
    }

    /// A text to paste into a bug report: versions, connections, runs, settings
    /// and the last log lines. Secrets are removed.
    sync fn debug_report(&sh) -> String {
        Ok(debug_report_text(&sh, app_info()?))
    }

    /// The switch and the Pause button in the Autopilot panel.
    sync fn autopilot_pause(&sh, paused: bool, board: Option<String>) -> Snapshot {
        let board = board.unwrap_or_else(|| sh.config().first_board());
        snap(&sh, autopilot::set_paused(&sh, &board, paused))
    }

    /// The full Autopilot log, newest first.
    sync fn autopilot_log() -> Vec<autopilot::LogEntry> {
        let mut l = autopilot::read_log();
        l.reverse();
        Ok(l)
    }

    // Setup: the checks only. Installs and terminals need the window.
    async fn setup_state(&sh) -> setup::SetupState {
        let sh = sh.inner().clone();
        Ok(setup::state(&sh).await)
    }

    /// "Skip for now" (true), or show the checklist again (false).
    sync fn setup_skip(&sh, skipped: bool) -> Snapshot {
        {
            let mut cfg = sh.config.lock().unwrap();
            cfg.setup.skipped = skipped;
            cfg.save().map_err(err)?;
        }
        sh.emit();
        Ok(sh.snapshot())
    }
}

/// True when a board was added or removed, or `f` of a board changed.
fn boards_differ<T: PartialEq>(a: &Config, b: &Config, f: impl Fn(&config::Board) -> T) -> bool {
    a.boards.iter().map(|x| (&x.id, f(x))).ne(b.boards.iter().map(|x| (&x.id, f(x))))
}

/// Opens the user's theme folder in the file manager.
#[tauri::command]
fn open_themes_folder(app: tauri::AppHandle) -> Res<()> {
    let dir = themes::user_dir();
    std::fs::create_dir_all(&dir).map_err(err)?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(err)
}

/// The interface size of the desktop app: the webview zoom (Settings → App → Appearance).
#[tauri::command]
fn set_zoom(app: tauri::AppHandle, scale: f64) -> Res<()> {
    let Some(w) = app.get_webview_window("main") else { return Ok(()) };
    w.set_zoom(scale.clamp(0.7, 1.3)).map_err(err)
}

/// Opens an attachment in its own app. Files that run code open their folder instead.
#[tauri::command]
async fn open_attachment(app: tauri::AppHandle, sh: State<'_, S>, id: String) -> Res<String> {
    let jira = sh.jira().map_err(err)?;
    let (path, safe) = files::local_copy(&jira, &id).await.map_err(err)?;
    let target = if safe { path } else { path.parent().map(|p| p.to_path_buf()).unwrap_or(path.clone()) };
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
    /// The templates that have a value for it. Empty: all of them.
    only: &'static [&'static str],
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PromptDefaults {
    implement: &'static str,
    qa: &'static str,
    review: &'static str,
    standin: &'static str,
    placeholders: Vec<PlaceholderInfo>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PromptPreview {
    /// The template with a real ticket in it.
    body: String,
    /// What Prompt Factory adds after it.
    fixed: String,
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

/// A file dialog for board files, in the downloads folder (else home).
fn board_dialog(app: &tauri::AppHandle, title: &str) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
    use tauri_plugin_dialog::DialogExt;
    let d = app.dialog().file().set_title(title).add_filter("Board file", &["json"]);
    match dirs::download_dir().or_else(dirs::home_dir) {
        Some(dir) => d.set_directory(dir),
        None => d,
    }
}

/// The path that the user chose in a file dialog. `show` opens the dialog
/// with the callback. None: the user closed the dialog.
async fn dialog_path(
    show: impl FnOnce(Box<dyn FnOnce(Option<tauri_plugin_dialog::FilePath>) + Send>),
) -> Res<Option<std::path::PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    show(Box::new(move |f| {
        let _ = tx.send(f.and_then(|f| f.into_path().ok()));
    }));
    rx.await.map_err(err)
}

/// Saves the board file where the user chooses. None: the user closed the dialog.
#[tauri::command]
async fn board_export_save(app: tauri::AppHandle, sh: State<'_, S>, id: String) -> Res<Option<String>> {
    let cfg = sh.config();
    let text = boardfile::export(&cfg, &id).map_err(err)?;
    let name = boardfile::file_name(&cfg.board(&id).name);
    let d = board_dialog(&app, "Export the board").set_file_name(&name);
    let Some(path) = dialog_path(|f| d.save_file(f)).await? else { return Ok(None) };
    std::fs::write(&path, text).map_err(err)?;
    Ok(Some(path.display().to_string()))
}

/// The text of a board file that the user chooses. None: the user closed the dialog.
#[tauri::command]
async fn board_file_pick(app: tauri::AppHandle) -> Res<Option<String>> {
    let d = board_dialog(&app, "Import a board");
    let Some(path) = dialog_path(|f| d.pick_file(f)).await? else { return Ok(None) };
    if std::fs::metadata(&path).map_err(err)?.len() > boardfile::MAX_BYTES as u64 {
        return Err("The file is too large for a board file.".into());
    }
    Ok(Some(std::fs::read_to_string(&path).map_err(|_| "Could not read the file as text.".to_string())?))
}

/// The saved secret header value of a webhook action, for the eye in Settings →
/// Actions. Not for a browser: web access is plain HTTP.
#[tauri::command]
fn action_secret(id: String) -> Res<String> {
    config::load_secret(config::Vault::Action, &id).ok_or_else(|| "The keyring gave no value for this header.".to_string())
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

/// The result of `remove_cards`.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Removed {
    /// The number for `undo_remove`.
    undo: u64,
    keys: Vec<String>,
    /// Cards that stay: an agent works on them.
    busy: Vec<String>,
    snapshot: Snapshot,
}

/// The result of **Settle agent threads**.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Settled {
    /// What happened, for the toast.
    text: String,
    snapshot: Snapshot,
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

/// Settings → App → System.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemStatus {
    settings: config::SystemSettings,
    /// Prompt Factory starts when the user signs in. None: this system does not say.
    autostart: Option<bool>,
    /// False: this desktop shows no tray icon.
    tray: bool,
}

#[tauri::command]
fn system_status(app: tauri::AppHandle, sh: State<'_, S>) -> SystemStatus {
    use tauri_plugin_autostart::ManagerExt;
    SystemStatus { settings: sh.config().system, autostart: app.autolaunch().is_enabled().ok(), tray: background::has_tray() }
}

/// Saves the page. `autostart` changes the system's own list of apps to start.
#[tauri::command]
fn set_system(app: tauri::AppHandle, sh: State<'_, S>, settings: config::SystemSettings, autostart: Option<bool>) -> Res<SystemStatus> {
    use tauri_plugin_autostart::ManagerExt;
    if let Some(on) = autostart {
        let list = app.autolaunch();
        if list.is_enabled().ok() != Some(on) {
            if on { list.enable() } else { list.disable() }.map_err(|e| format!("Could not change the start at sign-in: {e}"))?;
        }
    }
    {
        let mut c = sh.config.lock().unwrap();
        c.system = settings;
        c.save().map_err(err)?;
    }
    sh.emit();
    Ok(system_status(app, sh))
}

#[tauri::command]
async fn test_notification(app: tauri::AppHandle) -> Res<()> {
    notices::test(&app).await.map_err(|e| format!("{e:#}"))
}

/// The answer to "Keep Prompt Factory running?". `remember`: do not ask again.
#[tauri::command]
fn close_answer(app: tauri::AppHandle, sh: State<'_, S>, answer: String, remember: bool) -> Res<()> {
    let choice = match answer.as_str() {
        "background" => Some(config::OnClose::Background),
        "quit" => Some(config::OnClose::Quit),
        _ => None,
    };
    if let Some(on_close) = choice.filter(|_| remember) {
        let mut c = sh.config.lock().unwrap();
        c.system.on_close = on_close;
        c.save().map_err(err)?;
    }
    background::close_answer(&app, &answer);
    Ok(())
}

/// Settings → App → Web access. Only the window can change it, not a browser.
#[tauri::command]
fn web_status(sh: State<'_, S>) -> web::WebStatus {
    web::status(&sh)
}

#[tauri::command]
async fn set_web(
    sh: State<'_, S>,
    enabled: bool,
    address: String,
    port: u16,
    mcp: bool,
    mcp_board: String,
    mcp_lane: String,
) -> Res<web::WebStatus> {
    let address = address.trim().to_string();
    if address.parse::<std::net::IpAddr>().is_err() {
        return Err("Use an IP address, for example 0.0.0.0 or 127.0.0.1.".into());
    }
    if port < 1024 {
        return Err("Use a port from 1024 to 65535.".into());
    }
    {
        let mut c = sh.config.lock().unwrap();
        c.web = config::WebSettings { enabled, address, port, mcp, mcp_board, mcp_lane };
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

/// A new MCP token: bots with the old one stop until they get the new one.
#[tauri::command]
fn new_mcp_token(sh: State<'_, S>) -> Res<web::WebStatus> {
    mcp::new_token().map_err(err)?;
    Ok(web::status(&sh))
}

// ---------- debug mode (see debug.rs) ----------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DebugInfo {
    on: bool,
    log_file: String,
    log_dir: String,
    config_dir: String,
    data_dir: String,
}

#[derive(serde::Deserialize)]
struct UiLine {
    level: String,
    text: String,
}

fn debug_report_text(sh: &S, info: AppInfo) -> String {
    let snap = sh.snapshot();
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
    let w = web::status(sh);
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

// ---------------------------------------------------------------- setup checklist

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
    let mut d = app.dialog().file().set_title("Choose the folder that has your repositories");
    let dir = setup::expand(&start);
    if dir.is_dir() {
        d = d.set_directory(dir);
    }
    let picked = dialog_path(|f| d.pick_folder(f)).await?;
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

/// `prompt-factory board guide` and `prompt-factory board check <file>`: for
/// people and agents that write board files (see docs/board-guide.md).
fn board_cli(args: &[String]) -> Option<i32> {
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).filter(|a| *a != "--debug" && *a != background::FLAG).collect();
    match rest.as_slice() {
        ["board", "guide"] => {
            print!("{}", include_str!("../docs/board-guide.md"));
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
            if text.is_empty() {
                eprintln!("Not valid: The board file is empty.");
                return Some(1);
            }
            match boardfile::import(&Config::load(), &text) {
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
    let hidden = args.iter().any(|a| a == background::FLAG);
    let mut builder = tauri::Builder::default();
    // A second start shows the window of the first one. Debug mode has its own
    // data, so it runs next to the normal app.
    if !debug::on() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|a| a == background::FLAG) {
                background::show_window(app);
            }
        }));
    }
    builder
        .plugin(tauri_plugin_autostart::Builder::new().arg(background::FLAG).build())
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
        .setup(move |app| {
            // The window: made here, so debug mode can change it. The inspector
            // is on in debug mode and in debug builds. Debug mode keeps its
            // own web storage, next to its other data.
            if let Some(conf) = app.config().app.windows.first() {
                let mut b = tauri::WebviewWindowBuilder::from_config(app.handle(), conf)?
                    .visible(!hidden)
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
            background::init_tray(app.handle());
            tauri::async_runtime::spawn(notices::watch(shared.clone()));
            tauri::async_runtime::spawn(updates::watch(shared.clone()));
            engine::start_loops(shared);
            Ok(())
        })
        .on_window_event(|w, e| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = e
                && background::close_requested(w.app_handle())
            {
                api.prevent_close();
            }
        })
        .invoke_handler(handler())
        .build(tauri::generate_context!())
        .expect("error while running Prompt Factory")
        .run(|_app, _event| {
            // macOS: a click on the Dock icon while the window is hidden.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { has_visible_windows: false, .. } = _event {
                background::show_window(_app);
            }
        });
}
