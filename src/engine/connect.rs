//! The connections to Jira and GitLab: sign in, restore at the start, sign out.

use super::mrs::{discover_mrs, refresh_mrs};
use super::reviews::read_reviews;
use super::state::{S, added_at_path, save_added};
use super::sync::sync;
use crate::config::Vault;
use crate::gitlab::GitLab;
use crate::jira::Jira;
use crate::store::save_json;
use anyhow::{Result, anyhow};

pub async fn connect(sh: &S, site: &str, email: &str, token: &str) -> Result<()> {
    let token = token.trim();
    let site_norm = crate::jira::normalize_site(site)?;
    let token = if token.is_empty() {
        crate::config::load_secret(Vault::Jira, &site_norm).ok_or_else(|| anyhow!("Enter the API token."))?
    } else {
        token.to_string()
    };
    let jira = Jira::new(&site_norm, email, &token)?;
    let me = jira.myself().await?;
    crate::config::store_secret(Vault::Jira, &site_norm, &token)?;
    {
        let mut cfg = sh.config.lock().unwrap();
        // Another Jira site: the tickets of the old one are not there.
        if !cfg.jira.site.is_empty() && cfg.jira.site != site_norm {
            forget_added(sh);
        }
        cfg.jira.site = site_norm;
        cfg.jira.email = email.trim().to_string();
        cfg.save()?;
    }
    *sh.jira.lock().unwrap() = Some(jira);
    *sh.me.lock().unwrap() = Some(me);
    sync(sh).await
}

/// Takes all Jira tickets off all boards (the runs stay).
fn forget_added(sh: &S) {
    let mut added = sh.added_keys.lock().unwrap();
    added.clear();
    save_added(&added);
    let mut times = sh.added_at.lock().unwrap();
    times.clear();
    save_json(&added_at_path(), &*times);
}

/// Connects with the saved token, if there is one.
pub async fn restore(sh: &S) {
    let cfg = sh.config();
    if cfg.jira.site.is_empty() {
        return;
    }
    let Some(token) = crate::config::load_secret(Vault::Jira, &cfg.jira.site) else {
        return;
    };
    let Ok(jira) = Jira::new(&cfg.jira.site, &cfg.jira.email, &token) else {
        return;
    };
    match jira.myself().await {
        Ok(me) => {
            *sh.jira.lock().unwrap() = Some(jira);
            *sh.me.lock().unwrap() = Some(me);
            let _ = sync(sh).await;
        }
        Err(e) => {
            // Keep the client so the board can retry; show the error.
            *sh.jira.lock().unwrap() = Some(jira);
            *sh.sync_error.lock().unwrap() = Some(e.to_string());
            sh.emit();
        }
    }
}

pub fn disconnect(sh: &S) {
    let site = sh.config().jira.site;
    crate::config::delete_secret(Vault::Jira, &site);
    *sh.jira.lock().unwrap() = None;
    *sh.me.lock().unwrap() = None;
    sh.tickets.lock().unwrap().clear();
    sh.board_keys.lock().unwrap().clear();
    // The boards keep their tickets: a connection with a new token shows them again.
    *sh.sync_error.lock().unwrap() = None;
    sh.emit();
}

pub async fn connect_gitlab(sh: &S, url: &str, token: &str) -> Result<()> {
    let base = crate::gitlab::normalize_url(url)?;
    let token = match token.trim() {
        "" => crate::config::load_secret(Vault::GitLab, &base)
            .ok_or_else(|| anyhow!("Enter the access token."))?,
        t => t.to_string(),
    };
    let gl = GitLab::new(&base, &token)?;
    let user = gl.user().await?;
    crate::config::store_secret(Vault::GitLab, &base, &token)?;
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.gitlab.url = base;
        cfg.save()?;
    }
    *sh.gitlab.lock().unwrap() = Some(gl);
    *sh.gitlab_user.lock().unwrap() = Some(user);
    *sh.gitlab_error.lock().unwrap() = None;
    sh.found_mrs.lock().unwrap().clear();
    sh.reviews.lock().unwrap().clear();
    sh.emit();
    let sh2 = sh.clone();
    tauri::async_runtime::spawn(async move {
        crate::sources::sync(&sh2).await;
        refresh_mrs(&sh2).await;
        discover_mrs(&sh2).await;
        read_reviews(&sh2).await;
    });
    Ok(())
}

/// The name of the token's GitLab user. GitLab can be out of reach when the
/// app starts (for example, the VPN is off), so this asks again until it knows.
pub async fn gitlab_me(sh: &S, gl: &GitLab) -> Result<String> {
    if let Some(u) = sh.gitlab_user.lock().unwrap().as_ref() {
        return Ok(u.username.clone());
    }
    let res = gl.user().await;
    // The user disconnected, or connected another GitLab, while it answered.
    let same = sh.gitlab.lock().unwrap().as_ref().is_some_and(|g| g.base() == gl.base());
    if same {
        *sh.gitlab_error.lock().unwrap() = res.as_ref().err().map(|e| e.to_string());
        if let Ok(u) = &res {
            *sh.gitlab_user.lock().unwrap() = Some(u.clone());
        }
    }
    res.map(|u| u.username)
}

pub(super) async fn restore_gitlab(sh: &S) {
    let url = sh.config().gitlab.url;
    if url.is_empty() {
        return;
    }
    let Some(token) = crate::config::load_secret(Vault::GitLab, &url) else {
        return;
    };
    let Ok(gl) = GitLab::new(&url, &token) else {
        return;
    };
    match gl.user().await {
        Ok(u) => *sh.gitlab_user.lock().unwrap() = Some(u),
        Err(e) => *sh.gitlab_error.lock().unwrap() = Some(e.to_string()),
    }
    *sh.gitlab.lock().unwrap() = Some(gl);
    sh.emit();
}

pub fn disconnect_gitlab(sh: &S) {
    let url = {
        let mut cfg = sh.config.lock().unwrap();
        let url = std::mem::take(&mut cfg.gitlab.url);
        let _ = cfg.save();
        url
    };
    crate::config::delete_secret(Vault::GitLab, &url);
    *sh.gitlab.lock().unwrap() = None;
    *sh.gitlab_user.lock().unwrap() = None;
    *sh.gitlab_error.lock().unwrap() = None;
    sh.found_mrs.lock().unwrap().clear();
    sh.reviews.lock().unwrap().clear();
    sh.emit();
}

/// "Use local tasks": the board shows with no Jira connection.
pub fn use_without_jira(sh: &S) -> Result<()> {
    {
        let mut cfg = sh.config.lock().unwrap();
        cfg.tasks.without_jira = true;
        cfg.save()?;
    }
    sh.emit();
    Ok(())
}
