//! The merge requests of the runs: open, find, refresh, fix and merge.

use super::dispatch::add_note;
use super::model::{Agent, Phase, Run};
use super::qa::mark_mr_ready;
use super::state::{FoundMr, S};
use super::turns::{spawn_turn, str_field};
use crate::gitlab::{GitLab, MergeRequest};
use crate::prompts;
use crate::t3::TurnTarget;
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::time::Duration;

fn mr_failed(sh: &S, key: &str, e: &anyhow::Error) {
    sh.update(key, |r| {
        r.mr_step = "error".into();
        r.mr_error = e.to_string();
        r.event("error", "Could not open the merge request").detail = e.to_string();
    });
}

/// Opens a merge request for the run's branch. With GitLab connected, the
/// agent pushes and Prompt Factory opens it; else the agent opens it. Errors go on the run.
pub(super) async fn request_mr(sh: &S, key: &str) {
    let Some(run) = sh.get_run(key) else { return };
    if sh.gitlab.lock().unwrap().is_some() {
        if let Err(e) = open_mr(sh, key).await {
            mr_failed(sh, key, &e);
        }
    } else if let Some(t) = run.impl_thread.as_ref().filter(|t| !t.id.is_empty()) {
        let res = sh.t3.send_no_wait(&t.id, &prompts::pr_message(key)).await;
        match res {
            Ok(()) => sh.event(key, "info", "Asked the implementation agent to open a pull request"),
            Err(e) => sh.event_detail(key, "error", "Could not ask for a pull request", e.to_string()),
        }
    }
}

/// Asks the implementation agent to push its branch, then opens a merge
/// request in GitLab and links it in Jira. Errors after the start are
/// recorded on the run.
pub async fn open_mr(sh: &S, key: &str) -> Result<()> {
    let gl = sh.gitlab()?;
    let run = sh.run_of(key)?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    if run.mr.as_ref().is_some_and(|m| m.state == "opened") {
        // Opened before QA: after a pass it becomes ready; else nothing to do.
        if run.phase == Phase::Passed {
            mark_mr_ready(sh, key).await;
        } else {
            sh.event(key, "info", "The merge request is already open");
        }
        return Ok(());
    }
    let thread = run
        .impl_thread
        .clone()
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The implementation thread is unknown."))?;
    let branch = run.work_branch();
    sh.live.lock().unwrap().insert(key.to_string());
    sh.update(key, |r| {
        r.mr_step = "pushing".into();
        r.mr_error.clear();
        r.event("info", "Asked the agent to push the branch");
    });
    let res = sh
        .t3
        .run_turn(
            &TurnTarget::Send {
                thread_id: thread.id.clone(),
            },
            &prompts::push_message(
                key,
                &branch,
                if thread.worktree_path.is_empty() {
                    &run.project_root
                } else {
                    &thread.worktree_path
                },
                if sh.board(&run.board).qa_lane().is_empty() { None } else { Some(run.phase == Phase::Passed) },
            ),
            &prompts::push_schema(),
        )
        .await;
    sh.live.lock().unwrap().remove(key);

    let made = async {
        let res = res?;
        match res.exit_code {
            0 => {}
            2 => bail!("The agent asks a question in T3 Code instead of pushing. Answer it there, then try again."),
            _ => bail!("The push turn failed. {}", res.error.trim()),
        }
        let out = res.output.unwrap_or(Value::Null);
        if str_field(&out, "result") != "pushed" {
            let why = [str_field(&out, "detail"), res.reply.trim().to_string()]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_else(|| "no reason given".into());
            bail!("The agent could not push the branch: {why}");
        }
        let remote_url = str_field(&out, "remote_url");
        let pushed = match str_field(&out, "branch") {
            b if b.is_empty() => branch.clone(),
            b => b,
        };
        let path = crate::gitlab::project_path(&remote_url, gl.base()).ok_or_else(|| {
            anyhow!(
                "The repository's remote ({remote_url}) is not on {}. Prompt Factory opens merge requests only there.",
                gl.base()
            )
        })?;
        let project = gl.project(&path).await?;
        let target = match run.base_branch.trim() {
            "" => project.default_branch.clone(),
            b => b
                .strip_prefix("origin/")
                .unwrap_or(b)
                .to_string(),
        };
        if let Some(mr) = gl.find_open_mr(&project, &pushed).await? {
            return Ok((gl.refresh(&mr).await.unwrap_or(mr), false));
        }
        // Only a sure "no commits" stops it: a failed compare does not.
        if gl.commits_ahead(&project, &target, &pushed).await.ok() == Some(0) {
            bail!("The branch {pushed} has no commits that are not on {target}, so Prompt Factory did not open a merge request.");
        }
        let ticket = sh.ticket(key);
        let summary = ticket.as_ref().map(|t| t.summary.clone()).unwrap_or(run.summary.clone());
        let url = ticket.as_ref().map(|t| t.url.clone()).unwrap_or_default();
        let mut desc = format!("Jira: [{key}]({url})\n\n");
        if !run.impl_summary.trim().is_empty() {
            desc.push_str(&format!("{}\n\n", run.impl_summary.trim()));
        }
        let qa_summary = sh.get_run(key).map(|r| r.qa_summary).unwrap_or_default();
        if !qa_summary.trim().is_empty() {
            desc.push_str(&format!("**QA (round {}):** {}\n\n", run.round, qa_summary.trim()));
        }
        if sh.config().git.attribution {
            desc.push_str("_Opened by Prompt Factory._");
        }
        let desc = desc.trim_end();
        // Before QA passes, a draft: it becomes ready after the pass. A board
        // with no QA step has no pass to wait for.
        let draft = sh.get_run(key).is_some_and(|r| r.phase != Phase::Passed && !sh.board(&r.board).qa_lane().is_empty());
        let title = format!("{}{key}: {summary}", if draft { "Draft: " } else { "" });
        let mr = gl.create_mr(&project, &pushed, &target, &title, desc).await?;
        Ok((gl.refresh(&mr).await.unwrap_or(mr), true))
    }
    .await;

    match made {
        Ok((mr, created)) => {
            sh.update(key, |r| {
                r.mr = Some(mr.clone());
                r.mr_step.clear();
                r.event(
                    "pr",
                    format!(
                        "Merge request !{} {}",
                        mr.iid,
                        if created { "opened" } else { "found" }
                    ),
                )
                .detail = mr.web_url.clone();
            });
            if created && (sh.jira().is_ok() || sh.is_local(key)) {
                let credit = if sh.config().git.attribution { " (Prompt Factory)" } else { "" };
                let text = format!("Merge request{credit}: {}", mr.web_url);
                if let Err(e) = add_note(sh, key, &text).await {
                    sh.event_detail(key, "error", "Could not add the MR link to Jira", e.to_string());
                }
            }
        }
        Err(e) => mr_failed(sh, key, &e),
    }
    Ok(())
}

/// Reads the state, pipeline and approvals of the open merge requests.
pub async fn refresh_mrs(sh: &S) {
    let Ok(gl) = sh.gitlab() else { return };
    let open: Vec<(String, MergeRequest)> = sh
        .runs
        .lock()
        .unwrap()
        .values()
        .filter_map(|r| {
            r.mr.clone()
                .filter(|m| m.state == "opened" || m.project_id == 0)
                .map(|m| (r.key.clone(), m))
        })
        .collect();
    let found: Vec<(String, MergeRequest)> = sh
        .found_mrs
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(k, f)| f.mr.clone().filter(|m| m.state == "opened").map(|m| (k.clone(), m)))
        .collect();
    for (key, old) in found {
        if let Ok(new) = gl.refresh(&old).await
            && new != old
        {
            store_mr(sh, &key, new);
        }
    }
    for (key, old) in open {
        let Ok(new) = gl.refresh(&old).await else {
            continue;
        };
        if new == old {
            continue;
        }
        sh.update(&key, |r| {
            if new.pipeline_status != old.pipeline_status {
                match new.pipeline_status.as_str() {
                    "success" => {
                        r.event("pass", "Pipeline passed").detail = new.pipeline_url.clone();
                    }
                    "failed" => {
                        r.event("fail", "Pipeline failed").detail = new.pipeline_url.clone();
                    }
                    _ => {}
                }
            }
            if new.state != old.state {
                match new.state.as_str() {
                    "merged" => {
                        r.event("pass", format!("Merge request !{} merged", new.iid));
                    }
                    "closed" => {
                        r.event("info", format!("Merge request !{} closed", new.iid));
                    }
                    _ => {}
                }
            }
            r.mr = Some(new.clone());
        });
    }
}

/// The run's MR wins, unless it is closed and search found one that is not.
pub(super) fn pick_mr<'a>(run: Option<&'a MergeRequest>, found: Option<&'a MergeRequest>) -> Option<&'a MergeRequest> {
    match (run, found) {
        (Some(r), Some(f)) if r.state == "closed" && f.state != "closed" => Some(f),
        (Some(r), _) => Some(r),
        (None, f) => f,
    }
}

/// The ticket's merge request, as the board shows it.
pub(crate) fn ticket_mr(sh: &S, key: &str) -> Option<MergeRequest> {
    let run = sh.get_run(key).and_then(|r| r.mr);
    let found = sh.found_mrs.lock().unwrap().get(key).and_then(|f| f.mr.clone()).or_else(|| crate::sources::card_mr(sh, key));
    pick_mr(run.as_ref(), found.as_ref()).cloned()
}

/// Keeps a newer copy of a ticket's MR where it came from: the run or the search.
pub(super) fn store_mr(sh: &S, key: &str, mr: MergeRequest) {
    let on_run = sh
        .get_run(key)
        .and_then(|r| r.mr)
        .is_some_and(|m| m.project_id == mr.project_id && m.iid == mr.iid);
    if on_run {
        sh.update(key, |r| r.mr = Some(mr));
    } else {
        sh.found_mrs.lock().unwrap().insert(
            key.to_string(),
            FoundMr { mr: Some(mr), checked: std::time::Instant::now(), searched: true },
        );
        sh.emit();
    }
}

/// The MR that T3 Code links to a thread, as far as T3 Code knows it.
fn mr_from_thread(p: &crate::t3::ThreadPr) -> MergeRequest {
    MergeRequest {
        project_path: p.repository.clone(),
        iid: p.number,
        web_url: p.url.clone(),
        state: match p.state.as_str() {
            "open" | "opened" => "opened".into(),
            "merged" | "closed" => p.state.clone(),
            _ => String::new(),
        },
        can_merge: true,
        ..Default::default()
    }
}

/// Keeps the merge request that T3 Code links to a run's thread on the run:
/// an open one first, else the newest. Only ones on the connected GitLab.
async fn adopt_thread_mrs(sh: &S, key: &str, mut prs: Vec<crate::t3::ThreadPr>) {
    let gl = sh.gitlab().ok();
    prs.retain(|p| gl.as_ref().is_none_or(|g| g.owns(&p.url)));
    let Some(p) = prs
        .iter()
        .rev()
        .find(|p| p.state != "merged" && p.state != "closed")
        .or(prs.last())
    else {
        return;
    };
    let basic = mr_from_thread(p);
    // Keep what the run knows when it is the same MR; refresh_mrs reads it again.
    if sh
        .get_run(key)
        .and_then(|r| r.mr)
        .is_some_and(|m| m.iid == basic.iid && m.project_path == basic.project_path && m.state != "closed")
    {
        return;
    }
    let mr = match &gl {
        Some(g) => g.refresh(&basic).await.unwrap_or(basic),
        None => basic,
    };
    let n = mr.iid;
    let url = mr.web_url.clone();
    sh.update(key, |r| {
        r.mr = Some(mr);
        r.event("pr", format!("Merge request !{n}: linked to the agent's thread in T3 Code")).detail = url;
    });
}

/// Finds the merge request of each ticket on the board.
/// 1. A run's threads: T3 Code links the merge requests that an agent opens
///    to its thread. Prompt Factory keeps the MR on the run.
/// 2. GitLab, when the threads give none: the merge requests of the run's
///    branch (an MR that the agent, a skill or you opened, which T3 Code does
///    not link), then a search for the key in the titles and descriptions.
///    An MR of the run's branch goes on the run.
///
/// Threads are read each time. GitLab is asked at most every 3 minutes for a
/// ticket with a run branch, else every 10 minutes (30 after a find).
pub async fn discover_mrs(sh: &S) {
    let gl = sh.gitlab().ok();
    let mut keys: Vec<String> = sh.tickets.lock().unwrap().iter().map(|t| t.key.clone()).collect();
    // A card from a GitLab source has its MR already (see sources.rs).
    keys.extend(sh.tasks.lock().unwrap().tasks.iter().filter(|t| t.mr.is_none()).map(|t| t.key.clone()));
    let has_mr = |key: &str| sh.get_run(key).and_then(|r| r.mr).is_some_and(|m| m.state != "closed");
    let mut changed = false;
    for key in keys {
        if has_mr(&key) {
            continue;
        }
        let run = sh.get_run(&key);
        let threads: Vec<String> = run
            .iter()
            .flat_map(|r| [r.impl_thread.as_ref(), r.qa_thread.as_ref()])
            .flatten()
            .map(|t| t.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        // Threads are local and cheap to read: every time.
        if !threads.is_empty() {
            let mut prs = Vec::new();
            for id in &threads {
                if let Ok(st) = sh.t3.thread_show(id).await {
                    prs.extend(st.pull_requests);
                }
            }
            adopt_thread_mrs(sh, &key, prs).await;
            if has_mr(&key) {
                continue;
            }
        }
        let branch = run.as_ref().map(|r| r.work_branch()).unwrap_or_default();
        // GitLab: seldom.
        let due = sh.found_mrs.lock().unwrap().get(&key).is_none_or(|f| {
            let wait = match (&f.mr, branch.is_empty()) {
                (Some(_), _) => 30 * 60,
                (None, false) => 3 * 60,
                (None, true) => 10 * 60,
            };
            !f.searched || f.checked.elapsed() > Duration::from_secs(wait)
        });
        let mut pick: Option<MergeRequest> = None;
        if let Some(g) = gl.as_ref().filter(|_| due) {
            // GitLab cannot be reached (for example, no VPN): try next time.
            let by_branch = if branch.is_empty() { Ok(Vec::new()) } else { g.find_mrs_for_branch(&branch).await };
            let Ok(by_branch) = by_branch else { break };
            if let Some(m) = best_mr(&by_branch) {
                let m = if m.state == "opened" { g.refresh(&m).await.unwrap_or(m) } else { m };
                // The run's own MR: the run keeps it, like an MR that it opened.
                let (n, state, url) = (m.iid, if m.state == "opened" { "open" } else { "merged" }, m.web_url.clone());
                sh.update(&key, |r| {
                    r.mr = Some(m);
                    r.event("pr", format!("Merge request !{n} found: {state} for the branch {branch}")).detail = url;
                });
                sh.found_mrs.lock().unwrap().remove(&key);
                continue;
            }
            if pick.is_none() {
                let Ok(list) = g.find_mrs_for_key(&key).await else { break };
                if let Some(m) = best_mr(&list) {
                    pick = Some(if m.state == "opened" { g.refresh(&m).await.unwrap_or(m) } else { m });
                }
            }
        } else if gl.is_some() || (!threads.is_empty() && !due) {
            // Not due: the last result stays.
            continue;
        }
        let searched = !threads.is_empty() || gl.is_some();
        let before = sh.found_mrs.lock().unwrap().insert(
            key.clone(),
            FoundMr { mr: pick.clone(), checked: std::time::Instant::now(), searched },
        );
        changed |= before.as_ref().is_some_and(|f| f.searched) != searched;
        changed |= before.and_then(|f| f.mr) != pick;
    }
    if changed {
        sh.emit();
    }
}

/// The MR to show from a search: an open one first, else a merged one.
pub(super) fn best_mr(list: &[MergeRequest]) -> Option<MergeRequest> {
    list.iter().find(|m| m.state == "opened").or_else(|| list.iter().find(|m| m.state == "merged")).cloned()
}

/// A fix that the developer agent can start now: the merge request as GitLab
/// has it, and the agent's thread and branch.
pub(super) struct Fix {
    pub(super) gl: GitLab,
    pub(super) mr: MergeRequest,
    pub(super) branch: String,
    pub(super) thread_id: String,
}

/// The checks before each fix of the ticket's merge request.
pub(super) async fn can_fix(sh: &S, key: &str) -> Result<Fix> {
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}, so no agent can fix it."))?;
    if sh.is_live(key) {
        bail!("An agent is at work on {key}. Wait until it stops.");
    }
    if !matches!(run.phase, Phase::Passed | Phase::ImplDone | Phase::NeedsYou) {
        bail!("The work on {key} is not complete. Fix the merge request when the agent is done.");
    }
    let thread = run
        .impl_thread
        .clone()
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The developer agent's thread of {key} is unknown."))?;
    let gl = sh.gitlab()?;
    let old = ticket_mr(sh, key).ok_or_else(|| anyhow!("{key} has no merge request."))?;
    let mr = gl.refresh(&old).await?;
    store_mr(sh, key, mr.clone());
    if mr.state != "opened" {
        bail!("Merge request !{} is {} now.", mr.iid, mr.state);
    }
    let branch = match thread.branch.as_str() {
        "" if !mr.source_branch.is_empty() => mr.source_branch.clone(),
        "" => run.branch.clone(),
        b => b.to_string(),
    };
    Ok(Fix { gl, mr, branch, thread_id: thread.id })
}

/// Starts the fix: one agent turn. QA does not run again after it.
/// `set` changes the run in the same update: it adds the start event.
pub(super) fn start_fix(sh: &S, key: &str, what: &str, thread_id: String, msg: String, set: impl FnOnce(&mut Run)) {
    sh.update(key, |r| {
        r.fixing = what.to_string();
        r.fix_from = Some(r.phase);
        r.set_phase(Phase::Implementing);
        set(r);
    });
    spawn_turn(sh.clone(), key.to_string(), Agent::Implement, TurnTarget::Send { thread_id }, msg);
}

/// Asks the ticket's developer agent to fix its merge request: the failed
/// pipeline (`pipeline`) or the merge conflicts (`conflicts`).
pub async fn fix_mr(sh: &S, key: &str, what: &str) -> Result<()> {
    let Fix { gl, mr, branch, thread_id } = can_fix(sh, key).await?;
    let (msg, text, items) = match what {
        "pipeline" => {
            if mr.pipeline_status != "failed" {
                bail!("The pipeline of !{} did not fail.", mr.iid);
            }
            let jobs = gl.failed_jobs(&mr).await.unwrap_or_default();
            let items = jobs.iter().map(|j| format!("{} ({})", j.name, j.stage)).collect();
            (
                prompts::fix_pipeline_message(key, &mr, &branch, &jobs),
                format!("Fixing the pipeline of merge request !{}", mr.iid),
                items,
            )
        }
        "conflicts" => {
            if !mr.has_conflicts {
                bail!("Merge request !{} has no conflicts.", mr.iid);
            }
            (
                prompts::fix_conflicts_message(key, &mr, &branch),
                format!("Fixing the merge conflicts of merge request !{} with {}", mr.iid, mr.target_branch),
                vec![],
            )
        }
        _ => bail!("Unknown fix: {what}."),
    };
    start_fix(sh, key, what, thread_id, msg, |r| {
        let e = r.event("start", text);
        e.detail = mr.web_url.clone();
        e.items = items;
    });
    Ok(())
}

/// What the user does with a ticket's merge request: `merge`, `auto` (merge
/// when the pipeline passes), `train`, `rebase`, `cancel` (auto-merge) or `ready`.
pub async fn mr_action(sh: &S, key: &str, action: &str) -> Result<()> {
    mr_action_by(sh, key, action, "You").await
}

/// `mr_action` for `who` ("You", "Autopilot" or "Prompt Factory"): the name on the timeline.
pub async fn mr_action_by(sh: &S, key: &str, action: &str, who: &str) -> Result<()> {
    mr_action_at(sh, key, action, who, "").await
}

/// `mr_action_by`, only when the head commit is still `head` (when not
/// empty): Autopilot merges only the commit whose checks it saw.
pub async fn mr_action_at(sh: &S, key: &str, action: &str, who: &str, head: &str) -> Result<()> {
    let gl = sh.gitlab()?;
    let old = ticket_mr(sh, key).ok_or_else(|| anyhow!("{key} has no merge request."))?;
    // Read it again: the merge calls send the head commit that GitLab has now.
    let mr = gl.refresh(&old).await?;
    if mr.state != "opened" {
        store_mr(sh, key, mr.clone());
        bail!("Merge request !{} is {} now.", mr.iid, mr.state);
    }
    if !head.is_empty() && mr.sha != head {
        store_mr(sh, key, mr.clone());
        bail!("Merge request !{} has new commits since the checks. Nothing was merged.", mr.iid);
    }
    let n = mr.iid;
    let target = mr.target_branch.clone();
    let text = match action {
        "merge" => {
            gl.merge(&mr, false).await?;
            String::new()
        }
        "auto" => {
            gl.merge(&mr, true).await?;
            format!("Merge request !{n} merges into {target} when its pipeline passes")
        }
        "train" => {
            let wait = mr.pipeline_status != "success";
            gl.add_to_train(&mr, wait).await?;
            if wait {
                format!("Merge request !{n} goes on the merge train when its pipeline passes")
            } else {
                format!("Merge request !{n} is on the merge train")
            }
        }
        "rebase" => {
            if sh.is_live(key) {
                bail!("An agent is at work on this branch. Rebase after it stops, or its next push fails.");
            }
            gl.rebase(&mr).await?;
            format!("Merge request !{n}: rebased onto {target}")
        }
        "retry" => {
            gl.retry_pipeline(&mr).await?;
            format!("Pipeline of merge request !{n} started again")
        }
        "cancel" => {
            gl.cancel_auto_merge(&mr).await?;
            format!("Auto-merge of merge request !{n} canceled")
        }
        "ready" => {
            gl.mark_ready(&mr).await?;
            format!("Merge request !{n} is ready for review")
        }
        _ => bail!("Unknown merge request action: {action}."),
    };
    let mut new = gl.refresh(&mr).await.unwrap_or(mr.clone());
    if action == "rebase" {
        // GitLab rebases in the background.
        for _ in 0..20 {
            if !new.rebase_in_progress {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
            new = gl.refresh(&mr).await.unwrap_or(new);
        }
        if !new.merge_error.is_empty() && new.sha == mr.sha {
            let why = new.merge_error.clone();
            store_mr(sh, key, new);
            bail!("GitLab could not rebase merge request !{n}: {why}");
        }
    }
    let text = if action == "merge" {
        if new.state == "merged" {
            format!("{who} merged merge request !{n} into {target}")
        } else {
            format!("GitLab merges merge request !{n} into {target}")
        }
    } else {
        text
    };
    let url = new.web_url.clone();
    sh.event_detail(key, "pr", text, url);
    store_mr(sh, key, new);
    Ok(())
}
