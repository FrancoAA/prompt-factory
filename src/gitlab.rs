//! GitLab REST client (v4), only for reading: the state of the merge requests
//! on the board (pipeline, approvals, comments). It is optional. Without it a
//! card shows only that the merge request is open.

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone)]
pub struct GitLab {
    http: reqwest::Client,
    base: String,
    token: String,
}

/// What the card shows about a merge request.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MrInfo {
    /// opened | merged | closed | locked
    pub state: String,
    pub draft: bool,
    /// success | failed | running | pending | … ("" = no pipeline)
    pub pipeline: String,
    pub conflicts: bool,
    pub approvals_left: u32,
    pub approved: bool,
    /// The comments of people on the MR.
    pub comments: u32,
}

/// The origin and context path of what the user typed or pasted.
pub fn normalize_url(url: &str) -> Result<String> {
    let mut s = url.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        bail!("Enter the GitLab URL.");
    }
    if !s.starts_with("http://") && !s.starts_with("https://") {
        s = format!("https://{s}");
    }
    let path = s.find("://").map_or(0, |i| i + 3);
    let page = s.find("/-/").unwrap_or(s.len());
    s.truncate(page);
    // Keep a context path such as /gitlab. Drop a project page (group/app).
    if let Some(i) = s[path..].find('/')
        && s[path + i..].matches('/').count() > 1
    {
        s.truncate(path + i);
    }
    Ok(s)
}

fn host(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', ':']).next().unwrap_or(rest)
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl GitLab {
    pub fn new(url: &str, token: &str) -> Result<Self> {
        let token = token.trim().to_string();
        if token.is_empty() {
            bail!("Enter the access token.");
        }
        let http = reqwest::Client::builder().user_agent("prompt-factory-2").timeout(std::time::Duration::from_secs(30)).build()?;
        Ok(Self { http, base: normalize_url(url)?, token })
    }

    /// True when the merge request's link is on this GitLab.
    pub fn has(&self, url: &str) -> bool {
        host(url).eq_ignore_ascii_case(host(&self.base))
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let req = self.http.get(format!("{}/api/v4/{path}", self.base)).header("PRIVATE-TOKEN", &self.token);
        let (status, text) = crate::http::fetch(&self.http, req, "GitLab", "Cannot reach GitLab. Check the network or the VPN.").await?;
        if !status.is_success() {
            return Err(match status.as_u16() {
                401 => anyhow!("GitLab rejected the token (401). Check that it is valid and has the `read_api` scope."),
                403 => anyhow!("GitLab denied access (403). The token needs the `read_api` scope."),
                code => anyhow!("GitLab answered {code}."),
            });
        }
        serde_json::from_str(&text).context("GitLab returned a response that is not JSON. Check the URL.")
    }

    /// The name of the token's user.
    pub async fn user(&self) -> Result<String> {
        Ok(self.get("user").await?["name"].as_str().unwrap_or_default().to_string())
    }

    pub async fn mr(&self, project: &str, number: u64) -> Result<MrInfo> {
        let path = format!("projects/{}/merge_requests/{number}", enc(project));
        let mr = self.get(&path).await?;
        // Approval rules need GitLab Premium. On Free this call can fail: then there are none.
        let approvals = self.get(&format!("{path}/approvals")).await.unwrap_or(Value::Null);
        Ok(info(&mr, &approvals))
    }
}

fn info(mr: &Value, approvals: &Value) -> MrInfo {
    let pipe = if mr["head_pipeline"].is_object() { &mr["head_pipeline"] } else { &mr["pipeline"] };
    MrInfo {
        state: mr["state"].as_str().unwrap_or_default().into(),
        draft: mr["draft"].as_bool().unwrap_or(false),
        pipeline: pipe["status"].as_str().unwrap_or_default().into(),
        conflicts: mr["has_conflicts"].as_bool().unwrap_or(false),
        approvals_left: approvals["approvals_left"].as_u64().unwrap_or(0) as u32,
        approved: approvals["approved_by"].as_array().is_some_and(|a| !a.is_empty()),
        comments: mr["user_notes_count"].as_u64().unwrap_or(0) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn urls_keep_only_the_server() {
        assert_eq!(normalize_url("git.example.com/").unwrap(), "https://git.example.com");
        assert_eq!(normalize_url("https://git.example.com/group/app/-/merge_requests/1").unwrap(), "https://git.example.com");
        assert_eq!(normalize_url("https://example.com/gitlab").unwrap(), "https://example.com/gitlab");
        let g = GitLab::new("https://git.example.com", "t").unwrap();
        assert!(g.has("https://git.example.com/group/app/-/merge_requests/1"));
        assert!(!g.has("https://github.com/a/b/pull/1"));
        assert_eq!(enc("group/my app"), "group%2Fmy%20app");
    }

    #[test]
    fn a_merge_request_gives_what_the_card_shows() {
        let mr = json!({ "state": "opened", "head_pipeline": { "status": "running" }, "user_notes_count": 2, "has_conflicts": false });
        let i = info(&mr, &json!({ "approvals_left": 1, "approved_by": [] }));
        assert_eq!(i, MrInfo { state: "opened".into(), pipeline: "running".into(), approvals_left: 1, comments: 2, ..Default::default() });
        assert_eq!(info(&json!({ "state": "merged" }), &Value::Null).state, "merged");
    }
}
