//! The settings (`config.json`), the app's folders, and the tokens (in the
//! system keyring). This app is a sibling of Prompt Factory 1: it has its own
//! names for all of these, so the two run next to each other.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The folder name and the prefix of the keyring services.
const APP: &str = "prompt-factory-2";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct JiraConfig {
    /// Base URL, for example https://acme.atlassian.net
    pub site: String,
    /// Atlassian account email. Needed for Jira Cloud. Empty for Data Center tokens.
    pub email: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HarnessOption {
    pub id: String,
    pub value: String,
}

/// The agent of a thread. All empty: the default model of the T3 Code project.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Harness {
    /// T3 Code provider instance id, for example `claudeAgent` or `codex`.
    pub provider: String,
    pub model: String,
    pub options: Vec<HarnessOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub jira: JiraConfig,
    /// GitLab URL. Empty: not connected.
    pub gitlab: String,
    /// The default prompt. Empty: the app's text (`prompts::DEFAULT`).
    pub prompt: String,
    /// The agent of the last start.
    pub agent: Harness,
    /// The threads of this app that work at the same time. The others wait.
    pub max_agents: u32,
    /// Before each new branch, for example `jdoe/`.
    pub branch_prefix: String,
    /// Agents may add their credit lines to commits and merge requests.
    pub attribution: bool,
    /// The T3 Code project of the last start, by Jira project key ("" is for
    /// written tasks). An empty value: the agent finds the repository.
    pub projects: BTreeMap<String, String>,
    /// The base branch of the last start, by T3 Code project id.
    pub bases: BTreeMap<String, String>,
    /// Move the ticket in Jira when its thread starts.
    pub move_on_start: bool,
    /// The Jira status of a started ticket, by Jira project key.
    pub start_status: BTreeMap<String, String>,
    /// The Jira status of a ticket that the user drops on Done, by Jira
    /// project key. No entry: ask. An empty value: do not move.
    pub done_status: BTreeMap<String, String>,
    /// Move the ticket to its `done_status` when the merge request is merged.
    pub done_on_merge: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            jira: JiraConfig::default(),
            gitlab: String::new(),
            prompt: String::new(),
            agent: Harness::default(),
            max_agents: 4,
            branch_prefix: String::new(),
            attribution: false,
            projects: BTreeMap::new(),
            bases: BTreeMap::new(),
            move_on_start: true,
            start_status: BTreeMap::new(),
            done_status: BTreeMap::new(),
            done_on_merge: false,
        }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP)
}

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP)
}

impl Config {
    pub fn load() -> Self {
        crate::store::load_json(&config_dir().join("config.json"))
    }
    pub fn save(&self) {
        crate::store::save_json(&config_dir().join("config.json"), self);
    }
}

/// The logins of Prompt Factory 1 on this computer. The app only reads them,
/// and only when the user asks for a copy.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Old {
    pub jira: JiraConfig,
    pub gitlab: String,
    pub branch_prefix: String,
    pub attribution: bool,
}

pub fn old_app() -> Option<Old> {
    let dir = dirs::config_dir()?.join("handoff");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).ok()?).ok()?;
    let old = old_from(&v);
    (!old.jira.site.is_empty()).then_some(old)
}

fn old_from(v: &Value) -> Old {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    Old {
        jira: JiraConfig { site: s(&v["jira"]["site"]), email: s(&v["jira"]["email"]) },
        gitlab: s(&v["gitlab"]["url"]),
        branch_prefix: s(&v["git"]["branchPrefix"]),
        attribution: v["git"]["attribution"].as_bool().unwrap_or(false),
    }
}

// ---------------------------------------------------------------- tokens

/// Which service a token belongs to.
#[derive(Clone, Copy)]
pub enum Vault {
    Jira,
    GitLab,
}

impl Vault {
    fn name(self) -> &'static str {
        match self {
            Vault::Jira => "jira",
            Vault::GitLab => "gitlab",
        }
    }
    fn entry(self, app: &str, site: &str) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(&format!("{app}-{}", self.name()), &format!("token:{}", site.trim_end_matches('/')))
    }
    /// Only for a computer with no keyring.
    fn file(self, dir: PathBuf) -> PathBuf {
        dir.join(format!("{}-token", self.name()))
    }
}

/// Saves the token in the system keyring. With no keyring: in a file that only
/// the user can read.
pub fn store_secret(v: Vault, site: &str, token: &str) -> anyhow::Result<()> {
    crate::debug::secret(token);
    let file = v.file(config_dir());
    if v.entry(APP, site).and_then(|e| e.set_password(token)).is_ok() {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    std::fs::create_dir_all(config_dir())?;
    std::fs::write(&file, "")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::write(&file, token)?;
    Ok(())
}

pub fn load_secret(v: Vault, site: &str) -> Option<String> {
    read_secret(v, APP, config_dir(), site)
}

/// The token that Prompt Factory 1 saved for this site.
pub fn old_secret(v: Vault, site: &str) -> Option<String> {
    read_secret(v, "handoff", dirs::config_dir()?.join("handoff"), site)
}

fn read_secret(v: Vault, app: &str, dir: PathBuf, site: &str) -> Option<String> {
    if site.is_empty() {
        return None;
    }
    let token = v
        .entry(app, site)
        .and_then(|e| e.get_password())
        .ok()
        .or_else(|| std::fs::read_to_string(v.file(dir)).ok())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())?;
    crate::debug::secret(&token);
    Some(token)
}

pub fn delete_secret(v: Vault, site: &str) {
    if let Ok(e) = v.entry(APP, site) {
        let _ = e.delete_credential();
    }
    let _ = std::fs::remove_file(v.file(config_dir()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_from_a_file_keep_the_defaults_of_the_missing_ones() {
        let c: Config = serde_json::from_value(json!({ "jira": { "site": "https://a.example" }, "doneStatus": { "PAY": "" } })).unwrap();
        assert_eq!((c.max_agents, c.move_on_start, c.done_on_merge), (4, true, false));
        assert_eq!(c.done_status["PAY"], "", "do not move is a choice, not a missing one");
    }

    #[test]
    fn the_old_app_gives_its_logins() {
        let v = json!({ "jira": { "site": "https://a.example", "email": "me@a.example" }, "gitlab": { "url": "https://git.example" }, "git": { "branchPrefix": "me/", "attribution": true }, "boards": [] });
        let old = old_from(&v);
        assert_eq!((old.jira.email.as_str(), old.gitlab.as_str(), old.branch_prefix.as_str(), old.attribution), ("me@a.example", "https://git.example", "me/", true));
        assert_eq!(old_from(&json!({})), Old::default());
    }
}
