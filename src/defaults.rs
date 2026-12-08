//! The default settings: the agents of a new install, the lanes of a new
//! board, the Autopilot presets, the limits of the messages, the timing of
//! the checks and the texts of the lane steps. The built-in values are in
//! `defaults/defaults.json`. The user's changes are in
//! `<config dir>/defaults.json` (Settings → Messages and defaults): only the
//! values that differ, so a later version can change the others.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

pub const BUILTIN: &str = include_str!("../defaults/defaults.json");

static BUILT: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(BUILTIN).expect("defaults/defaults.json is JSON"));

/// The merged values, and the time of the user's file they come from.
static CACHE: Mutex<Option<(Option<SystemTime>, Value)>> = Mutex::new(None);

/// The user's file. None in tests: they use the built-in values only.
fn user_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::app_config_dir().join("defaults.json"))
}

/// The user's changes. An empty object when there is no file, or it is not a JSON object.
fn user_values() -> Value {
    let Some(text) = user_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return json!({}) };
    match serde_json::from_str::<Value>(&text) {
        Ok(v) if v.is_object() => v,
        _ => {
            crate::debug::log("defaults", "defaults.json is not a JSON object. The built-in defaults are used.");
            json!({})
        }
    }
}

/// Puts `over` on `base`: objects key by key, other values in whole.
fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

/// The values of `new` that differ from `base`. None when nothing differs.
fn diff(base: &Value, new: &Value) -> Option<Value> {
    match (base, new) {
        (Value::Object(b), Value::Object(n)) => {
            let out: serde_json::Map<String, Value> = n
                .iter()
                .filter_map(|(k, v)| match b.get(k) {
                    Some(bv) => diff(bv, v).map(|d| (k.clone(), d)),
                    None => Some((k.clone(), v.clone())),
                })
                .collect();
            (!out.is_empty()).then_some(Value::Object(out))
        }
        _ => (base != new).then(|| new.clone()),
    }
}

/// The built-in values with the user's changes on them.
pub fn all() -> Value {
    let stamp = user_path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    let mut cache = CACHE.lock().unwrap();
    if let Some((t, v)) = cache.as_ref()
        && *t == stamp
    {
        return v.clone();
    }
    let mut v = BUILT.clone();
    if stamp.is_some() {
        merge(&mut v, user_values());
    }
    *cache = Some((stamp, v.clone()));
    v
}

fn pointer(path: &str) -> String {
    format!("/{}", path.replace('.', "/"))
}

/// The value at `path` (for example `limits.commentChars`). When the user's
/// value has the wrong type, the built-in one; else the type's empty value.
pub fn get<T: DeserializeOwned + Default>(path: &str) -> T {
    let p = pointer(path);
    let user = all().pointer(&p).cloned();
    if let Some(v) = user
        && let Ok(t) = serde_json::from_value(v)
    {
        return t;
    }
    BUILT.pointer(&p).cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// Lengths and counts in the messages, and the tries of Autopilot.
#[derive(Debug, Clone, Default, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// The newest comments in a ticket's message.
    pub ticket_comments: usize,
    pub description_chars: usize,
    pub comment_chars: usize,
    pub answer_chars: usize,
    pub earlier_finding_chars: usize,
    /// Earlier stage results in a stage's message.
    pub earlier_stages: usize,
    pub stage_fields_chars: usize,
    /// The end of a failed job's log for the pipeline fix.
    pub job_log_lines: usize,
    pub job_log_chars: usize,
    pub conflict_fix_tries: u32,
    /// Stand-in answers for one run, at most.
    pub standin_answers: u32,
    /// Action results kept in the action log.
    pub action_log_keep: usize,
}

pub fn limits() -> Limits {
    get("limits")
}

/// How often the background loop runs, and which checks it does.
#[derive(Debug, Clone, Default, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub tick_seconds: u64,
    /// Thread links and approvals of live runs: every this many ticks.
    pub threads_every_ticks: u64,
    pub autopilot_every_ticks: u64,
    /// Jira, the GitLab sources and the merge requests.
    pub sync_every_ticks: u64,
}

pub fn timing() -> Timing {
    let t: Timing = get("timing");
    // Zero would stop the loop or divide by zero.
    Timing {
        tick_seconds: t.tick_seconds.max(1),
        threads_every_ticks: t.threads_every_ticks.max(1),
        autopilot_every_ticks: t.autopilot_every_ticks.max(1),
        sync_every_ticks: t.sync_every_ticks.max(1),
    }
}

/// Settings → Messages and defaults: the values now, the built-in ones, and the file.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    /// The user's changes: the text of the user's file, else `{}`.
    pub text: String,
    pub builtin: &'static str,
    /// True when the user's file has changes.
    pub edited: bool,
    pub path: String,
    /// The values now, for the UI (presets, step texts).
    pub values: Value,
}

pub fn info() -> Info {
    let values = all();
    let user = user_values();
    let file = user_path().and_then(|p| std::fs::read_to_string(p).ok()).filter(|t| !t.trim().is_empty());
    Info {
        text: file.unwrap_or_else(|| "{\n}\n".into()),
        builtin: BUILTIN,
        edited: user.as_object().is_some_and(|o| !o.is_empty()),
        path: user_path().map(|p| p.display().to_string()).unwrap_or_default(),
        values,
    }
}

/// Checks that each section has the right shape, so a typing error shows
/// when the user saves and not later.
fn validate(v: &Value) -> anyhow::Result<()> {
    use crate::config::{Automation, Harness, Lane};
    fn shape<T: DeserializeOwned>(v: &Value, path: &str) -> anyhow::Result<()> {
        let x = v.pointer(&pointer(path)).cloned().unwrap_or(Value::Null);
        serde_json::from_value::<T>(x).map(|_| ()).map_err(|e| anyhow::anyhow!("{path}: {e}"))
    }
    for k in ["implement", "qa", "coordinator", "reviewer"] {
        shape::<Harness>(v, &format!("agents.{k}"))?;
    }
    shape::<Vec<Lane>>(v, "newBoard.lanes")?;
    if v.pointer("/newBoard/lanes").and_then(|l| l.as_array()).is_some_and(|l| l.is_empty()) {
        anyhow::bail!("newBoard.lanes: a board needs at least one lane.");
    }
    shape::<Automation>(v, "newBoard.automation")?;
    shape::<crate::config::Autopilot>(v, "autopilot")?;
    shape::<Limits>(v, "limits")?;
    shape::<Timing>(v, "timing")?;
    Ok(())
}

/// Saves the user's values: only what differs from the built-in values.
pub fn save(text: &str) -> anyhow::Result<()> {
    let new: Value = serde_json::from_str(text).map_err(|e| anyhow::anyhow!("This is not valid JSON: {e}"))?;
    if !new.is_object() {
        anyhow::bail!("The defaults must be a JSON object.");
    }
    let mut merged = BUILT.clone();
    merge(&mut merged, new.clone());
    validate(&merged)?;
    let path = user_path().ok_or_else(|| anyhow::anyhow!("No config folder."))?;
    match diff(&BUILT, &new) {
        None => reset(),
        Some(d) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, serde_json::to_string_pretty(&d)? + "\n")?;
            Ok(())
        }
    }
}

/// Removes the user's file: the built-in values apply again.
pub fn reset() -> anyhow::Result<()> {
    if let Some(p) = user_path()
        && p.exists()
    {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_values_have_the_right_shape() {
        validate(&BUILT).unwrap();
        let l = limits();
        assert_eq!((l.description_chars, l.comment_chars, l.ticket_comments), (12_000, 1_500, 5));
        assert_eq!(timing().tick_seconds, 6);
        // Every Autopilot field is in the file, so Autopilot::default reads none as empty.
        let ap = serde_json::to_value(crate::config::Autopilot::default()).unwrap();
        for k in ap.as_object().unwrap().keys().filter(|k| *k != "paused") {
            assert!(BUILT["autopilot"].get(k).is_some(), "autopilot.{k} is not in defaults.json");
        }
    }

    #[test]
    fn merge_and_diff() {
        let mut base = json!({ "a": { "b": 1, "c": [1, 2] }, "d": "x" });
        let over = json!({ "a": { "b": 2 } });
        merge(&mut base, over);
        assert_eq!(base, json!({ "a": { "b": 2, "c": [1, 2] }, "d": "x" }));
        let built = json!({ "a": { "b": 1, "c": [1, 2] }, "d": "x" });
        assert_eq!(diff(&built, &base), Some(json!({ "a": { "b": 2 } })));
        assert_eq!(diff(&built, &built), None);
        let mut bad = BUILT.clone();
        bad["limits"]["commentChars"] = json!("many");
        assert!(validate(&bad).unwrap_err().to_string().contains("limits"));
    }
}
