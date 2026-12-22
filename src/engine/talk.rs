//! Messages to an agent that waits, and new tries.

use super::model::{Agent, Phase};
use super::qa::{run_findings, send_back, start_qa};
use super::state::S;
use super::turns::spawn_turn;
use crate::prompts;
use crate::t3::TurnTarget;
use anyhow::{Result, anyhow, bail};

pub async fn answer(sh: &S, key: &str, text: &str) -> Result<()> {
    let asked = sh.get_run(key).is_some_and(|r| r.phase == Phase::NeedsInput);
    send_answer(sh, key, text, if asked { "You answered" } else { "You sent a message to the agent" }, text).await
}

/// Sends an answer to the agent that waits. `what` and `detail` go on the
/// timeline (the user's answer, or the stand-in's).
pub async fn send_answer(sh: &S, key: &str, text: &str, what: &str, detail: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Write a message first.");
    }
    if sh.is_live(key) {
        bail!("The agent is still at work. Wait until it stops, or answer in T3 Code.");
    }
    let run = sh.run_of(key)?;
    let agent = if matches!(run.phase, Phase::NeedsInput | Phase::Stopped) {
        run.waiting_on
    } else {
        Agent::Implement
    };
    let thread = run
        .thread(agent)
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The agent thread is unknown."))?;
    let thread_id = thread.id.clone();
    sh.update(key, |r| {
        r.question.clear();
        r.event("answer", what).detail = detail.to_string();
    });
    spawn_turn(
        sh.clone(),
        key.to_string(),
        agent,
        TurnTarget::Send { thread_id },
        prompts::answer_message(text),
    );
    Ok(())
}

/// Sends a Jira comment to the implementation agent as more work.
pub async fn forward_comment(sh: &S, key: &str, author: &str, text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("The comment is empty.");
    }
    if sh.is_live(key) {
        bail!("The agent is at work. Send the comment when it stops.");
    }
    let run = sh
        .get_run(key)
        .ok_or_else(|| anyhow!("No agent run for {key}. Start an agent first."))?;
    if run.phase == Phase::NeedsInput && run.waiting_on == Agent::Qa {
        bail!("The QA agent waits for your answer. Answer it first.");
    }
    let thread = run
        .thread(Agent::Implement)
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The agent thread is unknown."))?;
    let thread_id = thread.id.clone();
    let author = if author.trim().is_empty() { "someone" } else { author.trim() };
    sh.update(key, |r| {
        r.question.clear();
        r.event("answer", format!("Sent a Jira comment from {author}")).detail = text.to_string();
    });
    spawn_turn(
        sh.clone(),
        key.to_string(),
        Agent::Implement,
        TurnTarget::Send { thread_id },
        prompts::comment_message(key, author, text),
    );
    Ok(())
}

/// Asks the agent to report its result again (after a restart or a failure).
pub fn recover(sh: &S, key: &str, agent: Agent) -> Result<()> {
    let run = sh.run_of(key)?;
    let thread = run
        .thread(agent)
        .filter(|t| !t.id.is_empty())
        .ok_or_else(|| anyhow!("The agent thread is unknown."))?;
    let thread_id = thread.id.clone();
    sh.event(key, "info", "Asked the agent for its result");
    spawn_turn(
        sh.clone(),
        key.to_string(),
        agent,
        TurnTarget::Send { thread_id },
        prompts::recovery_message(key, agent == Agent::Qa),
    );
    Ok(())
}

pub async fn retry(sh: &S, key: &str) -> Result<()> {
    let run = sh.run_of(key)?;
    if sh.is_live(key) {
        bail!("An agent is still at work on {key}.");
    }
    match run.phase {
        Phase::NeedsYou => {
            if run_findings(&run).iter().all(|f| !f.dismissed.is_empty()) {
                bail!("You dismissed all findings of {key}. Mark the ticket done, or run QA again.");
            }
            send_back(sh, key).await;
            Ok(())
        }
        Phase::ImplDone | Phase::Passed => start_qa(sh, key).await,
        _ => {
            let agent = if run.qa_thread.as_ref().is_some_and(|t| !t.id.is_empty())
                && run
                    .events
                    .iter()
                    .rev()
                    .find(|e| e.kind == "qa" || e.kind == "start")
                    .map(|e| e.kind == "qa")
                    .unwrap_or(false)
            {
                Agent::Qa
            } else {
                Agent::Implement
            };
            recover(sh, key, agent)
        }
    }
}
