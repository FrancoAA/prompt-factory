//! Work with no window: the icon in the tray (the menu bar on macOS), what the
//! close button does, and the start at sign-in (Settings → App → System).

use crate::config::OnClose;
use crate::engine::{Phase, S, Snapshot};
use crate::notices::Need;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, Manager};

/// The start at sign-in opens no window.
pub const FLAG: &str = "--background";

/// The menu lists at most this many tickets.
const MENU_TICKETS: usize = 6;

/// The icon, and the text of the menu that it has now.
static TRAY: Mutex<Option<(TrayIcon, String)>> = Mutex::new(None);

/// The window asks "Keep Prompt Factory running?" now.
static ASKING: AtomicBool = AtomicBool::new(false);

/// Shows the window and gives it the focus.
pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Shows the window with the ticket open. No key: only the window.
pub fn open_ticket(app: &AppHandle, key: &str) {
    show_window(app);
    if !key.is_empty() {
        let _ = app.emit_to("main", "open-ticket", key);
    }
}

// ---------------------------------------------------------------- close

/// What stops when Prompt Factory quits now, as sentences. Empty: nothing.
fn at_work(sh: &S) -> String {
    let cfg = sh.config();
    let runs = sh.runs.lock().unwrap().values().filter(|r| matches!(r.phase, Phase::Implementing | Phase::Qa)).count();
    let n = runs + sh.action_runs.lock().unwrap().iter().filter(|r| r.state == "running").count();
    let mut on = Vec::new();
    if n > 0 {
        on.push(if n == 1 { "1 agent is at work".to_string() } else { format!("{n} agents are at work") });
    }
    if cfg.boards.iter().any(|b| b.autopilot.any_on() && !b.autopilot.paused) {
        on.push("Autopilot is on".into());
    }
    if cfg.web.enabled || cfg.web.mcp {
        on.push("web access is on".into());
    }
    let Some(last) = on.pop() else { return String::new() };
    let mut text = if on.is_empty() { last } else { format!("{} and {last}", on.join(", ")) };
    if let Some(c) = text.get(..1) {
        text.replace_range(..1, &c.to_uppercase());
    }
    text
}

/// The close button of the window. True: the window stays open or hides.
pub fn close_requested(app: &AppHandle) -> bool {
    let sh = app.state::<S>();
    match sh.config().system.on_close {
        OnClose::Quit => false,
        OnClose::Background => {
            hide(app);
            true
        }
        OnClose::Ask => {
            let text = at_work(&sh);
            // A second click while the question shows: the window may not answer.
            if text.is_empty() || ASKING.swap(true, Ordering::SeqCst) {
                return false;
            }
            let _ = app.emit_to("main", "ask-close", text);
            true
        }
    }
}

fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// The answer to the question: `background`, `quit`, or `stay` (the window stays open).
pub fn close_answer(app: &AppHandle, answer: &str) {
    ASKING.store(false, Ordering::SeqCst);
    match answer {
        "background" => hide(app),
        "quit" => app.exit(0),
        _ => {}
    }
}

// ---------------------------------------------------------------- tray

/// Makes the tray icon. A desktop can have no tray (then `has_tray` is false):
/// a second start of Prompt Factory shows the window again.
pub fn init_tray(app: &AppHandle) {
    let make = || -> tauri::Result<TrayIcon> {
        let menu = Menu::with_items(app, &[&MenuItem::with_id(app, "open", "Open Prompt Factory", true, None::<&str>)?])?;
        let mut b = TrayIconBuilder::with_id("main").menu(&menu).tooltip("Prompt Factory").on_menu_event(|app, e| clicked(app, e.id().as_ref()));
        if let Some(icon) = app.default_window_icon() {
            b = b.icon(icon.clone());
        }
        // Windows: a left click opens the window, a right click opens the menu.
        #[cfg(windows)]
        {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            b = b.show_menu_on_left_click(false).on_tray_icon_event(|t, e| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    show_window(t.app_handle());
                }
            });
        }
        b.build(app)
    };
    // Linux: the library of the icon is loaded now, and it panics when it is not installed.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)) {
        Ok(Ok(icon)) => *TRAY.lock().unwrap() = Some((icon, String::new())),
        Ok(Err(e)) => crate::debug::error("tray", &format!("No tray icon: {e}")),
        Err(_) => crate::debug::error("tray", "No tray icon: libayatana-appindicator is not installed."),
    }
}

pub fn has_tray() -> bool {
    TRAY.lock().unwrap().is_some()
}

/// True when Autopilot runs on a board, false when all are paused, None when no board uses it.
fn autopilot_on(snap: &Snapshot) -> Option<bool> {
    let mut on = snap.autopilot.values().filter(|s| s.state != "off").peekable();
    on.peek()?;
    Some(on.any(|s| s.state != "paused"))
}

/// Draws the menu again when it changed.
pub fn draw_tray(sh: &S, snap: &Snapshot, needs: &[Need]) {
    // (id, text). No id: a text that has no click. No text: a line.
    let mut items: Vec<(String, String)> = vec![("open".into(), "Open Prompt Factory".into()), Default::default()];
    items.push((String::new(), match needs.len() {
        0 => "Nothing waits for you".into(),
        1 => "1 ticket needs you".into(),
        n => format!("{n} tickets need you"),
    }));
    for n in needs.iter().take(MENU_TICKETS) {
        items.push((format!("ticket:{}", n.key), format!("{} · {}", n.key, n.line)));
    }
    items.push(Default::default());
    if let Some(on) = autopilot_on(snap) {
        items.push(if on { ("pause".into(), "Pause Autopilot".into()) } else { ("resume".into(), "Start Autopilot again".into()) });
        items.push(Default::default());
    }
    items.push(("quit".into(), "Quit".into()));

    let text = format!("{items:?}");
    let mut tray = TRAY.lock().unwrap();
    let Some((icon, shown)) = tray.as_mut().filter(|(_, shown)| *shown != text) else { return };
    let app = &sh.app;
    let make = || -> tauri::Result<Menu<tauri::Wry>> {
        let menu = Menu::new(app)?;
        for (id, label) in &items {
            if label.is_empty() {
                menu.append(&PredefinedMenuItem::separator(app)?)?;
            } else {
                // "&" marks a shortcut letter in a menu; a ticket never has one.
                menu.append(&MenuItem::with_id(app, id, label.replace('&', "&&"), !id.is_empty(), None::<&str>)?)?;
            }
        }
        Ok(menu)
    };
    match make().and_then(|m| icon.set_menu(Some(m))) {
        Ok(()) => *shown = text,
        Err(e) => crate::debug::error("tray", &format!("Could not draw the menu: {e}")),
    }
    // The number next to the icon in the menu bar.
    #[cfg(target_os = "macos")]
    let _ = icon.set_title((!needs.is_empty()).then(|| needs.len().to_string()));
}

fn clicked(app: &AppHandle, id: &str) {
    match id {
        "open" => show_window(app),
        "quit" => app.exit(0),
        "pause" | "resume" => {
            let sh = app.state::<S>().inner().clone();
            for b in sh.config().boards.iter().filter(|b| b.autopilot.any_on()) {
                if b.autopilot.paused != (id == "pause")
                    && let Err(e) = crate::autopilot::set_paused(&sh, &b.id, id == "pause")
                {
                    crate::debug::error("tray", &format!("{}: {e:#}", b.name));
                }
            }
        }
        _ => {
            if let Some(key) = id.strip_prefix("ticket:") {
                open_ticket(app, key);
            }
        }
    }
}
