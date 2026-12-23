//! What waits for the user, in the backend: the count in the window title, the
//! menu of the tray icon, the desktop notifications, and the action that a
//! notification can run (Settings → App → System). It works while the window is
//! hidden: a webview that nobody sees can stop its scripts. The toasts in the
//! window are in ui/state.js, with the same names for the states.

use crate::actions::{self, Moving};
use crate::config::ActionKind;
use crate::engine::{Agent, Phase, Run, S, Snapshot};
use anyhow::Result;
use std::collections::HashSet;
use std::time::Duration;
use tauri::Manager;
use tokio::sync::Notify;

static CHANGED: Notify = Notify::const_new();

/// The state changed (`Shared::emit`): look at it soon.
pub fn changed() {
    CHANGED.notify_one();
}

/// A ticket that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub key: String,
    pub board: String,
    /// Since when it waits.
    pub since: String,
    /// The state, for example "Waiting for you".
    pub line: String,
    /// The question, or what the user can do.
    pub body: String,
}

/// A notification: something new since the last look.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Notice {
    /// The same event has the same id: it is shown one time.
    id: String,
    key: String,
    title: String,
    body: String,
    kind: Kind,
}

/// What the notification is about. Each kind has its switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The user must do something.
    Needs,
    /// Only news: an agent finished.
    Done,
    /// Somebody commented on the merge request.
    Review,
}

/// The first `n` characters on one line.
fn clip(s: &str, n: usize) -> String {
    crate::stats::head_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), n)
}

/// `group/app!12` → `app!12`. Other keys stay.
fn key_label(key: &str) -> &str {
    if key.contains('!') { key.rsplit('/').next().unwrap_or(key) } else { key }
}

/// Why a run waits for the user: the state and a text (None: it does not wait).
/// A finished agent waits only on a board with a QA step.
fn run_need(r: &Run, has_qa: bool) -> Option<(String, String)> {
    let out = match r.phase {
        Phase::NeedsInput if r.no_change => ("No code change needed".to_string(), clip(&r.question, 140)),
        Phase::NeedsInput if r.pending_requests > 0 => ("Waiting for approval".into(), "Answer the approval in T3 Code.".into()),
        Phase::NeedsInput => (
            if r.waiting_on == Agent::Qa { "QA waiting for you" } else { "Waiting for you" }.into(),
            clip(&r.question, 140),
        ),
        Phase::ImplDone if has_qa => ("Ready for QA".into(), "Automatic QA is off for this run. Start QA from the ticket.".into()),
        Phase::NeedsYou => {
            let n = r.findings.len();
            let body = if r.question.trim().is_empty() { "Send the findings back, or mark the ticket done.".into() } else { clip(&r.question, 140) };
            (format!("QA failed · {n} finding{}", if n == 1 { "" } else { "s" }), body)
        }
        Phase::Failed => {
            let e = r.events.iter().rev().find(|e| e.kind == "error").map(|e| clip(&e.text, 140));
            ("Failed".into(), e.unwrap_or_default())
        }
        Phase::Stopped => (if r.waiting_on == Agent::Qa { "QA stopped" } else { "Stopped" }.into(), String::new()),
        _ => return None,
    };
    Some(out)
}

/// The tickets that wait for the user on any board, the oldest wait first: the
/// runs, and the newest result of each stage on a card with no run.
pub fn needs(snap: &Snapshot) -> Vec<Need> {
    let on_board = |key: &str| snap.tickets.iter().any(|t| t.ticket.key == key);
    let mut out: Vec<Need> = snap
        .runs
        .values()
        .filter(|r| on_board(&r.key))
        .filter_map(|r| {
            let (line, body) = run_need(r, !snap.config.board(&r.board).qa_lane().is_empty())?;
            Some(Need { key: r.key.clone(), board: r.board.clone(), since: r.phase_since.clone(), line, body })
        })
        .collect();
    for (i, x) in snap.action_runs.iter().enumerate().filter(|(_, x)| x.kind == "stage" && !x.cleared) {
        let newer = snap.action_runs[i + 1..].iter().any(|y| y.kind == "stage" && y.board == x.board && y.key == x.key && y.action == x.action);
        let waits = matches!(x.state.as_str(), "waits" | "input" | "failed" | "stopped") || x.effects.iter().any(|e| e.state == "failed");
        if newer || !waits || snap.runs.contains_key(&x.key) || !on_board(&x.key) {
            continue;
        }
        let (line, body) = action_line(x);
        out.push(Need { key: x.key.clone(), board: x.board.clone(), since: x.finished.clone(), line, body });
    }
    out.sort_by(|a, b| a.since.cmp(&b.since));
    out
}

/// The state of a stage or an action that ended, and a text.
fn action_line(x: &actions::ActionRun) -> (String, String) {
    match x.state.as_str() {
        "input" => (format!("{} waits for your answer", x.name), "Answer it in the Thread tab.".into()),
        "failed" => (format!("{} failed", x.name), clip(&x.detail, 160)),
        "stopped" => (format!("{} stopped", x.name), String::new()),
        _ if x.outcome.is_empty() => (x.name.clone(), clip(&x.detail, 140)),
        _ => (format!("{}: {}", x.name, x.outcome), clip(&x.detail, 140)),
    }
}

/// All that a notification can say about the state now. The caller shows the
/// ones that it did not see before.
fn notices(snap: &Snapshot) -> Vec<Notice> {
    let mut out = Vec::new();
    let mut add = |id: String, key: &str, line: &str, body: String, kind: Kind| {
        out.push(Notice { id, key: key.into(), title: format!("{}: {line}", key_label(key)), body, kind });
    };
    for r in snap.runs.values() {
        let has_qa = !snap.config.board(&r.board).qa_lane().is_empty();
        let at = format!("{}|{:?}|{}|{}", r.key, r.phase, r.phase_since, r.pending_requests > 0);
        let fix = r.last_fix().filter(|_| r.phase == Phase::Passed || (r.phase == Phase::ImplDone && !has_qa));
        match r.phase {
            _ if fix.is_some() => fix.into_iter().for_each(|e| add(at.clone(), &r.key, &e.text, clip(&e.detail, 140), Kind::Done)),
            // The user did it: no news.
            Phase::Stopped => {}
            Phase::Passed if r.done_by_user() => {}
            Phase::ImplDone if !has_qa => add(at, &r.key, "Finished", r.impl_thread.as_ref().map_or(r.branch.clone(), |t| t.branch.clone()), Kind::Done),
            Phase::Passed => add(at, &r.key, "QA passed", clip(&r.qa_summary, 140), Kind::Done),
            _ => {
                if let Some((line, body)) = run_need(r, has_qa) {
                    add(at, &r.key, &line, body, Kind::Needs);
                }
            }
        }
        if let Some(mr) = r.mr.as_ref().filter(|m| m.state == "opened" && m.pipeline_status == "failed") {
            add(format!("{}|pipeline|{}|{}", r.key, mr.iid, mr.pipeline_id), &r.key, "pipeline failed", format!("Merge request !{}", mr.iid), Kind::Needs);
        }
        // Saved with the run, so a restart does not tell it again.
        if let Some(e) = r.events.iter().rfind(|e| e.kind == "review") {
            let body = if e.detail.is_empty() { e.items.join("\n") } else { e.detail.clone() };
            add(format!("{}|review|{}", r.key, e.at), &r.key, &e.text, clip(&body, 160), Kind::Review);
        }
        if r.mr_step == "error" {
            add(format!("{}|mr|{}", r.key, r.mr_error), &r.key, "could not open the merge request", clip(&r.mr_error, 160), Kind::Needs);
        }
    }
    for x in snap.action_runs.iter().filter(|x| !x.cleared) {
        let needs = matches!(x.state.as_str(), "waits" | "input");
        if needs || (x.state == "ok" && matches!(x.kind.as_str(), "agent" | "stage")) {
            let (line, body) = action_line(x);
            // A result that the user handled (waits, then ok) is not new.
            add(format!("{}|{}", x.id, if x.state == "input" { "asks" } else { "end" }), &x.key, &line, body, if needs { Kind::Needs } else { Kind::Done });
        }
    }
    out
}

/// Follows the state from the start of the app to its end.
pub async fn watch(sh: S) {
    // What was there at the start is not news.
    let mut seen: Option<HashSet<String>> = None;
    let mut last_count = None;
    loop {
        CHANGED.notified().await;
        // Many changes come together: one look for all of them.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let snap = sh.snapshot();
        if snap.starting {
            continue;
        }
        let needs = if snap.board { needs(&snap) } else { vec![] };
        if last_count != Some(needs.len()) {
            title(&sh, needs.len(), last_count.is_some_and(|n| needs.len() > n));
            last_count = Some(needs.len());
        }
        crate::background::draw_tray(&sh, &snap, &needs);
        let all = notices(&snap);
        let ids: HashSet<String> = all.iter().map(|n| n.id.clone()).collect();
        if let Some(old) = seen.replace(ids) {
            for n in all.into_iter().filter(|n| !old.contains(&n.id)) {
                tell(&sh, n);
            }
        }
    }
}

/// "(2) Prompt Factory" when tickets wait for the user; the task bar shows it.
fn title(sh: &S, count: usize, more: bool) {
    let Some(w) = sh.app.get_webview_window("main") else { return };
    let _ = w.set_title(&if count > 0 { format!("({count}) Prompt Factory") } else { "Prompt Factory".into() });
    if more && !w.is_focused().unwrap_or(true) {
        let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

/// Shows the notification, and runs the user's action for it. In the window
/// that has the focus, a toast already says it; the action runs always,
/// because the app cannot know if the user is at the computer.
fn tell(sh: &S, n: Notice) {
    let cfg = sh.config();
    let on = match n.kind {
        Kind::Needs => cfg.system.notify_needs,
        Kind::Done => cfg.system.notify_done,
        Kind::Review => cfg.system.notify_review,
    };
    if !on {
        return;
    }
    let focused = sh.app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
    if !focused {
        let (app, n) = (sh.app.clone(), n.clone());
        tauri::async_runtime::spawn(async move {
            if let Err(e) = show(&app, &n.key, &n.title, &n.body).await {
                crate::debug::error("notify", &format!("{}: {e:#}", n.title));
            }
        });
    }
    let action = cfg.actions.iter().find(|a| a.id == cfg.system.notify_action && a.kind != ActionKind::Agent).cloned();
    if let Some(a) = action {
        let sh = sh.clone();
        tauri::async_runtime::spawn(async move {
            let board = sh.board(&sh.board_of(&n.key));
            // Not "by hand": the window shows no toast when it works.
            let mut mv = Moving { by_hand: false, ..Moving::by_hand(&sh, &board, &n.key) };
            mv.message = if n.body.is_empty() { n.title } else { format!("{}. {}", n.title, n.body) };
            actions::run(&sh, &n.key, &a, &mv).await;
        });
    }
}

/// Settings → App → System → Send a test.
pub async fn test(app: &tauri::AppHandle) -> Result<()> {
    show(app, "", "Prompt Factory", "Notifications work. A click on one opens its ticket.").await
}

/// Shows a desktop notification. A click on it shows the window and opens the
/// ticket. Returns when the system accepted it, not when it closes.
#[cfg(not(any(target_os = "macos", windows)))]
async fn show(app: &tauri::AppHandle, key: &str, title: &str, body: &str) -> Result<()> {
    use anyhow::{Context, bail};
    let mut child = tokio::process::Command::new("notify-send")
        .args(["--app-name=Prompt Factory", "--icon=dialog-information", "--action=default=Open ticket", "--wait", "--", title, body])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("Could not start notify-send. Install libnotify")?;
    // It waits for the click. An end with an error in the first second: nothing was shown.
    if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(1), child.wait()).await
        && !status.success()
    {
        let out = child.wait_with_output().await?;
        bail!("notify-send failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let (app, key) = (app.clone(), key.to_string());
    tauri::async_runtime::spawn(async move {
        if let Ok(out) = child.wait_with_output().await
            && String::from_utf8_lossy(&out.stdout).trim() == "default"
        {
            crate::background::open_ticket(&app, &key);
        }
    });
    Ok(())
}

#[cfg(target_os = "macos")]
async fn show(app: &tauri::AppHandle, key: &str, title: &str, body: &str) -> Result<()> {
    use anyhow::{anyhow, bail};
    use mac_usernotifications::{Action, Notification, check_bundle, request_auth};
    check_bundle().map_err(|e| anyhow!("macOS shows notifications only for the installed app: {e}"))?;
    // macOS asks the user the first time only.
    if !request_auth().await.map_err(|e| anyhow!("macOS did not answer: {e}"))? {
        bail!("macOS does not let Prompt Factory show notifications. Allow it in System Settings → Notifications.");
    }
    let mut n = Notification::new().title(title).message(body).default_sound();
    if !key.is_empty() {
        // With a button, macOS tells the app about each click.
        n = n.action(Action::button("open", "Open ticket"));
    }
    let sent = n.send().await.map_err(|e| anyhow!("macOS refused the notification: {e}"))?;
    let (app, key) = (app.clone(), key.to_string());
    tauri::async_runtime::spawn(async move {
        // "Clear All" gives no answer: stop the wait after half a day.
        if let Ok(Ok(r)) = tokio::time::timeout(Duration::from_secs(12 * 3600), sent.response()).await
            && (r.is_default_action() || r.action_identifier == "open")
        {
            crate::background::open_ticket(&app, &key);
        }
    });
    Ok(())
}

#[cfg(windows)]
async fn show(app: &tauri::AppHandle, key: &str, title: &str, body: &str) -> Result<()> {
    use tauri_winrt_notification::Toast;
    // The installers give the Start menu shortcut this id. A build that is not installed has none.
    let id = if cfg!(debug_assertions) { Toast::POWERSHELL_APP_ID.to_string() } else { app.config().identifier.clone() };
    let (app, key, title, body) = (app.clone(), key.to_string(), title.to_string(), body.to_string());
    tokio::task::spawn_blocking(move || {
        Toast::new(&id)
            .title(&title)
            .text1(&body)
            .on_activated(move |_| {
                crate::background::open_ticket(&app, &key);
                Ok(())
            })
            .show()
            .map_err(|e| anyhow::anyhow!("Windows refused the notification: {e}"))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(phase: Phase) -> Run {
        Run { key: "PF-1".into(), phase, question: "Which\n color?".into(), findings: vec!["a".into()], ..Default::default() }
    }

    #[test]
    fn a_run_waits_for_the_user_in_these_states() {
        let line = |r: &Run, qa| run_need(r, qa).map(|x| x.0);
        assert_eq!(run_need(&run(Phase::NeedsInput), true), Some(("Waiting for you".into(), "Which color?".into())));
        assert_eq!(line(&Run { pending_requests: 1, ..run(Phase::NeedsInput) }, true).as_deref(), Some("Waiting for approval"));
        assert_eq!(line(&Run { waiting_on: Agent::Qa, ..run(Phase::NeedsInput) }, true).as_deref(), Some("QA waiting for you"));
        assert_eq!(line(&run(Phase::NeedsYou), true).as_deref(), Some("QA failed · 1 finding"));
        assert_eq!(line(&run(Phase::ImplDone), true).as_deref(), Some("Ready for QA"));
        // With no QA step, a finished agent does not wait.
        assert_eq!(line(&run(Phase::ImplDone), false), None);
        for p in [Phase::Implementing, Phase::Qa, Phase::Passed] {
            assert_eq!(line(&run(p), true), None);
        }
    }

    #[test]
    fn a_fix_of_the_merge_request_is_not_a_new_qa_pass() {
        let mut r = run(Phase::Passed);
        r.event("done", "Implementation finished");
        assert!(r.last_fix().is_none());
        r.event("pass", "QA passed · round 1");
        assert!(r.last_fix().is_none());
        r.event("start", "Sent 1 review comment");
        r.event("done", "The agent answered the review comments");
        r.event("review", "1 new review comment");
        assert_eq!(r.last_fix().unwrap().text, "The agent answered the review comments");
        r.event("qa", "QA started");
        assert!(r.last_fix().is_none());
    }

    #[test]
    fn a_key_of_a_merge_request_is_short() {
        assert_eq!(key_label("group/sub/app!12"), "app!12");
        assert_eq!(key_label("PF-1"), "PF-1");
    }
}
