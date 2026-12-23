//! Runs the turns of a run's agents, and reads the implementation agent's result.

use super::lanes::ticket_lane;
use super::model::{Agent, Pending, Phase, ThreadRef, WORK_DONE};
use super::moves::{after_steps, arrive, lane_starts};
use super::mrs::{request_mr, store_mr, ticket_mr};
use super::qa::{on_qa_result, start_qa_in};
use super::reviews::{REVIEW, read_one, take_answers};
use super::state::S;
use crate::actions::now;
use crate::config::step;
use crate::prompts;
use crate::store::json_list;
use crate::t3::{TurnResult, TurnTarget};
use anyhow::Result;
use serde_json::Value;

pub(super) fn spawn_turn(sh: S, key: String, agent: Agent, target: TurnTarget, message: String) {
    sh.live.lock().unwrap().insert(key.clone());
    let pending = Pending { agent, title: target.title(), started_at: now() };
    sh.update(&key, |r| {
        r.pending = Some(pending.clone());
        r.pending_requests = 0;
        r.no_change = false;
        r.set_phase(if agent == Agent::Qa {
            Phase::Qa
        } else {
            Phase::Implementing
        });
    });

    // A new thread's id is known only when `--wait` returns. Find it sooner
    // by its title so the UI can link to it while the agent works.
    if let TurnTarget::Start {
        project_id, title, ..
    } = &target
    {
        let (sh2, key2, project_id, title) =
            (sh.clone(), key.clone(), project_id.clone(), title.clone());
        tauri::async_runtime::spawn(async move {
            let known = || {
                let run = sh2.get_run(&key2);
                run.and_then(|r| r.thread(agent).map(|t| !t.id.is_empty())).unwrap_or(true) || !sh2.is_live(&key2)
            };
            let Some(t) = sh2.t3.find_new_thread(&project_id, &title, 60, known).await else { return };
            let state = sh2.t3.thread_show(&t.id).await.ok();
            sh2.update(&key2, |r| {
                let slot = r.thread_mut(agent);
                if slot.as_ref().map(|x| x.id.is_empty()).unwrap_or(true) {
                    *slot = Some(ThreadRef {
                        id: t.id.clone(),
                        title: t.title.clone(),
                        link: t.link.clone(),
                        branch: state.as_ref().map(|s| s.branch.clone()).unwrap_or_default(),
                        worktree_path: state.as_ref().map(|s| s.worktree_path.clone()).unwrap_or_default(),
                    });
                }
            });
        });
    }

    let review = sh.get_run(&key).is_some_and(|r| r.fixing == REVIEW);
    let schema = match agent {
        Agent::Implement => prompts::implement_schema(review),
        Agent::Qa => prompts::qa_schema(),
    };
    tauri::async_runtime::spawn(async move {
        let res = crate::threads::stoppable(&crate::threads::run_handle(&key), sh.t3.run_turn(&target, &message, &schema)).await;
        sh.settling.lock().unwrap().insert(key.clone());
        sh.live.lock().unwrap().remove(&key);
        handle_result(&sh, &key, agent, res).await;
        sh.settling.lock().unwrap().remove(&key);
    });
}

async fn handle_result(sh: &S, key: &str, agent: Agent, res: Result<TurnResult>) {
    // The user stopped the agent: the turn's end changes nothing.
    if sh.get_run(key).is_some_and(|r| r.phase == Phase::Stopped) {
        let id = res.as_ref().map(|r| r.thread_id.clone()).unwrap_or_default();
        sh.update(key, |r| {
            r.pending = None;
            let t = r.thread_mut(agent).get_or_insert_with(ThreadRef::default);
            if t.id.is_empty() {
                t.id = id;
            }
        });
        return;
    }
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            sh.update(key, |r| {
                r.pending = None;
                r.fail_retryable();
                r.event("error", "The T3 Code CLI failed").detail = e.to_string();
            });
            return;
        }
    };

    // Learn the thread's id, link, branch and worktree.
    let state = if res.thread_id.is_empty() {
        None
    } else {
        sh.t3.thread_show(&res.thread_id).await.ok()
    };
    let auto = sh.get_run(key).map(|r| r.auto_repo).unwrap_or(false);
    sh.update(key, |r| {
        r.pending = None;
        if let Some(s) = &state {
            r.seen_run_id = s.latest_run_id.clone();
            r.pending_requests = s.pending_requests;
            let slot = r.thread_mut(agent);
            let t = slot.get_or_insert_with(ThreadRef::default);
            t.id = s.id.clone();
            t.title = s.title.clone();
            t.link = s.link.clone();
            // In "find the repository" mode the T3 folder is only scratch;
            // the agent reports the real branch and worktree.
            if !auto {
                if !s.branch.is_empty() {
                    t.branch = s.branch.clone();
                }
                if !s.worktree_path.is_empty() {
                    t.worktree_path = s.worktree_path.clone();
                }
            }
        } else if !res.thread_id.is_empty() {
            r.thread_mut(agent)
                .get_or_insert_with(ThreadRef::default)
                .id = res.thread_id.clone();
        }
    });

    match res.exit_code {
        2 => {
            let q = if res.reply.trim().is_empty() {
                state
                    .as_ref()
                    .map(|s| s.last_assistant.clone())
                    .unwrap_or_default()
            } else {
                res.reply.clone()
            };
            sh.update(key, |r| {
                r.waiting_on = agent;
                r.question = q.clone();
                r.set_phase(Phase::NeedsInput);
                // The same state names as the board (DESIGN.md → State names).
                let text = if r.pending_requests > 0 {
                    "Waits for approval in T3 Code"
                } else if agent == Agent::Qa {
                    "QA agent waits for your answer"
                } else {
                    "Waits for your answer"
                };
                r.event("question", text).detail = q;
            });
            return;
        }
        0 => {}
        _ => {
            let msg = [res.error.as_str(), res.reply.as_str()]
                .into_iter()
                .find(|s| !s.trim().is_empty())
                .unwrap_or("The agent run failed.")
                .to_string();
            sh.update(key, |r| {
                r.set_phase(Phase::Failed);
                r.event(
                    "error",
                    format!(
                        "{} run failed",
                        if agent == Agent::Qa {
                            "QA"
                        } else {
                            "Implementation"
                        }
                    ),
                )
                .detail = msg;
            });
            return;
        }
    }

    let out = res.output.clone().unwrap_or(Value::Null);
    match agent {
        Agent::Implement => on_impl_result(sh, key, &out, &res.reply).await,
        Agent::Qa => on_qa_result(sh, key, &out, &res.reply).await,
    }
}

pub(super) fn str_field(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().trim().to_string()
}

async fn on_impl_result(sh: &S, key: &str, out: &Value, reply: &str) {
    let result = str_field(out, "result");
    let summary = str_field(out, "summary");
    let question = str_field(out, "question");
    let (repo, worktree, branch, base) = (
        str_field(out, "repository"),
        str_field(out, "worktree"),
        str_field(out, "branch"),
        str_field(out, "base_branch"),
    );
    sh.update(key, |r| {
        if !repo.is_empty() && (r.auto_repo || r.project_root.is_empty()) {
            if r.project_root != repo {
                let name = std::path::Path::new(&repo)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                r.event("info", format!("The agent chose the repository {name}"))
                    .detail = repo.clone();
                r.project_title = name;
            }
            r.project_root = repo.clone();
        }
        if r.auto_repo {
            let t = r.impl_thread.get_or_insert_with(ThreadRef::default);
            if !worktree.is_empty() {
                t.worktree_path = worktree.clone();
            }
            if !branch.is_empty() {
                t.branch = branch.clone();
                r.branch = branch.clone();
            }
            if !base.is_empty() {
                r.base_branch = base.clone();
            }
        }
        if r.fixing == REVIEW {
            return take_answers(r, json_list(&out["replies"]));
        }
        // The developer's reply to each finding of the last round.
        let mut disputed = 0;
        for item in json_list(&out["replies"]) {
            let n = item["finding"].as_u64().unwrap_or(0) as usize;
            let Some(f) = n.checked_sub(1).and_then(|i| r.finding_info.get_mut(i)) else { continue };
            let reason = item["reason"].as_str().unwrap_or_default().trim();
            f.reply = if item["status"].as_str() == Some("wont_fix") {
                disputed += 1;
                format!("won't fix: {}", if reason.is_empty() { "no reason given" } else { reason })
            } else {
                "fixed".into()
            };
        }
        if disputed > 0 {
            let items: Vec<String> = r
                .finding_info
                .iter()
                .filter(|f| f.reply.starts_with("won't fix"))
                .map(|f| format!("{} → {}", f.text, f.reply))
                .collect();
            let e = r.event("info", format!("The developer disputes {disputed} finding{}", if disputed == 1 { "" } else { "s" }));
            e.items = items;
        }
    });
    // Nothing to commit: no QA, no merge request. Only for the first work
    // on the ticket; in a fix round the branch already has commits.
    let first_work = sh
        .get_run(key)
        .is_some_and(|r| r.round == 1 && r.fixing.is_empty() && r.mr.is_none());
    if result == "no_change" && first_work {
        sh.update(key, |r| {
            r.impl_summary = summary.clone();
            r.waiting_on = Agent::Implement;
            r.question = summary.clone();
            r.no_change = true;
            r.set_phase(Phase::NeedsInput);
            r.event("question", "No code change needed").detail = summary.clone();
        });
        return;
    }
    if result != "done" && result != "no_change" {
        let q = if !question.is_empty() {
            question
        } else if !summary.is_empty() {
            summary
        } else {
            reply.trim().to_string()
        };
        sh.update(key, |r| {
            r.waiting_on = Agent::Implement;
            r.question = q.clone();
            r.set_phase(Phase::NeedsInput);
            r.event("question", "Waits for your answer").detail = q;
        });
        return;
    }
    // A fix of the merge request: back to where the run was, with no QA.
    if let Some(run) = sh.get_run(key).filter(|r| !r.fixing.is_empty()) {
        let text = match run.fixing.as_str() {
            "conflicts" => "The agent fixed the merge conflicts",
            REVIEW => "The agent answered the review comments",
            _ => "The agent fixed the pipeline",
        };
        sh.update(key, |r| {
            r.fixing.clear();
            r.fix_comments.clear();
            let back = r.fix_from.take().unwrap_or(Phase::Passed);
            r.set_phase(back);
            r.event("done", text).detail = summary.clone();
        });
        if let (Ok(gl), Some(mr)) = (sh.gitlab(), ticket_mr(sh, key))
            && let Ok(new) = gl.refresh(&mr).await
        {
            store_mr(sh, key, new);
            read_one(sh, &gl, key).await;
        }
        return;
    }
    let board = sh.board_of(key);
    let b = sh.board(&board);
    // The pipeline's next lane (by place: from the lane where the card is).
    // A lane that starts QA needs QA on for this run.
    let here = ticket_lane(sh, &board, key);
    let next = b.target(&b.automation.after_agent, &here).and_then(|id| b.lane(&id).cloned());
    let starts_qa = next.as_ref().is_some_and(|l| lane_starts(&b, &l.id, &here, step::START_QA));
    let go = sh
        .update(key, |r| {
            r.impl_summary = summary.clone();
            r.question.clear();
            r.event("done", WORK_DONE).detail = summary.clone();
            let qa = starts_qa;
            let go = next.is_some() && (!qa || r.qa_enabled);
            if !(go && qa) {
                r.set_phase(Phase::ImplDone);
            }
            go
        })
        .unwrap_or(false);
    // A draft merge request as soon as the work exists, when the start dialog
    // asked for one. Later rounds push to it (see `findings_message`).
    if let Some(r) = sh.get_run(key)
        && r.mr_early
        && r.mr.is_none()
        && r.round == 1
    {
        request_mr(sh, key).await;
    }
    let Some(lane) = next.filter(|_| go) else { return };
    if starts_qa {
        if let Err(e) = start_qa_in(sh, key, &lane.id).await {
            sh.update(key, |r| {
                r.fail_retryable();
                r.event("error", "Could not start the QA agent").detail = e.to_string();
            });
        }
    } else {
        let from = arrive(sh, key, &lane.id).await;
        after_steps(sh, &board, key, &lane.id, &from);
    }
}
