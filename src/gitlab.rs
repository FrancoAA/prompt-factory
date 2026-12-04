//! GitLab REST client (v4) with a personal or project access token.
//! Handoff uses it to open a merge request when QA passes, and to show the
//! MR's state, pipeline and approvals.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct GitLab {
    http: reqwest::Client,
    base: String,
    token: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlUser {
    pub username: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct GlProject {
    pub id: u64,
    pub path: String,
    pub default_branch: String,
}

/// What the app keeps and shows about a merge request.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeRequest {
    pub project_id: u64,
    pub project_path: String,
    pub iid: u64,
    pub web_url: String,
    pub title: String,
    /// opened | merged | closed | locked
    pub state: String,
    pub draft: bool,
    /// GitLab `detailed_merge_status`, for example `mergeable` or `ci_still_running`.
    pub merge_status: String,
    pub has_conflicts: bool,
    /// success | failed | running | pending | canceled | skipped | manual | … ("" = no pipeline)
    pub pipeline_status: String,
    pub pipeline_url: String,
    pub approved_by: u32,
    /// 0 when the instance has no approval rules (GitLab Free).
    pub approvals_required: u32,
    pub target_branch: String,
    pub source_branch: String,
}

pub fn normalize_url(url: &str) -> Result<String> {
    let mut s = url.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        bail!("Enter the GitLab URL.");
    }
    if !s.starts_with("http://") && !s.starts_with("https://") {
        s = format!("https://{s}");
    }
    // People paste a project or user page. Keep the origin.
    if let Some(i) = s.find("/-/") {
        s.truncate(i);
    }
    let after_scheme = s.find("://").map(|i| i + 3).unwrap_or(0);
    if let Some(i) = s[after_scheme..].find('/') {
        let path = &s[after_scheme + i..];
        // Keep a context path such as /gitlab, drop anything that looks like a project page.
        if path.matches('/').count() > 1 || path == "/" {
            s.truncate(after_scheme + i);
        }
    }
    Ok(s)
}

fn host_of(url: &str) -> (String, String) {
    // -> (host without port, path prefix)
    let rest = url.split("://").nth(1).unwrap_or(url);
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    let host = hostport.split(':').next().unwrap_or(hostport);
    (host.to_ascii_lowercase(), path.trim_end_matches('/').to_string())
}

/// Turns a git remote URL into a GitLab project path (`group/sub/repo`),
/// when the remote is on this GitLab instance.
pub fn project_path(remote: &str, base: &str) -> Option<String> {
    let remote = remote.trim();
    let (base_host, base_prefix) = host_of(base);
    let (host, path) = if remote.contains("://") {
        let (h, p) = host_of(remote);
        let p = if !base_prefix.is_empty() && p.starts_with(&base_prefix) {
            p[base_prefix.len()..].to_string()
        } else {
            p
        };
        (h, p)
    } else if let Some((userhost, p)) = remote.split_once(':') {
        // scp form: git@host:group/repo.git
        let h = userhost.rsplit('@').next().unwrap_or(userhost);
        (h.to_ascii_lowercase(), format!("/{p}"))
    } else {
        return None;
    };
    if host != base_host {
        return None;
    }
    let path = path
        .trim_matches('/')
        .trim_end_matches(".git")
        .trim_matches('/')
        .to_string();
    (path.contains('/')).then_some(path)
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl GitLab {
    pub fn new(url: &str, token: &str) -> Result<Self> {
        let base = normalize_url(url)?;
        let token = token.trim().to_string();
        if token.is_empty() {
            bail!("Enter the access token.");
        }
        let http = reqwest::Client::builder()
            .user_agent("handoff-desktop/0.1")
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self { http, base, token })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn api(&self, path: &str) -> String {
        format!("{}/api/v4/{path}", self.base)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let resp = req
            .header("PRIVATE-TOKEN", &self.token)
            .header("Accept", "application/json")
            .send()
            .await
            .context("Cannot reach GitLab")?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let detail = match (&v["message"], &v["error"]) {
                (Value::String(s), _) | (_, Value::String(s)) => s.clone(),
                (m, _) if !m.is_null() => m.to_string(),
                _ => text.chars().take(200).collect(),
            };
            return Err(match status.as_u16() {
                401 => anyhow!("GitLab rejected the token (401). Check that it is valid and has the `api` scope."),
                403 => anyhow!("GitLab denied access (403). The token needs the `api` scope and access to the project. {detail}"),
                404 => anyhow!("GitLab returned 404. {detail}"),
                _ => anyhow!("GitLab error {status}: {detail}"),
            });
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).context("GitLab returned a response that is not JSON. Check the URL.")
    }

    pub async fn user(&self) -> Result<GlUser> {
        let v = self.send(self.http.get(self.api("user"))).await?;
        Ok(GlUser {
            username: v["username"].as_str().unwrap_or_default().to_string(),
            name: v["name"].as_str().unwrap_or_default().to_string(),
        })
    }

    pub async fn project(&self, path: &str) -> Result<GlProject> {
        let v = self
            .send(self.http.get(self.api(&format!("projects/{}", enc(path)))))
            .await?;
        Ok(GlProject {
            id: v["id"].as_u64().ok_or_else(|| anyhow!("GitLab project {path} has no id"))?,
            path: v["path_with_namespace"].as_str().unwrap_or(path).to_string(),
            default_branch: v["default_branch"].as_str().unwrap_or("main").to_string(),
        })
    }

    pub async fn find_open_mr(&self, project: &GlProject, source: &str) -> Result<Option<MergeRequest>> {
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("projects/{}/merge_requests", project.id)))
                    .query(&[("source_branch", source), ("state", "opened")]),
            )
            .await?;
        Ok(v.as_array()
            .and_then(|a| a.first())
            .map(|m| mr_from(m, project.id, &project.path)))
    }

    pub async fn create_mr(
        &self,
        project: &GlProject,
        source: &str,
        target: &str,
        title: &str,
        description: &str,
    ) -> Result<MergeRequest> {
        let v = self
            .send(
                self.http
                    .post(self.api(&format!("projects/{}/merge_requests", project.id)))
                    .json(&json!({
                        "source_branch": source,
                        "target_branch": target,
                        "title": title,
                        "description": description,
                        "remove_source_branch": true,
                    })),
            )
            .await?;
        Ok(mr_from(&v, project.id, &project.path))
    }

    /// Reads the MR, its head pipeline and its approvals.
    pub async fn refresh(&self, mr: &MergeRequest) -> Result<MergeRequest> {
        let v = self
            .send(self.http.get(self.api(&format!(
                "projects/{}/merge_requests/{}",
                mr.project_id, mr.iid
            ))))
            .await?;
        let mut out = mr_from(&v, mr.project_id, &mr.project_path);
        // Approval rules need GitLab Premium; on Free this call can fail. Keep going.
        if let Ok(a) = self
            .send(self.http.get(self.api(&format!(
                "projects/{}/merge_requests/{}/approvals",
                mr.project_id, mr.iid
            ))))
            .await
        {
            out.approved_by = a["approved_by"].as_array().map(|x| x.len() as u32).unwrap_or(0);
            out.approvals_required = a["approvals_required"].as_u64().unwrap_or(0) as u32;
        }
        Ok(out)
    }
}

fn mr_from(v: &Value, project_id: u64, project_path: &str) -> MergeRequest {
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let pipe = if v["head_pipeline"].is_object() {
        &v["head_pipeline"]
    } else {
        &v["pipeline"]
    };
    MergeRequest {
        project_id,
        project_path: project_path.to_string(),
        iid: v["iid"].as_u64().unwrap_or(0),
        web_url: s("web_url"),
        title: s("title"),
        state: s("state"),
        draft: v["draft"].as_bool().or(v["work_in_progress"].as_bool()).unwrap_or(false),
        merge_status: if v["detailed_merge_status"].is_string() {
            s("detailed_merge_status")
        } else {
            s("merge_status")
        },
        has_conflicts: v["has_conflicts"].as_bool().unwrap_or(false),
        pipeline_status: pipe["status"].as_str().unwrap_or_default().to_string(),
        pipeline_url: pipe["web_url"].as_str().unwrap_or_default().to_string(),
        approved_by: 0,
        approvals_required: 0,
        target_branch: s("target_branch"),
        source_branch: s("source_branch"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_to_project_path() {
        let base = "https://git.example.com";
        assert_eq!(
            project_path("git@git.example.com:team/app.git", base).as_deref(),
            Some("team/app")
        );
        assert_eq!(
            project_path("ssh://git@git.example.com:2222/team/sub/app.git", base).as_deref(),
            Some("team/sub/app")
        );
        assert_eq!(
            project_path("https://oauth2:x@git.example.com/team/app", base).as_deref(),
            Some("team/app")
        );
        assert_eq!(project_path("git@github.com:team/app.git", base), None);
        assert_eq!(
            project_path("https://host.io/gitlab/team/app.git", "https://host.io/gitlab").as_deref(),
            Some("team/app")
        );
    }

    #[test]
    fn url_normalization() {
        assert_eq!(normalize_url("gitlab.com/").unwrap(), "https://gitlab.com");
        assert_eq!(
            normalize_url("https://git.example.com/team/app/-/merge_requests").unwrap(),
            "https://git.example.com"
        );
        assert_eq!(normalize_url("https://host.io/gitlab").unwrap(), "https://host.io/gitlab");
    }
}
