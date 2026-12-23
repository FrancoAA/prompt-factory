//! GitLab REST client (v4) with a personal or project access token.
//! Prompt Factory uses it to open a merge request when QA passes, to find the merge
//! request of a ticket, to show its state, pipeline and approvals, and to
//! merge, rebase or add it to the merge train.

use crate::store::json_list;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct GitLab {
    http: reqwest::Client,
    base: String,
    token: String,
    /// Project id → merge trains are on. Read once per project.
    trains: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<u64, bool>>>,
}

/// One GitLab list of open merge requests. Empty fields do not filter.
#[derive(Debug, Clone, Default)]
pub struct MrQuery {
    /// Words of the title or the description.
    pub text: String,
    pub project: String,
    pub reviewer: String,
    pub author: String,
    pub assignee: String,
    pub label: String,
    pub drafts: bool,
    pub updated_after: String,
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

#[cfg(test)]
#[test]
fn only_a_clear_answer_is_a_refusal() {
    assert!(is_refusal(&anyhow!("GitLab error 400 Bad Request: line_code can't be blank")));
    assert!(is_refusal(&anyhow!("GitLab error 422 Unprocessable Entity: x")));
    assert!(!is_refusal(&anyhow!("GitLab error 500 Internal Server Error: x")), "GitLab may have made it");
    assert!(!is_refusal(&anyhow!("Cannot reach GitLab")), "the answer was lost");
}

const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 10;

/// True when GitLab answered and refused the request as not valid (400 or
/// 422). Then it made nothing. A network error or a 5xx can come after GitLab
/// made the thing, so it is not a refusal.
pub fn is_refusal(e: &anyhow::Error) -> bool {
    let m = e.to_string();
    m.starts_with("GitLab error 400") || m.starts_with("GitLab error 422")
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
    pub pipeline_id: u64,
    pub approved_by: u32,
    /// 0 when the instance has no approval rules (GitLab Free).
    pub approvals_required: u32,
    pub target_branch: String,
    pub source_branch: String,
    /// The head commit. Merge calls send it, so GitLab refuses when the branch moved.
    pub sha: String,
    /// Commits on the target branch that the source branch does not have.
    pub behind: u32,
    pub rebase_in_progress: bool,
    /// The last merge or rebase error that GitLab keeps on the MR.
    pub merge_error: String,
    /// Auto-merge is set: GitLab merges (or adds to the train) when the pipeline passes.
    pub auto_merge: bool,
    /// The token's user can merge this MR.
    pub can_merge: bool,
    pub author: String,
    /// The project uses merge trains (GitLab Premium).
    pub merge_trains: bool,
    /// The MR's car on the merge train: idle | stale | fresh | merging | merged ("" = not on the train).
    pub train_status: String,
    /// The comments of people on the MR, resolved ones included.
    pub comments: u32,
    /// When GitLab merged it. Empty: not merged, or read by an older version.
    pub merged_at: String,
}

/// A comment on a merge request with its replies: a review thread that is not
/// resolved, or a single comment.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    /// The id of the GitLab discussion.
    pub id: String,
    /// The number of its first note, and of the newest one: a reply changes it.
    pub first: u64,
    pub note: u64,
    pub author: String,
    pub username: String,
    pub body: String,
    /// The file and the line. Empty and 0: the comment is not on a line.
    pub path: String,
    pub line: u64,
    /// The line is one that the MR removes.
    pub removed: bool,
    /// The head commit that the reviewer saw.
    pub commit: String,
    pub url: String,
    pub created: String,
    /// When the newest note came.
    pub updated: String,
    /// True: a thread that GitLab can resolve. False: a single comment.
    pub thread: bool,
    pub replies: Vec<ReviewReply>,
    /// From the run (engine/reviews.rs): when it went to the agent. Empty: not
    /// sent, or a reply came after it.
    pub sent: String,
    /// The agent's answer.
    pub answer: String,
    /// It waits for the agent: ticked in the panel, and Autopilot can send it.
    pub open: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewReply {
    pub note: u64,
    pub author: String,
    pub username: String,
    pub body: String,
    pub created: String,
}

impl ReviewComment {
    /// `src/a.rs:12`, `src/a.rs`, or empty.
    pub fn place(&self) -> String {
        match self.line {
            0 => self.path.clone(),
            n => format!("{}:{n}", self.path),
        }
    }
    /// The user name of the person who wrote the newest note.
    pub fn last_user(&self) -> &str {
        self.replies.last().map_or(&self.username, |r| &r.username)
    }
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

/// The repository path in a remote URL, on any host: `group/repo` from
/// `git@my-alias:group/repo.git` or `https://host/group/repo`. For remotes
/// that use an SSH host alias instead of the GitLab host.
pub fn remote_path(remote: &str) -> Option<String> {
    let remote = remote.trim();
    let path = if let Some((_, rest)) = remote.split_once("://") {
        rest.split_once('/').map(|(_, p)| p.to_string())?
    } else {
        remote.split_once(':').map(|(_, p)| p.to_string())?
    };
    let path = path.trim_matches('/').trim_end_matches(".git").trim_matches('/').to_string();
    path.contains('/').then_some(path)
}

/// The URL to clone a merge request's repository, from its web URL:
/// `https://host/group/app/-/merge_requests/12` → `https://host/group/app.git`.
pub fn clone_url(web_url: &str) -> String {
    match web_url.split_once("/-/") {
        Some((repo, _)) => format!("{repo}.git"),
        None => String::new(),
    }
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
            .user_agent("prompt-factory/0.1")
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self { http, base, token, trains: Default::default() })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn api(&self, path: &str) -> String {
        format!("{}/api/v4/{path}", self.base)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        self.send_with(req, false).await.map(|v| v.unwrap_or(Value::Null))
    }

    /// Like `send`, but a 404 is an answer, not an error: `Ok(None)`. For
    /// lookups where "not there" is normal (an MR that is not on the merge train).
    async fn find(&self, req: reqwest::RequestBuilder) -> Result<Option<Value>> {
        self.send_with(req, true).await
    }

    async fn send_with(&self, req: reqwest::RequestBuilder, missing_ok: bool) -> Result<Option<Value>> {
        let req = req.header("PRIVATE-TOKEN", &self.token);
        let (status, text) = crate::http::fetch(&self.http, req, "GitLab", "Cannot reach GitLab. Check the network or the VPN.", missing_ok).await?;
        if missing_ok && status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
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
            return Ok(Some(Value::Null));
        }
        serde_json::from_str(&text).map(Some).context("GitLab returned a response that is not JSON. Check the URL.")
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

    /// The number of commits on `source` that are not on `target`.
    pub async fn commits_ahead(&self, project: &GlProject, target: &str, source: &str) -> Result<usize> {
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("projects/{}/repository/compare", project.id)))
                    .query(&[("from", target), ("to", source), ("straight", "false")]),
            )
            .await?;
        Ok(v["commits"].as_array().map_or(0, Vec::len))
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

    /// Takes the draft mark off the MR's title, so it is ready for review.
    pub async fn mark_ready(&self, mr: &MergeRequest) -> Result<MergeRequest> {
        let mut title = mr.title.trim().to_string();
        for p in ["Draft:", "[Draft]", "(Draft)", "Draft -", "WIP:", "[WIP]"] {
            if title.len() >= p.len() && title[..p.len()].eq_ignore_ascii_case(p) {
                title = title[p.len()..].trim().to_string();
            }
        }
        let v = self
            .send(
                self.http
                    .put(self.api(&format!("projects/{}/merge_requests/{}", mr.project_id, mr.iid)))
                    .json(&json!({ "title": title })),
            )
            .await?;
        let out = mr_from(&v, mr.project_id, &mr.project_path);
        Ok(self.refresh(&out).await.unwrap_or(out))
    }

    /// The 20 merge requests that changed last, in all projects and states.
    async fn newest_mrs(&self, filter: &[(&str, &str)]) -> Result<Value> {
        let all = [("scope", "all"), ("state", "all"), ("order_by", "updated_at"), ("per_page", "20")];
        self.send(self.http.get(self.api("merge_requests")).query(&all).query(filter)).await
    }

    /// The merge requests that name a Jira key in the title, the description
    /// or the source branch. GitLab searches only the title and the
    /// description, so the branch is checked here. The newest first.
    pub async fn find_mrs_for_key(&self, key: &str) -> Result<Vec<MergeRequest>> {
        let v = self.newest_mrs(&[("search", key), ("in", "title,description")]).await?;
        Ok(list_mrs(&v, |m| {
            ["title", "source_branch", "description"]
                .iter()
                .any(|k| names_key(m[*k].as_str().unwrap_or_default(), key))
        }))
    }

    /// The merge requests from `branch`, in all projects that the token can
    /// see, the newest first. A run knows its branch, and the search by the
    /// key misses an MR whose title and description do not name the key.
    pub async fn find_mrs_for_branch(&self, branch: &str) -> Result<Vec<MergeRequest>> {
        let v = self.newest_mrs(&[("source_branch", branch)]).await?;
        Ok(list_mrs(&v, |m| m["source_branch"].as_str() == Some(branch)))
    }

    /// The open merge requests of a board source, the oldest first.
    /// It reads all pages, up to `MAX_PAGES`; more is an error, so that the
    /// cards that are not on the first pages do not leave the board.
    /// `me` is the token user's name. The list call does not give pipelines;
    /// `refresh` reads them.
    pub async fn source_mrs(&self, src: &crate::config::MrSource, me: &str) -> Result<Vec<SourceMr>> {
        use crate::config::MrWho;
        let mut q: Vec<(&str, String)> = vec![
            ("state", "opened".into()),
            ("scope", "all".into()),
            // The order of creation does not change while the pages are
            // read (an update would move a merge request to another page).
            ("order_by", "created_at".into()),
            ("sort", "asc".into()),
            ("per_page", PER_PAGE.to_string()),
        ];
        match src.who {
            MrWho::Reviewer => q.push(("reviewer_username", me.into())),
            MrWho::Assignee => q.push(("assignee_username", me.into())),
            MrWho::Author => q.push(("author_username", me.into())),
            MrWho::Anyone if src.projects.is_empty() => bail!("Add the projects. \"All in these projects\" needs them."),
            MrWho::Anyone => {}
        }
        if !src.labels.is_empty() {
            q.push(("labels", src.labels.join(",")));
        }
        if !src.drafts {
            q.push(("wip", "no".into()));
        }
        let urls: Vec<String> = if src.projects.is_empty() {
            vec![self.api("merge_requests")]
        } else {
            src.projects.iter().map(|p| self.api(&format!("projects/{}/merge_requests", enc(p)))).collect()
        };
        let mut out: Vec<SourceMr> = Vec::new();
        // All pages: a merge request that is not in the list leaves the board.
        let mut rows: Vec<Value> = Vec::new();
        for url in urls {
            for page in 1..=MAX_PAGES {
                let v = self.send(self.http.get(&url).query(&q).query(&[("page", page)])).await?;
                let list = v.as_array().cloned().unwrap_or_default();
                let full = list.len() >= PER_PAGE;
                rows.extend(list);
                if !full {
                    break;
                }
                if page == MAX_PAGES {
                    bail!("The source finds more than {} merge requests. Add projects or labels to make it smaller.", PER_PAGE * MAX_PAGES);
                }
            }
        }
        {
            for raw in &rows {
                if !src.drafts && raw["draft"].as_bool().unwrap_or(false) {
                    continue;
                }
                let Some(m) = source_mr(raw) else { continue };
                if !out.iter().any(|x| x.mr.project_path == m.mr.project_path && x.mr.iid == m.mr.iid) {
                    out.push(m);
                }
            }
        }
        Ok(out)
    }

    /// The merge requests of one list that `keep` keeps, the newest change
    /// first, at most `limit`. True: GitLab has more.
    pub async fn find_mrs(&self, q: &MrQuery, limit: usize, keep: impl Fn(&SourceMr) -> bool) -> Result<(Vec<SourceMr>, bool)> {
        let mut p: Vec<(&str, &str)> = vec![("state", "opened"), ("scope", "all"), ("order_by", "updated_at"), ("sort", "desc")];
        for (k, v) in [
            ("search", &q.text),
            ("reviewer_username", &q.reviewer),
            ("author_username", &q.author),
            ("assignee_username", &q.assignee),
            ("labels", &q.label),
            ("updated_after", &q.updated_after),
        ] {
            if !v.is_empty() {
                p.push((k, v));
            }
        }
        if !q.drafts {
            p.push(("wip", "no"));
        }
        let url = if q.project.is_empty() { self.api("merge_requests") } else { self.api(&format!("projects/{}/merge_requests", enc(&q.project))) };
        let mut out: Vec<SourceMr> = Vec::new();
        for page in 1..=MAX_PAGES {
            let v = self.send(self.http.get(&url).query(&p).query(&[("per_page", PER_PAGE), ("page", page)])).await?;
            let rows = v.as_array().map_or(0, Vec::len);
            out.extend(json_list(&v).filter_map(source_mr).filter(|m| (q.drafts || !m.mr.draft) && keep(m)));
            if out.len() > limit {
                out.truncate(limit);
                return Ok((out, true));
            }
            if rows < PER_PAGE {
                return Ok((out, false));
            }
        }
        Ok((out, true))
    }

    /// One merge request with the text for its card. None: GitLab does not have it, or gives no access.
    pub async fn mr_by_path(&self, project: &str, iid: u64) -> Result<Option<SourceMr>> {
        let v = self.find(self.http.get(self.api(&format!("projects/{}/merge_requests/{iid}", enc(project))))).await?;
        Ok(v.as_ref().and_then(source_mr))
    }

    /// The paths of your projects that match the text, the last active first.
    pub async fn find_projects(&self, text: &str, limit: usize) -> Result<Vec<String>> {
        let n = limit.to_string();
        let mut q = vec![("membership", "true"), ("simple", "true"), ("archived", "false"), ("order_by", "last_activity_at"), ("per_page", &n)];
        if !text.is_empty() {
            q.extend([("search", text), ("search_namespaces", "true")]);
        }
        let v = self.send(self.http.get(self.api("projects")).query(&q)).await?;
        Ok(json_list(&v).filter_map(|p| p["path_with_namespace"].as_str().map(String::from)).collect())
    }

    pub async fn find_users(&self, text: &str) -> Result<Vec<GlUser>> {
        let v = self.send(self.http.get(self.api("users")).query(&[("search", text), ("active", "true"), ("per_page", "20")])).await?;
        let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
        Ok(json_list(&v).map(|u| GlUser { username: s(&u["username"]), name: s(&u["name"]) }).collect())
    }

    /// The labels of a project and its groups that match the text.
    pub async fn project_labels(&self, project: &str, text: &str) -> Result<Vec<String>> {
        let mut q = vec![("per_page", "50")];
        if !text.is_empty() {
            q.push(("search", text));
        }
        let v = self.send(self.http.get(self.api(&format!("projects/{}/labels", enc(project)))).query(&q)).await?;
        Ok(json_list(&v).filter_map(|l| l["name"].as_str().map(String::from)).collect())
    }

    /// The MR's API path. An MR that T3 Code reported has no project id yet: use its path.
    fn mr_api(&self, mr: &MergeRequest, tail: &str) -> String {
        let project = if mr.project_id > 0 { mr.project_id.to_string() } else { enc(&mr.project_path) };
        self.api(&format!("projects/{project}/merge_requests/{}{tail}", mr.iid))
    }

    /// True when `url` is on this GitLab server.
    pub fn owns(&self, url: &str) -> bool {
        let host = |u: &str| {
            u.split("://").nth(1).unwrap_or(u).split('/').next().unwrap_or_default().to_ascii_lowercase()
        };
        !url.is_empty() && host(url) == host(&self.base)
    }

    /// Merges now (`auto` false), or when the pipeline passes (`auto` true).
    pub async fn merge(&self, mr: &MergeRequest, auto: bool) -> Result<()> {
        let mut body = json!({ "sha": mr.sha });
        if auto {
            // `auto_merge` is the GitLab 17+ name; older servers read the second one.
            body["auto_merge"] = json!(true);
            body["merge_when_pipeline_succeeds"] = json!(true);
        }
        self.send(self.http.put(self.mr_api(mr, "/merge")).json(&body))
            .await
            .map_err(|e| merge_error(e, "merge"))?;
        Ok(())
    }

    /// Asks GitLab to rebase the source branch onto the target branch. GitLab
    /// does it in the background; `rebase_in_progress` shows when it ends.
    pub async fn rebase(&self, mr: &MergeRequest) -> Result<()> {
        self.send(self.http.put(self.mr_api(mr, "/rebase")))
            .await
            .map_err(|e| merge_error(e, "rebase"))?;
        Ok(())
    }

    /// Adds the MR to the merge train, now or when its pipeline passes.
    pub async fn add_to_train(&self, mr: &MergeRequest, when_pipeline_succeeds: bool) -> Result<()> {
        self.send(
            self.http
                .post(self.api(&format!("projects/{}/merge_trains/merge_requests/{}", mr.project_id, mr.iid)))
                .json(&json!({ "sha": mr.sha, "when_pipeline_succeeds": when_pipeline_succeeds })),
        )
        .await
        .map_err(|e| merge_error(e, "add to the merge train"))?;
        Ok(())
    }

    /// Runs the failed jobs of the MR's head pipeline again.
    pub async fn retry_pipeline(&self, mr: &MergeRequest) -> Result<()> {
        if mr.pipeline_id == 0 {
            bail!("Merge request !{} has no pipeline.", mr.iid);
        }
        self.send(self.http.post(self.api(&format!(
            "projects/{}/pipelines/{}/retry",
            mr.project_id, mr.pipeline_id
        ))))
        .await
        .map_err(|e| merge_error(e, "retry the pipeline"))?;
        Ok(())
    }

    /// The failed jobs of the MR's head pipeline, each with the end of its log.
    pub async fn failed_jobs(&self, mr: &MergeRequest) -> Result<Vec<FailedJob>> {
        if mr.pipeline_id == 0 {
            return Ok(vec![]);
        }
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("projects/{}/pipelines/{}/jobs", mr.project_id, mr.pipeline_id)))
                    .query(&[("scope[]", "failed"), ("per_page", "20")]),
            )
            .await?;
        let mut out = Vec::new();
        for j in json_list(&v) {
            // A job that may fail does not make the pipeline fail.
            if j["allow_failure"].as_bool() == Some(true) {
                continue;
            }
            let id = j["id"].as_u64().unwrap_or(0);
            let s = |k: &str| j[k].as_str().unwrap_or_default().to_string();
            // Logs of the first three jobs only: they are long.
            let log = if out.len() < 3 {
                self.job_log_tail(mr.project_id, id).await.unwrap_or_default()
            } else {
                String::new()
            };
            out.push(FailedJob { name: s("name"), stage: s("stage"), web_url: s("web_url"), log });
        }
        Ok(out)
    }

    async fn job_log_tail(&self, project_id: u64, job_id: u64) -> Result<String> {
        let resp = self
            .http
            .get(self.api(&format!("projects/{project_id}/jobs/{job_id}/trace")))
            .header("PRIVATE-TOKEN", &self.token)
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("GitLab error {}", resp.status());
        }
        Ok(log_tail(&resp.text().await.unwrap_or_default(), 60, 5000))
    }

    /// The comments on the MR that are not resolved, the oldest first.
    pub async fn review_comments(&self, mr: &MergeRequest) -> Result<Vec<ReviewComment>> {
        let url = self.mr_api(mr, "/discussions");
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let v = self.send(self.http.get(&url).query(&[("per_page", PER_PAGE), ("page", page)])).await?;
            out.extend(json_list(&v).filter_map(|d| review_comment(d, &mr.web_url)));
            if v.as_array().map_or(0, Vec::len) < PER_PAGE {
                break;
            }
        }
        Ok(out)
    }

    /// The head commit of each push to the MR, newest first. GitLab keeps them
    /// after a rebase, and after the merge deletes the branch.
    pub async fn pushed_heads(&self, mr: &MergeRequest) -> Result<Vec<String>> {
        let v = self.send(self.http.get(self.mr_api(mr, "/versions")).query(&[("per_page", PER_PAGE)])).await?;
        Ok(json_list(&v).filter_map(|x| x["head_commit_sha"].as_str().map(String::from)).collect())
    }

    /// Stops auto-merge (and a wait for the merge train).
    pub async fn cancel_auto_merge(&self, mr: &MergeRequest) -> Result<()> {
        self.send(self.http.post(self.mr_api(mr, "/cancel_merge_when_pipeline_succeeds")))
            .await?;
        Ok(())
    }

    async fn project_trains(&self, project_id: u64) -> bool {
        if let Some(on) = self.trains.lock().unwrap().get(&project_id) {
            return *on;
        }
        let Ok(v) = self.send(self.http.get(self.api(&format!("projects/{project_id}")))).await else {
            return false;
        };
        let on = v["merge_trains_enabled"].as_bool().unwrap_or(false);
        self.trains.lock().unwrap().insert(project_id, on);
        on
    }

    /// The MR's diff versions (base, start, head), for comments on a line.
    pub async fn diff_refs(&self, mr: &MergeRequest) -> Result<DiffRefs> {
        let v = self.send(self.http.get(self.mr_api(mr, ""))).await?;
        let r = &v["diff_refs"];
        let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
        let refs = DiffRefs { base: s("base_sha"), start: s("start_sha"), head: s("head_sha") };
        if refs.head.is_empty() {
            bail!("GitLab gave no diff for merge request !{}.", mr.iid);
        }
        Ok(refs)
    }

    /// Starts a discussion on a line of the MR's new version. Returns the
    /// comment's web link. GitLab refuses a line that is not in the diff.
    pub async fn comment_on_line(&self, mr: &MergeRequest, refs: &DiffRefs, path: &str, line: u64, body: &str) -> Result<String> {
        let v = self
            .send(self.http.post(self.mr_api(mr, "/discussions")).json(&json!({
                "body": body,
                "position": {
                    "position_type": "text",
                    "base_sha": refs.base,
                    "start_sha": refs.start,
                    "head_sha": refs.head,
                    "old_path": path,
                    "new_path": path,
                    "new_line": line,
                },
            })))
            .await?;
        Ok(self.note_link(mr, &v["notes"][0]["id"]))
    }

    /// A comment on the MR, not on a line. Returns its web link.
    pub async fn comment(&self, mr: &MergeRequest, body: &str) -> Result<String> {
        let v = self.send(self.http.post(self.mr_api(mr, "/notes")).json(&json!({ "body": body }))).await?;
        Ok(self.note_link(mr, &v["id"]))
    }

    fn note_link(&self, mr: &MergeRequest, id: &Value) -> String {
        match id.as_u64() {
            Some(n) if !mr.web_url.is_empty() => format!("{}#note_{n}", mr.web_url),
            _ => mr.web_url.clone(),
        }
    }

    /// Reads the MR, its head pipeline, its approvals and its merge train car.
    pub async fn refresh(&self, mr: &MergeRequest) -> Result<MergeRequest> {
        let v = self
            .send(self.http.get(self.mr_api(mr, "")).query(&[
                ("include_diverged_commits_count", "true"),
                ("include_rebase_in_progress", "true"),
            ]))
            .await?;
        let project_id = v["project_id"].as_u64().unwrap_or(mr.project_id);
        let mut out = mr_from(&v, project_id, &mr.project_path);
        out.merge_trains = self.project_trains(project_id).await;
        if out.merge_trains && out.state == "opened" {
            out.train_status = self
                .find(self.http.get(self.api(&format!(
                    "projects/{project_id}/merge_trains/merge_requests/{}",
                    mr.iid
                ))))
                .await
                .ok()
                .flatten()
                .and_then(|t| t["status"].as_str().map(String::from))
                .unwrap_or_default();
        }
        // Approval rules need GitLab Premium; on Free this call can fail. Keep going.
        if let Ok(a) = self
            .send(self.http.get(self.api(&format!(
                "projects/{project_id}/merge_requests/{}/approvals",
                mr.iid
            ))))
            .await
        {
            out.approved_by = a["approved_by"].as_array().map(|x| x.len() as u32).unwrap_or(0);
            out.approvals_required = a["approvals_required"].as_u64().unwrap_or(0) as u32;
        }
        Ok(out)
    }
}

/// The commits of an MR's diff: GitLab needs them for a comment on a line.
#[derive(Debug, Clone, Default)]
pub struct DiffRefs {
    pub base: String,
    pub start: String,
    pub head: String,
}

/// A merge request that a board source found, with the text for its card.
#[derive(Debug, Clone, Default)]
pub struct SourceMr {
    pub mr: MergeRequest,
    pub description: String,
    pub created: String,
    pub updated: String,
    pub labels: Vec<String>,
    /// User names. `mr.author` is the full name.
    pub author: String,
    pub reviewers: Vec<String>,
    pub assignees: Vec<String>,
}

/// A merge request from GitLab's JSON. None: it has no number or no project.
fn source_mr(raw: &Value) -> Option<SourceMr> {
    let mr = list_mrs(&Value::Array(vec![raw.clone()]), |_| true).pop()?;
    if mr.iid == 0 || mr.project_path.is_empty() {
        return None;
    }
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let users = |k: &str| json_list(&raw[k]).map(|u| text(&u["username"])).collect();
    Some(SourceMr {
        mr,
        description: text(&raw["description"]),
        created: text(&raw["created_at"]),
        updated: text(&raw["updated_at"]),
        labels: json_list(&raw["labels"]).filter_map(|l| l.as_str().map(String::from)).collect(),
        author: text(&raw["author"]["username"]),
        reviewers: users("reviewers"),
        assignees: users("assignees"),
    })
}

/// A job that made a pipeline fail.
#[derive(Debug, Clone, Default)]
pub struct FailedJob {
    pub name: String,
    pub stage: String,
    pub web_url: String,
    /// The end of the job log, without terminal color codes.
    pub log: String,
}

/// The last `lines` lines of a job log (at most `max` bytes), without ANSI
/// codes and GitLab's section markers.
pub fn log_tail(log: &str, lines: usize, max: usize) -> String {
    let mut clean = String::with_capacity(log.len());
    let mut chars = log.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ ... letter
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c != '\r' {
            clean.push(c);
        }
    }
    let kept: Vec<&str> = clean
        .lines()
        .filter(|l| !l.starts_with("section_start:") && !l.starts_with("section_end:") && !l.trim().is_empty())
        .collect();
    let mut out = kept[kept.len().saturating_sub(lines)..].join("\n");
    if out.len() > max {
        let mut cut = out.len() - max;
        while !out.is_char_boundary(cut) {
            cut += 1;
        }
        out = out[cut..].to_string();
    }
    out
}

/// Merge requests from a GitLab list, with their project path.
fn list_mrs(v: &Value, keep: impl Fn(&Value) -> bool) -> Vec<MergeRequest> {
    json_list(v)
        .filter(|m| keep(m))
        .map(|m| {
            let path = m["references"]["full"]
                .as_str()
                .and_then(|r| r.split('!').next())
                .unwrap_or_default()
                .to_string();
            mr_from(m, m["project_id"].as_u64().unwrap_or(0), &path)
        })
        .collect()
}

/// True when `text` names `key` as a whole word: "AP-12" is in
/// "feature/AP-12-fix" but not in "AP-123".
pub fn names_key(text: &str, key: &str) -> bool {
    let (t, k) = (text.to_ascii_uppercase(), key.to_ascii_uppercase());
    t.match_indices(&k).any(|(i, _)| {
        let before = t[..i].chars().next_back();
        let after = t[i + k.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_digit())
    })
}

/// A clear message for a refused merge, rebase or train call.
fn merge_error(e: anyhow::Error, what: &str) -> anyhow::Error {
    let s = e.to_string();
    let why = if s.contains("405") || s.contains("406") || s.contains("422") {
        "GitLab says that it cannot do this now. Check the merge request in GitLab."
    } else if s.contains("409") {
        "The branch changed after Prompt Factory read it. Wait for the next refresh, then try again."
    } else if s.contains("401") || s.contains("403") {
        "Your GitLab user does not have permission."
    } else {
        ""
    };
    if why.is_empty() {
        anyhow!("Could not {what}. {s}")
    } else {
        anyhow!("Could not {what}. {why} ({s})")
    }
}

/// One GitLab discussion. None: it is resolved, or GitLab wrote it ("added 2 commits").
fn review_comment(d: &Value, web_url: &str) -> Option<ReviewComment> {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let notes: Vec<&Value> = json_list(&d["notes"]).filter(|n| n["system"].as_bool() != Some(true)).collect();
    let (first, last) = (*notes.first()?, *notes.last()?);
    let thread = first["resolvable"].as_bool().unwrap_or(false);
    if thread && first["resolved"].as_bool().unwrap_or(false) {
        return None;
    }
    let id = |n: &Value| n["id"].as_u64().unwrap_or(0);
    let pos = &first["position"];
    let removed = pos["new_line"].is_null() && pos["old_line"].is_u64();
    let (path, line) = if removed { ("old_path", "old_line") } else { ("new_path", "new_line") };
    Some(ReviewComment {
        id: s(&d["id"]),
        first: id(first),
        note: id(last),
        author: s(&first["author"]["name"]),
        username: s(&first["author"]["username"]),
        body: s(&first["body"]),
        path: s(&pos[path]),
        line: pos[line].as_u64().unwrap_or(0),
        removed,
        commit: s(&pos["head_sha"]),
        url: format!("{web_url}#note_{}", id(first)),
        created: s(&first["created_at"]),
        updated: s(&last["created_at"]),
        thread,
        replies: notes[1..]
            .iter()
            .map(|n| ReviewReply {
                note: id(n),
                author: s(&n["author"]["name"]),
                username: s(&n["author"]["username"]),
                body: s(&n["body"]),
                created: s(&n["created_at"]),
            })
            .collect(),
        ..Default::default()
    })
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
        pipeline_id: pipe["id"].as_u64().unwrap_or(0),
        approved_by: 0,
        approvals_required: 0,
        target_branch: s("target_branch"),
        source_branch: s("source_branch"),
        sha: s("sha"),
        behind: v["diverged_commits_count"].as_u64().unwrap_or(0) as u32,
        rebase_in_progress: v["rebase_in_progress"].as_bool().unwrap_or(false),
        merge_error: s("merge_error"),
        auto_merge: v["merge_when_pipeline_succeeds"].as_bool().unwrap_or(false)
            || v["auto_merge_enabled"].as_bool().unwrap_or(false),
        // Only the single-MR call has `user`. Unknown: assume yes, GitLab still checks.
        can_merge: v["user"]["can_merge"].as_bool().unwrap_or(true),
        author: v["author"]["name"].as_str().unwrap_or_default().to_string(),
        merge_trains: false,
        train_status: String::new(),
        comments: v["user_notes_count"].as_u64().unwrap_or(0) as u32,
        merged_at: s("merged_at"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discussion_is_one_review_comment() {
        let note = |id: u64, who: &str, body: &str| json!({ "id": id, "body": body, "system": false, "resolvable": true, "resolved": false,
            "created_at": format!("2026-12-23T10:00:{id:02}Z"), "author": { "name": who, "username": who.to_lowercase() } });
        let mut first = note(5, "Dana", "Add a test.");
        first["position"] = json!({ "new_path": "src/a.rs", "old_path": "src/a.rs", "new_line": 12, "old_line": null, "head_sha": "abc" });
        let d = json!({ "id": "d1", "individual_note": false, "notes": [first.clone(), note(9, "Lee", "Also for no date.")] });
        let c = review_comment(&d, "https://gl/x/-/merge_requests/1").unwrap();
        assert_eq!((c.place().as_str(), c.first, c.note, c.thread, c.removed), ("src/a.rs:12", 5, 9, true, false));
        assert_eq!(c.url, "https://gl/x/-/merge_requests/1#note_5");
        assert_eq!((c.replies.len(), c.last_user(), c.updated.as_str()), (1, "lee", "2026-12-23T10:00:09Z"));
        // A line that the MR removes has only the old line.
        first["position"] = json!({ "new_path": "b.rs", "old_path": "a.rs", "new_line": null, "old_line": 3, "head_sha": "abc" });
        let c = review_comment(&json!({ "id": "d2", "notes": [first.clone()] }), "").unwrap();
        assert_eq!((c.place().as_str(), c.removed), ("a.rs:3", true));
        // Not on a line, and nobody can resolve it.
        let mut single = note(6, "Lee", "Nice.");
        single["resolvable"] = json!(false);
        let c = review_comment(&json!({ "id": "d3", "notes": [single] }), "").unwrap();
        assert_eq!((c.place().as_str(), c.thread), ("", false));
        // Resolved threads and the notes of GitLab are not there.
        first["resolved"] = json!(true);
        assert!(review_comment(&json!({ "id": "d4", "notes": [first] }), "").is_none());
        let mut sys = note(7, "Lee", "added 2 commits");
        sys["system"] = json!(true);
        assert!(review_comment(&json!({ "id": "d5", "notes": [sys] }), "").is_none());
    }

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
        // Any host: SSH aliases.
        assert_eq!(remote_path("git@work-gitlab:team/app.git").as_deref(), Some("team/app"));
        assert_eq!(remote_path("ssh://git@alias:2222/team/sub/app.git").as_deref(), Some("team/sub/app"));
        assert_eq!(remote_path("/home/me/app"), None);
        assert_eq!(clone_url("https://git.example.com/team/app/-/merge_requests/3"), "https://git.example.com/team/app.git");
        assert_eq!(clone_url(""), "");
    }

    #[test]
    fn job_log_tail_is_clean() {
        let log = "section_start:1:x\r\n\u{1b}[32;1mok\u{1b}[0m\n\nline 2\nerror: boom\nsection_end:1:x\n";
        assert_eq!(log_tail(log, 2, 100), "line 2\nerror: boom");
        assert_eq!(log_tail(log, 10, 100), "ok\nline 2\nerror: boom");
        assert_eq!(log_tail(log, 10, 4), "boom");
    }

    #[test]
    fn key_must_be_a_whole_word() {
        assert!(names_key("feature/AP-12-fix", "AP-12"));
        assert!(names_key("ap-12: Fix it", "AP-12"));
        assert!(!names_key("AP-123 Fix", "AP-12"));
        assert!(!names_key("XAP-12", "AP-12"));
        assert!(names_key("Fixes [AP-12]", "AP-12"));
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
