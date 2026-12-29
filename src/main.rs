// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod board;
#[cfg(feature = "bridge")]
mod bridge;
mod config;
mod debug;
mod gitlab;
mod http;
mod jira;
mod orders;
mod prompts;
mod search;
mod starts;
mod store;
mod t3;
mod themes;

use app::{A, App};
use serde_json::Value;
use tauri::{Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Each command of the page (api.rs).
#[tauri::command]
async fn call(app: State<'_, A>, name: String, args: Value) -> Result<Value, String> {
    let app = app.inner().clone();
    api::call(&app, &name, &args).await.map_err(|e| format!("{e:#}"))
}

/// Opens a web link in the browser, and the link of a thread in the T3 Code app.
#[tauri::command]
fn open_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only web links can be opened.".into());
    }
    if let Some(thread) = url.strip_prefix("https://app.t3.codes/threads/")
        && t3_app_takes_links()
        && app.opener().open_url(format!("t3code://threads/{thread}"), None::<&str>).is_ok()
    {
        return Ok(());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// True when an app takes `t3code://` links. The opener only starts the
/// system launcher, so it cannot tell when no app takes the link. On Linux
/// ask xdg-mime; elsewhere the T3 Code app registers the scheme when installed.
fn t3_app_takes_links() -> bool {
    !cfg!(target_os = "linux")
        || std::process::Command::new("xdg-mime")
            .args(["query", "default", "x-scheme-handler/t3code"])
            .output()
            .is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
}

/// The work that has no window: the logins and the watch on T3 Code.
fn run(app: &A) {
    let (a, b) = (app.clone(), app.clone());
    tauri::async_runtime::spawn(async move { a.login().await });
    tauri::async_runtime::spawn(board::watch(b));
}

/// `PF2_BRIDGE=<port>`: no window, only the page for a browser. For tests.
#[cfg(feature = "bridge")]
fn bridge_port() -> Option<u16> {
    std::env::var("PF2_BRIDGE").ok()?.parse().ok()
}

fn main() {
    debug::init();
    #[cfg(feature = "bridge")]
    if let Some(port) = bridge_port() {
        let app = App::new(|_| {});
        run(&app);
        return tauri::async_runtime::block_on(bridge::serve(app, port));
    }
    tauri::Builder::default()
        // A second start shows the window of the first one.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            if let Some(conf) = app.config().app.windows.first() {
                tauri::WebviewWindowBuilder::from_config(app.handle(), conf)?.devtools(debug::on() || cfg!(debug_assertions)).build()?;
            }
            let handle = app.handle().clone();
            let state = App::new(move |json| {
                // The JSON goes as it is: the page parses it.
                let _ = handle.emit("snapshot", json);
            });
            run(&state);
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call, open_url])
        .build(tauri::generate_context!())
        .expect("error while running Prompt Factory 2")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // The session with T3 Code ends with the app.
                let state = app.state::<A>().inner().clone();
                tauri::async_runtime::block_on(async move {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), state.reader.close()).await;
                });
            }
        });
}
