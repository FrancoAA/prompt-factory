//! The state of the app: the settings, the connections, the threads of T3 Code
//! and the queue of starts. The page gets one `Snapshot` after each change.

use crate::board::{self, Card, Live};
use crate::config::{self, Config, Vault};
use crate::gitlab::GitLab;
use crate::jira::Jira;
use crate::prompts;
use crate::starts::Start;
use crate::t3::T3;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

pub type A = Arc<App>;

/// A thread that this app started, or gave a ticket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Link {
    pub key: String,
    pub title: String,
    pub url: String,
    /// The Jira issue type.
    pub kind: String,
    /// The id of the start. The card keeps it, so the page sees one card from the queue to Done.
    pub start: String,
    pub started: String,
    /// The end of the work moved the ticket in Jira, or the user said no.
    pub closed: bool,
}

/// What the app keeps in `data.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Data {
    /// By thread id.
    pub links: BTreeMap<String, Link>,
    pub starts: Vec<Start>,
}

/// A connected service: who the user is there, or why it does not answer.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Account {
    pub site: String,
    pub name: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Toast {
    pub seq: u64,
    /// good | warn | error
    pub tone: &'static str,
    pub title: String,
    pub text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    version: &'static str,
    /// False until the first answer of T3 Code.
    ready: bool,
    t3_error: String,
    jira: Option<Account>,
    gitlab: Option<Account>,
    projects: Vec<board::Project>,
    cards: Vec<Card>,
    /// How many threads the app can start now.
    free: u32,
    config: Config,
    default_prompt: &'static str,
    placeholders: Vec<[&'static str; 2]>,
    toasts: Vec<Toast>,
    problems: Vec<String>,
}

pub struct App {
    pub t3: T3,
    config: Mutex<Config>,
    jira: Mutex<Option<(Jira, Account)>>,
    gitlab: Mutex<Option<(GitLab, Account)>>,
    data: Mutex<Data>,
    pub live: Mutex<Live>,
    pub reader: board::Reader,
    toasts: Mutex<Vec<Toast>>,
    /// Wakes the watch loop.
    pub wake: Notify,
    /// Sends the snapshot (JSON) to the page.
    out: Box<dyn Fn(&str) + Send + Sync>,
    sent: Mutex<String>,
}

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn data_file() -> std::path::PathBuf {
    config::data_dir().join("data.json")
}

impl App {
    pub fn new(out: impl Fn(&str) + Send + Sync + 'static) -> A {
        let config = Config::load();
        let mut data: Data = crate::store::load_json(&data_file());
        let old = (chrono::Utc::now() - chrono::Duration::days(90)).to_rfc3339();
        data.links.retain(|_, l| l.started > old);
        let app = App {
            t3: T3::discover(),
            jira: Mutex::new(None),
            gitlab: Mutex::new(None),
            data: Mutex::new(data),
            live: Mutex::new(Live::default()),
            reader: Default::default(),
            toasts: Mutex::new(Vec::new()),
            wake: Notify::new(),
            out: Box::new(out),
            sent: Mutex::new(String::new()),
            config: Mutex::new(config),
        };
        Arc::new(app)
    }

    // ---------------------------------------------------------------- state

    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    pub fn set_config(&self, change: impl FnOnce(&mut Config)) {
        {
            let mut c = self.config.lock().unwrap();
            change(&mut c);
            c.save();
        }
        self.emit();
    }

    pub fn data<T>(&self, read: impl FnOnce(&Data) -> T) -> T {
        read(&self.data.lock().unwrap())
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut Data) -> T) -> T {
        let out = {
            let mut d = self.data.lock().unwrap();
            let out = change(&mut d);
            crate::store::save_json(&data_file(), &*d);
            out
        };
        self.emit();
        out
    }

    pub fn toast(&self, tone: &'static str, title: impl Into<String>, text: impl Into<String>) {
        {
            let mut t = self.toasts.lock().unwrap();
            let seq = t.last().map_or(1, |x| x.seq + 1);
            t.push(Toast { seq, tone, title: title.into(), text: text.into() });
            let extra = t.len().saturating_sub(10);
            t.drain(..extra);
        }
        self.emit();
    }

    pub fn snapshot(&self) -> Snapshot {
        let config = self.config();
        let site = config.jira.site.clone();
        let live = self.live.lock().unwrap();
        let data = self.data.lock().unwrap();
        let cards = live.cards(&data, &site);
        let busy = live.busy(&data);
        Snapshot {
            version: env!("CARGO_PKG_VERSION"),
            ready: live.ready,
            t3_error: live.error.clone(),
            jira: self.jira.lock().unwrap().as_ref().map(|j| j.1.clone()),
            gitlab: self.gitlab.lock().unwrap().as_ref().map(|g| g.1.clone()),
            projects: live.projects.clone(),
            cards,
            free: config.max_agents.saturating_sub(busy),
            config,
            default_prompt: prompts::DEFAULT,
            placeholders: prompts::PLACEHOLDERS.iter().map(|(a, b)| [*a, *b]).collect(),
            toasts: self.toasts.lock().unwrap().clone(),
            problems: crate::store::problems(),
        }
    }

    /// Sends the snapshot to the page, when it changed.
    pub fn emit(&self) {
        let Ok(text) = serde_json::to_string(&self.snapshot()) else { return };
        let mut sent = self.sent.lock().unwrap();
        if *sent != text {
            (self.out)(&text);
            *sent = text;
        }
    }

    /// The board's card of a thread.
    pub fn card(&self, thread: &str) -> Result<Card> {
        let site = self.config().jira.site;
        let live = self.live.lock().unwrap();
        let data = self.data.lock().unwrap();
        live.cards(&data, &site).into_iter().find(|c| c.id == thread).ok_or_else(|| anyhow!("T3 Code does not have this thread now."))
    }

    // ---------------------------------------------------------------- connections

    pub fn jira(&self) -> Result<Jira> {
        self.jira.lock().unwrap().as_ref().map(|j| j.0.clone()).ok_or_else(|| anyhow!("Connect Jira first."))
    }

    pub fn gitlab(&self) -> Option<GitLab> {
        self.gitlab.lock().unwrap().as_ref().map(|g| g.0.clone())
    }

    /// Reads the saved logins at the start of the app.
    pub async fn login(self: &A) {
        let c = self.config();
        if let Some(token) = config::load_secret(Vault::Jira, &c.jira.site)
            && let Ok(j) = Jira::new(&c.jira.site, &c.jira.email, &token)
        {
            let site = c.jira.site.clone();
            *self.jira.lock().unwrap() = Some((j.clone(), Account { site: site.clone(), ..Default::default() }));
            self.emit();
            let (name, error) = outcome(j.myself().await.map(|m| m.display_name));
            self.know_jira(j, Account { site, name, error }).await;
        }
        if let Some(token) = config::load_secret(Vault::GitLab, &c.gitlab)
            && let Ok(g) = GitLab::new(&c.gitlab, &token)
        {
            let (name, error) = outcome(g.user().await);
            *self.gitlab.lock().unwrap() = Some((g, Account { site: c.gitlab, name, error }));
        }
        self.emit();
    }

    /// Keeps the connection, and the project keys: they tell a ticket key in a
    /// thread's title from other words with a dash and a number.
    async fn know_jira(&self, jira: Jira, account: Account) {
        let projects = jira.projects().await.unwrap_or_default();
        self.live.lock().unwrap().jira_projects = projects.into_iter().map(|p| p.key).collect();
        *self.jira.lock().unwrap() = Some((jira, account));
        self.emit();
    }

    pub async fn connect_jira(&self, site: &str, email: &str, token: &str) -> Result<()> {
        if token.trim().is_empty() {
            bail!("Enter the API token.");
        }
        let site = crate::jira::normalize_site(site)?;
        let jira = Jira::new(&site, email, token)?;
        let me = jira.myself().await?;
        config::store_secret(Vault::Jira, &site, token.trim())?;
        self.set_config(|c| c.jira = config::JiraConfig { site: site.clone(), email: email.trim().into() });
        self.know_jira(jira, Account { site, name: me.display_name, error: String::new() }).await;
        Ok(())
    }

    pub fn disconnect_jira(&self) {
        config::delete_secret(Vault::Jira, &self.config().jira.site);
        *self.jira.lock().unwrap() = None;
        self.set_config(|c| c.jira = Default::default());
    }

    pub async fn connect_gitlab(&self, url: &str, token: &str) -> Result<()> {
        let g = GitLab::new(url, token)?;
        let name = g.user().await?;
        let site = crate::gitlab::normalize_url(url)?;
        config::store_secret(Vault::GitLab, &site, token.trim())?;
        *self.gitlab.lock().unwrap() = Some((g, Account { site: site.clone(), name, error: String::new() }));
        self.set_config(|c| c.gitlab = site);
        self.wake.notify_one();
        Ok(())
    }

    pub fn disconnect_gitlab(&self) {
        config::delete_secret(Vault::GitLab, &self.config().gitlab);
        *self.gitlab.lock().unwrap() = None;
        self.live.lock().unwrap().mrs.clear();
        self.set_config(|c| c.gitlab.clear());
    }

    /// The login of Prompt Factory 1 on this computer, for the connect form.
    pub fn old_login(&self) -> Value {
        config::old_app().map_or(Value::Null, |o| json!({ "site": o.jira.site, "email": o.jira.email, "gitlab": o.gitlab }))
    }

    /// Copies the Jira login of Prompt Factory 1, and its GitLab login when it has one.
    pub async fn copy_old_login(&self) -> Result<()> {
        let old = config::old_app().ok_or_else(|| anyhow!("Prompt Factory 1 has no settings on this computer."))?;
        let token = config::old_secret(Vault::Jira, &old.jira.site).ok_or_else(|| anyhow!("Prompt Factory 1 has no Jira token on this computer."))?;
        self.connect_jira(&old.jira.site, &old.jira.email, &token).await?;
        self.set_config(|c| {
            c.branch_prefix = old.branch_prefix.clone();
            c.attribution = old.attribution;
        });
        if let Some(t) = config::old_secret(Vault::GitLab, &old.gitlab)
            && let Err(e) = self.connect_gitlab(&old.gitlab, &t).await
        {
            self.toast("warn", "GitLab is not connected", format!("{e:#}"));
        }
        Ok(())
    }
}

/// The name, or the error text.
fn outcome(r: Result<String>) -> (String, String) {
    match r {
        Ok(name) => (name, String::new()),
        Err(e) => (String::new(), format!("{e:#}")),
    }
}
