//! The background loops, and the state of the agent threads.

use super::connect::{restore, restore_gitlab};
use super::model::{Agent, Phase, Run, ThreadRef};
use super::mrs::{discover_mrs, refresh_mrs};
use super::reviews::read_reviews;
use super::state::S;
use super::sync::sync;
use super::talk::recover;
use super::turns::stopped;
use crate::t3::ThreadState;
use std::time::Duration;

/// Checks runs that no CLI process waits for: after an app restart, or when
/// the user answered or continued the agent inside T3 Code.
pub async fn watch_once(sh: &S) {
    let keys: Vec<String> = sh.runs.lock().unwrap().keys().cloned().collect();
    for key in keys {
        if sh.is_live(&key) {
            continue;
        }
        let Some(run) = sh.get_run(&key) else { continue };
        let Some(agent) = run.active_agent() else {
            continue;
        };
        let thread_id = run.thread(agent).map(|t| t.id.clone()).unwrap_or_default();
        if thread_id.is_empty() {
            if let Some(p) = &run.pending {
                // The app stopped before it learned the thread id. Find it by title.
                if let Ok(list) = sh.t3.thread_list(&run.project_id).await
                    && let Some(t) = list.into_iter().find(|t| t.title == p.title)
                {
                    sh.update(&run.key, |r| {
                        *r.thread_mut(agent) = Some(ThreadRef {
                            id: t.id,
                            title: t.title,
                            link: t.link,
                            ..Default::default()
                        });
                    });
                    continue;
                }
                let age = chrono::DateTime::parse_from_rfc3339(&p.started_at)
                    .map(|d| chrono::Utc::now().signed_duration_since(d).num_minutes())
                    .unwrap_or(0);
                if age > 10 {
                    sh.update(&run.key, |r| {
                        r.pending = None;
                        r.set_phase(Phase::Failed);
                        r.event("error", "The agent thread was not found in T3 Code.");
                    });
                }
            }
            continue;
        }
        let Ok(state) = sh.t3.thread_show(&thread_id).await else {
            continue;
        };
        apply_thread_state(sh, &run, agent, &state);
        // The run changed while T3 Code answered: this state can be older than the run.
        let same = |r: Run| r.phase == run.phase && r.seen_run_id == run.seen_run_id;
        if sh.is_live(&key) || sh.is_settling(&key) || !sh.get_run(&key).is_some_and(same) {
            continue;
        }
        let new_run = state.latest_run_id != run.seen_run_id;
        let waits = matches!(run.phase, Phase::NeedsInput | Phase::Stopped);
        // An answer to a question or an approval in T3 Code continues the same run.
        let answered = run.pending_requests > 0 && state.pending_requests == 0;
        if waits && !new_run && !answered {
            continue;
        }
        if state.is_busy() || state.pending_requests > 0 {
            // The user went on with the agent inside T3 Code.
            if waits && state.is_busy() {
                sh.update(&run.key, |r| {
                    r.question.clear();
                    r.set_phase(if agent == Agent::Qa { Phase::Qa } else { Phase::Implementing });
                    r.event("answer", if run.phase == Phase::Stopped { "You continued in T3 Code" } else { "You answered in T3 Code" });
                });
            }
        } else if state.is_stopped() {
            if run.phase != Phase::Stopped {
                stopped(sh, &run.key, agent);
            }
            sh.update(&run.key, |r| r.seen_run_id = state.latest_run_id.clone());
        } else if !state.is_failed() {
            let _ = recover(sh, &run.key, agent);
        } else if !waits {
            sh.update(&run.key, |r| {
                r.set_phase(Phase::Failed);
                r.event("error", format!("The agent thread ended with status \"{}\"", state.status));
            });
        }
    }
}

fn apply_thread_state(sh: &S, run: &Run, agent: Agent, s: &ThreadState) {
    let cur = run.thread(agent).cloned().unwrap_or_default();
    // In "find the repository" mode T3's folder is scratch; keep what the agent reported.
    let s = &if run.auto_repo {
        ThreadState {
            branch: String::new(),
            worktree_path: String::new(),
            ..s.clone()
        }
    } else {
        s.clone()
    };
    let changed = (!s.link.is_empty() && cur.link != s.link)
        || (!s.branch.is_empty() && cur.branch != s.branch)
        || (!s.worktree_path.is_empty() && cur.worktree_path != s.worktree_path)
        || run.pending_requests != s.pending_requests;
    if !changed {
        return;
    }
    sh.update(&run.key, |r| {
        r.pending_requests = s.pending_requests;
        let t = r.thread_mut(agent).get_or_insert_with(ThreadRef::default);
        if !s.link.is_empty() {
            t.link = s.link.clone();
        }
        if !s.branch.is_empty() {
            t.branch = s.branch.clone();
        }
        if !s.worktree_path.is_empty() {
            t.worktree_path = s.worktree_path.clone();
        }
        if t.title.is_empty() {
            t.title = s.title.clone();
        }
    });
}

/// Starts the background loops: thread watcher and Jira sync.
pub fn start_loops(sh: S) {
    let sh1 = sh;
    tauri::async_runtime::spawn(async move {
        restore(&sh1).await;
        restore_gitlab(&sh1).await;
        *sh1.starting.lock().unwrap() = false;
        sh1.emit();
        let sh2 = sh1.clone();
        tauri::async_runtime::spawn(async move {
            crate::sources::sync(&sh2).await;
            discover_mrs(&sh2).await;
            read_reviews(&sh2).await;
        });
        let mut tick: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(6)).await;
            tick += 1;
            watch_once(&sh1).await;
            // Live runs: refresh their thread links and approval state every ~30s.
            if tick.is_multiple_of(5) {
                let live: Vec<Run> = {
                    let keys = sh1.live.lock().unwrap().clone();
                    sh1.runs
                        .lock()
                        .unwrap()
                        .values()
                        .filter(|r| keys.contains(&r.key))
                        .cloned()
                        .collect()
                };
                for run in live {
                    if let Some(agent) = run.active_agent()
                        && let Some(id) = run
                            .thread(agent)
                            .map(|t| t.id.clone())
                            .filter(|i| !i.is_empty())
                        && let Ok(st) = sh1.t3.thread_show(&id).await
                    {
                        apply_thread_state(&sh1, &run, agent, &st);
                    }
                }
            }
            // Autopilot every 30 s.
            if tick.is_multiple_of(5) {
                crate::autopilot::tick(&sh1).await;
            }
            // GitLab merge requests every 60 s.
            if tick.is_multiple_of(10) {
                crate::sources::sync(&sh1).await;
                refresh_mrs(&sh1).await;
                discover_mrs(&sh1).await;
                read_reviews(&sh1).await;
                crate::worktrees::after_merge(&sh1);
            }
            // Jira every 60 s.
            if tick.is_multiple_of(10) && sh1.jira.lock().unwrap().is_some() {
                let _ = sync(&sh1).await;
            } else {
                sh1.emit(); // keeps the T3 status and elapsed times fresh
            }
        }
    });
}
