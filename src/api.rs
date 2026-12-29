//! The commands of the page: a name and its arguments give JSON. The window
//! calls them through Tauri, and the test bridge through HTTP (bridge.rs).

use crate::app::A;
use crate::{orders, prompts, search, starts, themes};
use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The argument `name`. A missing one is null.
fn arg<T: DeserializeOwned>(a: &Value, name: &str) -> Result<T> {
    serde_json::from_value(a[name].clone()).map_err(|e| anyhow!("Bad value for {name}: {e}"))
}

pub async fn call(app: &A, name: &str, a: &Value) -> Result<Value> {
    let s = |k: &str| a[k].as_str().unwrap_or_default().trim().to_string();
    let to = |v: Result<Value, serde_json::Error>| v.map_err(anyhow::Error::from);
    match name {
        "snapshot" => return to(serde_json::to_value(app.snapshot())),
        "theme" => return Ok(json!({ "t3": app.t3.theme(), "files": themes::all() })),

        "old_login" => return Ok(app.old_login()),
        "copy_old_login" => app.copy_old_login().await?,
        "connect_jira" => app.connect_jira(&s("site"), &s("email"), &s("token")).await?,
        "disconnect_jira" => app.disconnect_jira(),
        "connect_gitlab" => app.connect_gitlab(&s("url"), &s("token")).await?,
        "disconnect_gitlab" => app.disconnect_gitlab(),

        "find" => return to(serde_json::to_value(search::find(&app.jira()?, &arg(a, "query")?, arg(a, "limit")?).await?)),
        "filter_values" => return to(serde_json::to_value(search::options(&app.jira()?).await?)),
        "suggest" => return to(serde_json::to_value(search::suggest(&app.jira()?, &s("field"), &s("text")).await?)),
        "moves" => return to(serde_json::to_value(orders::moves(app, &s("key")).await?)),

        "agents" => return to(serde_json::to_value(app.t3.harnesses().into_iter().filter(|h| h.enabled).collect::<Vec<_>>())),
        "branches" => {
            let root = app.live.lock().unwrap().projects.iter().find(|p| p.id == s("project") && p.is_git).map(|p| p.root.clone());
            return match root {
                Some(r) => to(serde_json::to_value(app.t3.branches(&r).await?)),
                None => Ok(Value::Null),
            };
        }

        "start" => return Ok(json!(starts::add(app, serde_json::from_value(a.clone())?)?)),
        "cancel_start" => starts::cancel(app, &s("id"))?,
        "retry_start" => starts::retry(app, &s("id")),
        "message" => orders::message(app, &s("thread"), &s("text")).await?,
        "ask_mr" => orders::ask_mr(app, &s("thread")).await?,
        "done" => return to(serde_json::to_value(orders::done(app, &s("thread"), &s("status"), a["remember"].as_bool() == Some(true)).await?)),
        "undo_done" => orders::undo(app, &s("thread"), &s("key"), &s("before")).await?,

        "save_prompt" => {
            let text = s("text");
            // The app's own text stays empty in the settings, so a later version can improve it.
            app.set_config(|c| c.prompt = if text == prompts::DEFAULT.trim() { String::new() } else { text });
        }
        "save_settings" => {
            let max: u32 = arg(a, "maxAgents")?;
            let (attribution, on_merge) = (arg(a, "attribution")?, arg(a, "doneOnMerge")?);
            let done = arg(a, "doneStatus")?;
            app.set_config(|c| {
                c.max_agents = max.clamp(1, 20);
                c.branch_prefix = prompts::clean_prefix(&s("branchPrefix"));
                c.attribution = attribution;
                c.done_on_merge = on_merge;
                c.done_status = done;
            });
            app.wake.notify_one();
        }
        _ => bail!("There is no command \"{name}\"."),
    }
    Ok(Value::Null)
}
