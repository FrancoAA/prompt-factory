//! App settings, saved as JSON in the user config folder.
//! The Jira token is kept in the OS keyring, never in this file.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct JiraConfig {
    /// Base URL, for example https://acme.atlassian.net
    pub site: String,
    /// Atlassian account email. Needed for Jira Cloud. Empty for Data Center tokens.
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HarnessOption {
    pub id: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Harness {
    /// T3 Code provider instance id, for example `claudeAgent` or `codex`.
    pub provider: String,
    pub model: String,
    pub options: Vec<HarnessOption>,
}

pub fn provider_display_name(id: &str) -> String {
    match id {
        "claudeAgent" => "Claude".into(),
        "codex" => "Codex".into(),
        "opencode" => "OpenCode".into(),
        "cursor" => "Cursor".into(),
        "antigravity" => "Antigravity".into(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Agents {
    pub implement: Harness,
    pub qa: Harness,
    /// Runs on this machine and drives the agents on a linked machine. It
    /// also reads the harness lists of linked machines.
    pub coordinator: Harness,
}

/// The harnesses chosen last time for one linked environment.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteAgents {
    pub implement: Harness,
    pub qa: Harness,
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            implement: Harness {
                provider: "claudeAgent".into(),
                model: "claude-opus-5-5".into(),
                options: vec![HarnessOption {
                    id: "effort".into(),
                    value: "high".into(),
                }],
            },
            qa: Harness {
                provider: "claudeAgent".into(),
                model: "claude-sonnet-5-5".into(),
                options: vec![HarnessOption {
                    id: "effort".into(),
                    value: "high".into(),
                }],
            },
            coordinator: Harness {
                provider: "claudeAgent".into(),
                model: "claude-sonnet-5-5".into(),
                options: vec![HarnessOption {
                    id: "effort".into(),
                    value: "low".into(),
                }],
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Automation {
    /// When the implementation agent finishes, move the ticket to QA and start a QA agent.
    pub move_to_qa: bool,
    /// When QA passes, move the ticket to Done and add a Jira comment.
    pub done_on_pass: bool,
    /// When QA fails, move the ticket back to In Progress and send findings to the first agent.
    pub send_back_on_fail: bool,
    /// Number of QA rounds before the app stops and asks the user.
    pub max_rounds: u32,
    /// When QA passes, open a merge request. With GitLab connected, the agent
    /// pushes and the app opens the MR; without it, the agent opens it.
    pub open_pr_on_pass: bool,
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            move_to_qa: true,
            done_on_pass: true,
            send_back_on_fail: true,
            max_rounds: 2,
            open_pr_on_pass: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct GitLabConfig {
    /// Base URL, for example https://gitlab.com or https://git.example.com
    pub url: String,
}

/// Board filter. `updated_days` and `sprint` go into the JQL; the other
/// fields filter the loaded tickets. Empty lists mean "all".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BoardFilter {
    /// Show only tickets updated in the last N days. 0 = all.
    pub updated_days: u32,
    /// Show only tickets in open sprints.
    pub sprint: bool,
    pub statuses: Vec<String>,
    pub types: Vec<String>,
    pub priorities: Vec<String>,
    pub labels: Vec<String>,
    pub components: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    Todo,
    InProgress,
    Qa,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub jira: JiraConfig,
    /// JQL for the board. `currentUser()` is the token owner.
    pub jql: String,
    /// Status name (lower case) -> board column. Statuses not listed use automatic rules.
    pub status_columns: BTreeMap<String, Column>,
    /// Label that marks a ticket as "in QA" when the Jira workflow has no QA status.
    pub qa_label: String,
    pub agents: Agents,
    pub automation: Automation,
    /// Last T3 Code project used in the start dialog.
    pub last_project_id: Option<String>,
    /// Last base branch per T3 project id.
    pub last_base_branch: BTreeMap<String, String>,
    /// Last environment used in the start dialog. Empty = this machine.
    pub last_environment_id: String,
    pub filter: BoardFilter,
    pub gitlab: GitLabConfig,
    /// Harnesses chosen last time, by linked environment id.
    pub remote_agents: BTreeMap<String, RemoteAgents>,
    /// Prompt templates from Settings → Prompts.
    pub prompts: PromptTemplates,
}

/// The user's prompt templates. Empty means Handoff's default, so a better
/// default in a later version reaches the users who did not change it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptTemplates {
    pub implement: String,
    pub qa: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            jira: JiraConfig::default(),
            jql: default_jql(),
            status_columns: BTreeMap::new(),
            qa_label: "agent-qa".into(),
            agents: Agents::default(),
            automation: Automation::default(),
            last_project_id: None,
            last_base_branch: BTreeMap::new(),
            last_environment_id: String::new(),
            filter: BoardFilter::default(),
            gitlab: GitLabConfig::default(),
            remote_agents: BTreeMap::new(),
            prompts: PromptTemplates::default(),
        }
    }
}

pub fn default_jql() -> String {
    "assignee = currentUser() AND (statusCategory != Done OR updated >= -14d) ORDER BY priority DESC, updated DESC".into()
}

pub fn app_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("handoff")
}

pub fn app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("handoff")
}

fn config_path() -> PathBuf {
    app_config_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let mut cfg: Config = std::fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if cfg.jql.trim().is_empty() {
            cfg.jql = default_jql();
        }
        if cfg.qa_label.trim().is_empty() {
            cfg.qa_label = "agent-qa".into();
        }
        if cfg.automation.max_rounds == 0 {
            cfg.automation.max_rounds = 1;
        }
        cfg
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let dir = app_config_dir();
        std::fs::create_dir_all(&dir)?;
        write_atomic(
            &config_path(),
            serde_json::to_string_pretty(self)?.as_bytes(),
        )
    }
}

pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

// ---------- token storage ----------

/// Which service a token belongs to.
#[derive(Clone, Copy)]
pub enum Vault {
    Jira,
    GitLab,
}

impl Vault {
    fn service(self) -> &'static str {
        match self {
            Vault::Jira => "handoff-jira",
            Vault::GitLab => "handoff-gitlab",
        }
    }
    fn file(self) -> PathBuf {
        app_config_dir().join(match self {
            Vault::Jira => "jira-token",
            Vault::GitLab => "gitlab-token",
        })
    }
}

fn keyring_user(site: &str) -> String {
    format!("token:{}", site.trim_end_matches('/'))
}

/// Saves the token in the OS keyring. If no keyring is available, it uses a
/// file that only the user can read.
pub fn store_token(site: &str, token: &str) -> anyhow::Result<()> {
    store_secret(Vault::Jira, site, token)
}

pub fn load_token(site: &str) -> Option<String> {
    load_secret(Vault::Jira, site)
}

pub fn delete_token(site: &str) {
    delete_secret(Vault::Jira, site)
}

pub fn store_secret(v: Vault, site: &str, token: &str) -> anyhow::Result<()> {
    let token_file = || v.file();
    let keyring_ok = keyring::Entry::new(v.service(), &keyring_user(site))
        .and_then(|e| e.set_password(token))
        .is_ok();
    if keyring_ok {
        let _ = std::fs::remove_file(token_file());
        return Ok(());
    }
    std::fs::create_dir_all(app_config_dir())?;
    std::fs::write(token_file(), token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(token_file(), std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_secret(v: Vault, site: &str) -> Option<String> {
    let token_file = || v.file();
    if site.is_empty() {
        return None;
    }
    if let Ok(t) =
        keyring::Entry::new(v.service(), &keyring_user(site)).and_then(|e| e.get_password())
        && !t.is_empty()
    {
        return Some(t);
    }
    std::fs::read_to_string(token_file())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn delete_secret(v: Vault, site: &str) {
    let token_file = || v.file();
    if let Ok(e) = keyring::Entry::new(v.service(), &keyring_user(site)) {
        let _ = e.delete_credential();
    }
    let _ = std::fs::remove_file(token_file());
}
