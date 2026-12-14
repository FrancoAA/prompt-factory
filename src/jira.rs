//! Jira REST client. Works with Jira Cloud (email + API token, REST v3)
//! and Jira Data Center / Server (personal access token, REST v2).

use crate::store::json_list;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Jira {
    http: reqwest::Client,
    site: String,
    auth: String,
    cloud: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub display_name: String,
    pub account_id: String,
    pub email: String,
    pub avatar_url: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub key: String,
    pub summary: String,
    pub status: String,
    /// Jira status category: `new`, `indeterminate` or `done`.
    pub status_category: String,
    pub issue_type: String,
    pub priority: String,
    pub project_key: String,
    pub project_name: String,
    pub labels: Vec<String>,
    pub components: Vec<String>,
    /// The reporter's display name. Empty when Jira has no reporter.
    pub reporter: String,
    /// The assignee's display name. Empty: nobody.
    pub assignee: String,
    pub created: String,
    pub updated: String,
    pub url: String,
    pub description: String,
    /// A local task: it lives only in Prompt Factory (see tasks.rs).
    pub local: bool,
    /// The lane of a local task. Empty for a Jira ticket.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lane: String,
    /// The board source that made the card, for example a GitLab source. Empty: Jira or the user.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub author: String,
    /// Cloud `accountId`, or the Data Center user name. Used for mentions and "is it mine".
    pub author_id: String,
    pub created: String,
    pub updated: String,
    pub body: String,
}

/// A file attached to a ticket. The URLs stay in the backend: the page asks for
/// the file by id, and the backend adds the Jira credentials.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
    pub created: String,
    pub author: String,
    pub has_thumbnail: bool,
    #[serde(skip)]
    pub content_url: String,
    #[serde(skip)]
    pub thumbnail_url: String,
}

/// What the ticket panel reads on open: the description and comments with
/// image markers (`!att:<id>!` or `!<file name>!`), and the attachments.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub description: String,
    pub comments: Vec<Comment>,
    pub attachments: Vec<Attachment>,
}

/// The user a reply mentions.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub id: String,
    pub name: String,
    pub to_status: String,
    pub to_category: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct StatusInfo {
    pub name: String,
    pub category: String,
}

const FIELDS: &str =
    "summary,status,issuetype,priority,project,labels,components,reporter,assignee,created,updated,description";

impl Jira {
    pub fn new(site: &str, email: &str, token: &str) -> Result<Self> {
        let site = normalize_site(site)?;
        let email = email.trim();
        let cloud =
            !email.is_empty() || site.contains(".atlassian.net") || site.contains(".jira.com");
        let auth = if !email.is_empty() {
            let raw = format!("{email}:{}", token.trim());
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(raw)
            )
        } else {
            format!("Bearer {}", token.trim())
        };
        let http = reqwest::Client::builder()
            .user_agent("prompt-factory/0.1")
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self {
            http,
            site,
            auth,
            cloud,
        })
    }

    pub fn is_cloud(&self) -> bool {
        self.cloud
    }

    fn api(&self, path: &str) -> String {
        let v = if self.cloud { "3" } else { "2" };
        format!(
            "{}/rest/api/{v}/{}",
            self.site,
            path.trim_start_matches('/')
        )
    }

    pub fn browse_url(&self, key: &str) -> String {
        format!("{}/browse/{key}", self.site)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let req = req
            .header("Authorization", &self.auth)
            .header("Accept", "application/json")
            .build()
            .context("Bad Jira request")?;
        let what = crate::debug::on().then(|| format!("{} {}", req.method(), crate::debug::url_text(req.url())));
        let t0 = std::time::Instant::now();
        let resp = match self.http.execute(req).await {
            Ok(r) => r,
            Err(e) => {
                if let Some(w) = &what {
                    crate::debug::error("jira", &format!("{w} failed after {} ms: {}", crate::debug::ms(t0), crate::debug::chain(&e)));
                }
                return Err(anyhow::Error::new(e).context("Cannot reach Jira"));
            }
        };
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        crate::debug::http("jira", &what, t0, status, &text);
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .map(|v| jira_error_text(&v))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| text.chars().take(300).collect());
            return Err(match status.as_u16() {
                401 => anyhow!(
                    "Jira rejected the credentials (401). Check the email and the API token."
                ),
                403 => anyhow!("Jira denied access (403). {detail}"),
                404 => anyhow!("Jira returned 404. Check the site URL. {detail}"),
                _ => anyhow!("Jira error {status}: {detail}"),
            });
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text)
            .context("Jira returned a response that is not JSON. Check the site URL.")
    }

    pub async fn myself(&self) -> Result<Me> {
        let v = self.send(self.http.get(self.api("myself"))).await?;
        Ok(Me {
            display_name: s(&v["displayName"]),
            account_id: if v["accountId"].is_string() {
                s(&v["accountId"])
            } else {
                s(&v["name"])
            },
            email: s(&v["emailAddress"]),
            avatar_url: s(&v["avatarUrls"]["48x48"]),
        })
    }

    /// The tickets of a JQL search, at most `max` (a page of up to 100 at a time).
    pub async fn search_max(&self, jql: &str, max: usize) -> Result<Vec<Ticket>> {
        let page = max.clamp(1, 100).to_string();
        let mut out = Vec::new();
        if self.cloud {
            let mut next: Option<String> = None;
            loop {
                let mut q = vec![
                    ("jql", jql.to_string()),
                    ("fields", FIELDS.to_string()),
                    ("maxResults", page.clone()),
                ];
                if let Some(t) = &next {
                    q.push(("nextPageToken", t.clone()));
                }
                let v = self
                    .send(self.http.get(self.api("search/jql")).query(&q))
                    .await?;
                for i in json_list(&v["issues"]) {
                    out.push(self.ticket(i));
                }
                next = v["nextPageToken"].as_str().map(String::from);
                if next.is_none() || v["isLast"].as_bool() == Some(true) || out.len() >= max {
                    break;
                }
            }
        } else {
            let mut start = 0usize;
            loop {
                let q = [
                    ("jql", jql.to_string()),
                    ("fields", FIELDS.to_string()),
                    ("maxResults", page.clone()),
                    ("startAt", start.to_string()),
                ];
                let v = self
                    .send(self.http.get(self.api("search")).query(&q))
                    .await?;
                let issues = v["issues"].as_array().cloned().unwrap_or_default();
                let n = issues.len();
                for i in &issues {
                    out.push(self.ticket(i));
                }
                start += n;
                let total = v["total"].as_u64().unwrap_or(0) as usize;
                if n == 0 || start >= total || out.len() >= max {
                    break;
                }
            }
        }
        out.truncate(max);
        Ok(out)
    }

    /// `search_max`, and true when Jira has more tickets than `max`.
    pub async fn search_more(&self, jql: &str, max: usize) -> Result<(Vec<Ticket>, bool)> {
        let mut list = self.search_max(jql, max + 1).await?;
        let more = list.len() > max;
        list.truncate(max);
        Ok((list, more))
    }

    /// The names of all issue types and priorities, for the search filters.
    pub async fn type_names(&self) -> Result<Vec<String>> {
        let v = self.send(self.http.get(self.api("issuetype"))).await?;
        Ok(unique_names(json_list(&v).map(|t| s(&t["name"]))))
    }

    pub async fn priority_names(&self) -> Result<Vec<String>> {
        let v = self.send(self.http.get(self.api("priority"))).await?;
        // Jira's order: the highest first. Keep it.
        let mut out: Vec<String> = Vec::new();
        for n in json_list(&v).map(|p| s(&p["name"])) {
            if !n.is_empty() && !out.contains(&n) {
                out.push(n);
            }
        }
        Ok(out)
    }

    /// Jira's own suggestions for a JQL field (`assignee`, `labels`,
    /// `component`) that start with `text`: (the value for JQL, the name to show).
    pub async fn suggest(&self, field: &str, text: &str) -> Result<Vec<(String, String)>> {
        let v = self
            .send(self.http.get(self.api("jql/autocompletedata/suggestions")).query(&[("fieldName", field), ("fieldValue", text)]))
            .await?;
        Ok(json_list(&v["results"])
            .map(|r| (s(&r["value"]), strip_tags(&s(&r["displayName"]))))
            .filter(|(v, _)| !v.is_empty())
            .collect())
    }

    pub async fn issue(&self, key: &str) -> Result<Ticket> {
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("issue/{key}")))
                    .query(&[("fields", FIELDS)]),
            )
            .await?;
        Ok(self.ticket(&v))
    }

    pub async fn comments(&self, key: &str, max: usize) -> Result<Vec<Comment>> {
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("issue/{key}/comment")))
                    .query(&[("orderBy", "-created"), ("maxResults", &max.to_string())]),
            )
            .await?;
        let mut list: Vec<Comment> = json_list(&v["comments"])
            .map(|c| comment_of(c, None))
            .collect();
        // Some servers ignore orderBy. Keep the newest `max`, oldest first.
        list.sort_by(|a, b| a.created.cmp(&b.created));
        if list.len() > max {
            list.drain(0..list.len() - max);
        }
        Ok(list)
    }

    pub async fn transitions(&self, key: &str) -> Result<Vec<Transition>> {
        let v = self
            .send(self.http.get(self.api(&format!("issue/{key}/transitions"))))
            .await?;
        Ok(json_list(&v["transitions"])
            .map(|t| Transition {
                id: s(&t["id"]),
                name: s(&t["name"]),
                to_status: s(&t["to"]["name"]),
                to_category: s(&t["to"]["statusCategory"]["key"]),
            })
            .collect())
    }

    pub async fn do_transition(&self, key: &str, id: &str) -> Result<()> {
        self.send(
            self.http
                .post(self.api(&format!("issue/{key}/transitions")))
                .json(&json!({ "transition": { "id": id } })),
        )
        .await?;
        Ok(())
    }

    pub async fn set_label(&self, key: &str, label: &str, present: bool) -> Result<()> {
        let op = if present { "add" } else { "remove" };
        self.send(
            self.http
                .put(self.api(&format!("issue/{key}")))
                .json(&json!({ "update": { "labels": [ { op: label } ] } })),
        )
        .await?;
        Ok(())
    }

    pub async fn add_comment(&self, key: &str, text: &str) -> Result<()> {
        self.post_comment(key, text, None).await.map(|_| ())
    }

    fn comment_body(&self, text: &str, mention: Option<&Mention>) -> Value {
        if self.cloud {
            let mut doc = adf_from_text(text);
            if let Some(m) = mention.filter(|m| !m.id.is_empty()) {
                let node = json!({ "type": "mention", "attrs": { "id": m.id, "text": format!("@{}", m.name) } });
                match doc["content"].as_array_mut().and_then(|c| c.first_mut()) {
                    Some(first) => {
                        let inline = first["content"].as_array_mut().expect("paragraph content");
                        inline.insert(0, json!({ "type": "text", "text": " " }));
                        inline.insert(0, node);
                    }
                    None => doc["content"] = json!([{ "type": "paragraph", "content": [node] }]),
                }
            }
            json!({ "body": doc })
        } else {
            let text = wiki_from_text(text);
            let text = match mention.filter(|m| !m.id.is_empty()) {
                Some(m) => format!("[~{}] {text}", m.id),
                None => text,
            };
            json!({ "body": text })
        }
    }

    /// Adds a comment. `mention`: the author of the comment this one answers.
    pub async fn post_comment(&self, key: &str, text: &str, mention: Option<&Mention>) -> Result<Comment> {
        let v = self
            .send(
                self.http
                    .post(self.api(&format!("issue/{key}/comment")))
                    .json(&self.comment_body(text, mention)),
            )
            .await?;
        Ok(comment_of(&v, None))
    }

    pub async fn delete_comment(&self, key: &str, id: &str) -> Result<()> {
        self.send(self.http.delete(self.api(&format!("issue/{key}/comment/{id}"))))
            .await?;
        Ok(())
    }

    /// The description, all comments (up to 300) and the attachments, for the ticket panel.
    /// Images keep their place in the text as markers the page can show.
    pub async fn details(&self, key: &str) -> Result<Details> {
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("issue/{key}")))
                    .query(&[("fields", "description,attachment"), ("expand", "renderedFields")]),
            )
            .await?;
        let description = rich_text_marked(&v["fields"]["description"], &attachment_ids(&v["renderedFields"]["description"]));
        let attachments = json_list(&v["fields"]["attachment"])
            .map(attachment_of)
            .collect();
        let mut comments = Vec::new();
        let mut start = 0usize;
        loop {
            let page = self
                .send(
                    self.http
                        .get(self.api(&format!("issue/{key}/comment")))
                        .query(&[
                            ("orderBy", "created"),
                            ("expand", "renderedBody"),
                            ("maxResults", "100"),
                            ("startAt", &start.to_string()),
                        ]),
                )
                .await?;
            let list = page["comments"].as_array().cloned().unwrap_or_default();
            let n = list.len();
            comments.extend(list.iter().map(|c| comment_of(c, Some(&attachment_ids(&c["renderedBody"])))));
            start += n;
            let total = page["total"].as_u64().unwrap_or(0) as usize;
            if n == 0 || start >= total || comments.len() >= 300 {
                break;
            }
        }
        comments.sort_by(|a, b| a.created.cmp(&b.created));
        Ok(Details { description, comments, attachments })
    }

    pub async fn attachment(&self, id: &str) -> Result<Attachment> {
        let v = self.send(self.http.get(self.api(&format!("attachment/{id}")))).await?;
        Ok(attachment_of(&v))
    }

    /// Downloads a file from the Jira site with the Jira credentials. Refuses
    /// any other host, so the credentials never go to a different server.
    pub async fn download(&self, url: &str) -> Result<(Vec<u8>, String)> {
        const MAX: usize = 60 * 1024 * 1024;
        let site = reqwest::Url::parse(&self.site)?;
        let target = reqwest::Url::parse(url).context("Bad attachment URL")?;
        if target.scheme() != site.scheme() || target.host_str() != site.host_str() || target.port_or_known_default() != site.port_or_known_default() {
            bail!("The attachment is not on the Jira site.");
        }
        let what = crate::debug::on().then(|| format!("GET {} (file)", crate::debug::url_text(&target)));
        let t0 = std::time::Instant::now();
        let resp = self
            .http
            .get(target)
            .header("Authorization", &self.auth)
            .header("Accept", "*/*")
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .inspect_err(|e| {
                if let Some(w) = &what {
                    crate::debug::error("jira", &format!("{w} failed: {}", crate::debug::chain(e)));
                }
            })
            .context("Cannot reach Jira")?;
        if let Some(w) = &what {
            let line = format!("{w} → {} in {} ms, {}", resp.status().as_u16(), crate::debug::ms(t0), resp.content_length().map_or("unknown size".into(), |n| crate::debug::size(n as usize)));
            if resp.status().is_success() { crate::debug::log("jira", &line) } else { crate::debug::error("jira", &line) }
        }
        if !resp.status().is_success() {
            bail!("Jira returned {} for the attachment.", resp.status());
        }
        if resp.content_length().is_some_and(|n| n as usize > MAX) {
            bail!("The attachment is larger than 60 MB.");
        }
        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let bytes = resp.bytes().await?;
        if bytes.len() > MAX {
            bail!("The attachment is larger than 60 MB.");
        }
        Ok((bytes.to_vec(), mime))
    }

    /// Statuses used by the given projects. Falls back to all statuses.
    /// The projects the user can see, by name.
    pub async fn projects(&self) -> Result<Vec<JiraProject>> {
        let mut out = Vec::new();
        if self.cloud {
            let mut start = 0;
            loop {
                let v = self
                    .send(self.http.get(self.api("project/search")).query(&[
                        ("maxResults", "100".to_string()),
                        ("startAt", start.to_string()),
                        ("orderBy", "name".to_string()),
                    ]))
                    .await?;
                let page = v["values"].as_array().cloned().unwrap_or_default();
                out.extend(page.iter().map(project_of));
                start += page.len();
                if page.is_empty() || v["isLast"].as_bool().unwrap_or(true) || start >= 1000 {
                    break;
                }
            }
        } else {
            let v = self.send(self.http.get(self.api("project"))).await?;
            out.extend(json_list(&v).map(project_of));
        }
        out.sort_by_key(|p| p.name.to_lowercase());
        Ok(out)
    }

    /// The issue types that can be created in a project (no sub-tasks).
    pub async fn issue_types(&self, project: &str) -> Result<Vec<IssueType>> {
        let v = self
            .send(self.http.get(self.api(&format!("issue/createmeta/{project}/issuetypes"))).query(&[("maxResults", "100")]))
            .await?;
        // Cloud names the list `issueTypes`, Data Center `values`.
        let list = v["issueTypes"].as_array().or_else(|| v["values"].as_array()).cloned().unwrap_or_default();
        Ok(list
            .iter()
            .filter(|t| !t["subtask"].as_bool().unwrap_or(false))
            .map(|t| IssueType { id: s(&t["id"]), name: s(&t["name"]) })
            .collect())
    }

    /// The fields of the create screen of a project and issue type.
    pub async fn create_fields(&self, project: &str, type_id: &str) -> Result<CreateScreen> {
        let v = self
            .send(
                self.http
                    .get(self.api(&format!("issue/createmeta/{project}/issuetypes/{type_id}")))
                    .query(&[("maxResults", "200")]),
            )
            .await?;
        let list = v["fields"].as_array().or_else(|| v["values"].as_array()).cloned().unwrap_or_default();
        Ok(create_screen(&list))
    }

    /// Makes a Jira issue. Returns its key.
    pub async fn create_issue(&self, new: &NewIssue, screen: &CreateScreen, me: Option<&Me>) -> Result<String> {
        let has = |id: &str| screen.on_screen.iter().any(|f| f == id);
        let mut fields = serde_json::Map::new();
        fields.insert("project".into(), json!({ "key": new.project }));
        fields.insert("issuetype".into(), json!({ "id": new.issue_type }));
        fields.insert("summary".into(), json!(new.summary.trim()));
        if has("description") && !new.description.trim().is_empty() {
            let d = new.description.trim();
            fields.insert("description".into(), if self.cloud { adf_from_text(d) } else { json!(wiki_from_text(d)) });
        }
        if has("priority") && !new.priority.is_empty() {
            fields.insert("priority".into(), json!({ "name": new.priority }));
        }
        if has("labels") && !new.labels.is_empty() {
            let labels: Vec<String> = new.labels.iter().map(|l| l.replace(' ', "-")).collect();
            fields.insert("labels".into(), json!(labels));
        }
        if new.assign_to_me
            && has("assignee")
            && let Some(m) = me
        {
            fields.insert("assignee".into(), if self.cloud { json!({ "accountId": m.account_id }) } else { json!({ "name": m.account_id }) });
        }
        // Each field that Jira needs must have a value.
        for f in &screen.fields {
            let value = new.fields.get(&f.id).cloned().unwrap_or(Value::Null);
            if let Some(v) = field_value(f, &value)? {
                fields.insert(f.id.clone(), v);
            }
        }
        let v = self.send(self.http.post(self.api("issue")).json(&json!({ "fields": fields }))).await?;
        let key = s(&v["key"]);
        if key.is_empty() {
            bail!("Jira did not return the key of the new issue.");
        }
        Ok(key)
    }

    /// Links two issues with Jira's "Relates" link type.
    pub async fn relate(&self, a: &str, b: &str) -> Result<()> {
        let body = json!({ "type": { "name": "Relates" }, "inwardIssue": { "key": a }, "outwardIssue": { "key": b } });
        self.send(self.http.post(self.api("issueLink")).json(&body)).await.map(|_| ())
    }

    /// Assigns the issue to me. For a create screen with no assignee field.
    pub async fn assign(&self, key: &str, me: &Me) -> Result<()> {
        let body = if self.cloud { json!({ "accountId": me.account_id }) } else { json!({ "name": me.account_id }) };
        self.send(self.http.put(self.api(&format!("issue/{key}/assignee"))).json(&body)).await.map(|_| ())
    }

    pub async fn statuses(&self, project_keys: &[String]) -> Result<Vec<StatusInfo>> {
        let mut out: Vec<StatusInfo> = Vec::new();
        for p in project_keys {
            if let Ok(v) = self
                .send(self.http.get(self.api(&format!("project/{p}/statuses"))))
                .await
            {
                for it in json_list(&v) {
                    for st in json_list(&it["statuses"]) {
                        out.push(StatusInfo {
                            name: s(&st["name"]),
                            category: s(&st["statusCategory"]["key"]),
                        });
                    }
                }
            }
        }
        if out.is_empty() {
            let v = self.send(self.http.get(self.api("status"))).await?;
            for st in json_list(&v) {
                out.push(StatusInfo {
                    name: s(&st["name"]),
                    category: s(&st["statusCategory"]["key"]),
                });
            }
        }
        out.sort();
        out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
        Ok(out)
    }

    fn ticket(&self, i: &Value) -> Ticket {
        let f = &i["fields"];
        let key = s(&i["key"]);
        Ticket {
            url: self.browse_url(&key),
            key,
            summary: s(&f["summary"]),
            status: s(&f["status"]["name"]),
            status_category: s(&f["status"]["statusCategory"]["key"]),
            issue_type: s(&f["issuetype"]["name"]),
            priority: s(&f["priority"]["name"]),
            project_key: s(&f["project"]["key"]),
            project_name: s(&f["project"]["name"]),
            labels: json_list(&f["labels"])
                .filter_map(|l| l.as_str().map(String::from))
                .collect(),
            components: json_list(&f["components"])
                .map(|c| s(&c["name"]))
                .filter(|n| !n.is_empty())
                .collect(),
            reporter: s(&f["reporter"]["displayName"]),
            assignee: s(&f["assignee"]["displayName"]),
            created: s(&f["created"]),
            updated: s(&f["updated"]),
            description: rich_text(&f["description"]),
            ..Default::default()
        }
    }
}

fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// `media`: the attachment ids of the comment's images, in order (from its rendered HTML).
/// With them the body keeps image markers; without them, plain text for prompts.
fn comment_of(c: &Value, media: Option<&[String]>) -> Comment {
    let a = &c["author"];
    Comment {
        id: s(&c["id"]),
        author: s(&a["displayName"]),
        author_id: if a["accountId"].is_string() { s(&a["accountId"]) } else { s(&a["name"]) },
        created: s(&c["created"]),
        updated: s(&c["updated"]),
        body: match media {
            Some(ids) => rich_text_marked(&c["body"], ids),
            None => rich_text(&c["body"]),
        },
    }
}

fn attachment_of(a: &Value) -> Attachment {
    let thumbnail_url = s(&a["thumbnail"]);
    Attachment {
        id: s(&a["id"]),
        filename: s(&a["filename"]),
        mime_type: s(&a["mimeType"]),
        size: a["size"].as_u64().unwrap_or(0),
        created: s(&a["created"]),
        author: s(&a["author"]["displayName"]),
        has_thumbnail: !thumbnail_url.is_empty(),
        content_url: s(&a["content"]),
        thumbnail_url,
    }
}

/// The attachment ids in rendered Jira HTML, in order. An image inside a link
/// to the same file counts once.
fn attachment_ids(html: &Value) -> Vec<String> {
    let html = html.as_str().unwrap_or("");
    const PATTERNS: [&str; 4] = ["attachment/content/", "secure/attachment/", "attachment/thumbnail/", "data-attachment-id=\""];
    let mut found: Vec<(usize, String)> = Vec::new();
    for p in PATTERNS {
        let mut from = 0;
        while let Some(i) = html[from..].find(p) {
            let at = from + i + p.len();
            let id: String = html[at..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if !id.is_empty() {
                found.push((from + i, id));
            }
            from = at;
        }
    }
    found.sort();
    let mut ids: Vec<String> = found.into_iter().map(|(_, id)| id).collect();
    ids.dedup();
    ids
}

/// Names with no empty or double entry, in A-Z order.
fn unique_names(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = names.filter(|n| !n.is_empty()).collect();
    out.sort_by_key(|n| n.to_lowercase());
    out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    out
}

/// Jira's suggestion names mark the typed part with `<b>`: the text alone.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

pub fn normalize_site(site: &str) -> Result<String> {
    let mut s = site.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        bail!("Enter the Jira site URL.");
    }
    if !s.starts_with("http://") && !s.starts_with("https://") {
        s = format!("https://{s}");
    }
    // People often paste a board or issue URL. Keep only the origin
    // unless the server lives under a context path (Data Center).
    const PAGE_PATHS: [&str; 8] = [
        "/browse/",
        "/secure/",
        "/issues/",
        "/jira/software",
        "/jira/core",
        "/jira/your-work",
        "/jira/projects",
        "/jira/servicedesk",
    ];
    if let Some(idx) = PAGE_PATHS.iter().filter_map(|p| s.find(p)).min() {
        s.truncate(idx);
    }
    Ok(s)
}

fn jira_error_text(v: &Value) -> String {
    let mut parts: Vec<String> = json_list(&v["errorMessages"])
        .filter_map(|m| m.as_str().map(String::from))
        .collect();
    if let Some(obj) = v["errors"].as_object() {
        for (k, m) in obj {
            // A custom field id says nothing to the user: Jira's text names the field.
            if k.starts_with("customfield_") {
                parts.push(s(m));
            } else {
                parts.push(format!("{k}: {}", s(m)));
            }
        }
    }
    if parts.is_empty()
        && let Some(m) = v["message"].as_str()
    {
        parts.push(m.to_string());
    }
    parts.join(" ")
}

/// Converts a Jira description or comment to plain text.
/// Cloud returns Atlassian Document Format (JSON). Data Center returns wiki text.
pub fn rich_text(v: &Value) -> String {
    rich_text_with(v, &mut Media { ids: &[], next: 0, marked: false })
}

/// Like `rich_text`, but each image becomes a marker for the ticket panel:
/// `!att:<id>!` when its attachment is known, else `!<file name>!` (wiki style,
/// as Data Center writes it).
pub fn rich_text_marked(v: &Value, ids: &[String]) -> String {
    rich_text_with(v, &mut Media { ids, next: 0, marked: true })
}

struct Media<'a> {
    ids: &'a [String],
    next: usize,
    marked: bool,
}

fn rich_text_with(v: &Value, media: &mut Media) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Object(_) => {
            let mut out = String::new();
            adf_walk(v, &mut out, 0, media);
            collapse_blank_lines(out.trim())
        }
        _ => String::new(),
    }
}

fn adf_walk(node: &Value, out: &mut String, depth: usize, media: &mut Media) {
    let t = node["type"].as_str().unwrap_or("");
    match t {
        "media" => {
            let alt = node["attrs"]["alt"].as_str().unwrap_or("").trim();
            let id = media.ids.get(media.next).cloned();
            media.next += 1;
            let mark = match (media.marked, id) {
                (true, Some(id)) => format!("!att:{id}!"),
                (true, None) if !alt.is_empty() && !alt.contains('!') => format!("!{alt}!"),
                _ if !alt.is_empty() => format!("[image: {alt}]"),
                _ => "[image]".to_string(),
            };
            out.push_str(&mark);
            out.push('\n');
        }
        "text" => out.push_str(node["text"].as_str().unwrap_or("")),
        "hardBreak" => out.push('\n'),
        "mention" => out.push_str(node["attrs"]["text"].as_str().unwrap_or("@someone")),
        "emoji" => out.push_str(node["attrs"]["text"].as_str().unwrap_or("")),
        "inlineCard" | "blockCard" => out.push_str(node["attrs"]["url"].as_str().unwrap_or("")),
        "rule" => out.push_str("\n---\n"),
        _ => {
            let block = matches!(
                t,
                "paragraph"
                    | "heading"
                    | "bulletList"
                    | "orderedList"
                    | "codeBlock"
                    | "blockquote"
                    | "table"
                    | "panel"
            );
            if t == "heading" {
                let level = node["attrs"]["level"].as_u64().unwrap_or(2) as usize;
                out.push_str(&"#".repeat(level.min(6)));
                out.push(' ');
            }
            if t == "codeBlock" {
                out.push_str("```\n");
            }
            let children = node["content"].as_array();
            if t == "bulletList" || t == "orderedList" {
                for (i, item) in children.into_iter().flatten().enumerate() {
                    out.push_str(&"  ".repeat(depth));
                    if t == "orderedList" {
                        out.push_str(&format!("{}. ", i + 1));
                    } else {
                        out.push_str("- ");
                    }
                    adf_walk(item, out, depth + 1, media);
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
            } else if t == "tableRow" {
                out.push_str("| ");
                for c in children.into_iter().flatten() {
                    let mut cell = String::new();
                    adf_walk(c, &mut cell, depth, media);
                    out.push_str(cell.trim().replace('\n', " ").as_str());
                    out.push_str(" | ");
                }
                out.push('\n');
            } else {
                for c in children.into_iter().flatten() {
                    adf_walk(c, out, depth, media);
                }
            }
            if t == "codeBlock" {
                out.push_str("\n```");
            }
            if block && !out.ends_with("\n\n") {
                out.push_str(if t == "paragraph" && depth > 0 {
                    "\n"
                } else {
                    "\n\n"
                });
            }
        }
    }
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in s.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.trim().to_string()
}

/// A Jira project, for the New task dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraProject {
    pub key: String,
    pub name: String,
}

fn project_of(v: &Value) -> JiraProject {
    JiraProject { key: s(&v["key"]), name: s(&v["name"]) }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueType {
    pub id: String,
    pub name: String,
}

/// A value the user can choose for a field.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldOption {
    pub id: String,
    pub name: String,
}

/// A field of the create screen that Prompt Factory asks for: a required
/// field with no default value that is not one of the usual fields.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateField {
    pub id: String,
    pub name: String,
    /// text | textarea | number | date | select | multiselect | unsupported
    pub kind: String,
    pub options: Vec<FieldOption>,
}

/// The create screen of a project and issue type.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CreateScreen {
    /// The ids of all fields on the screen. Jira refuses a field that is not on it.
    pub on_screen: Vec<String>,
    /// The required fields that Prompt Factory must ask for.
    pub fields: Vec<CreateField>,
    /// The priorities the screen allows.
    pub priorities: Vec<String>,
}

/// What the New task dialog sends to make a Jira issue.
#[derive(Debug, Clone, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NewIssue {
    pub project: String,
    /// The issue type id.
    pub issue_type: String,
    pub summary: String,
    pub description: String,
    pub priority: String,
    pub labels: Vec<String>,
    pub assign_to_me: bool,
    /// The values of the required fields, by field id: a string, or a list of
    /// option ids for a multiselect.
    pub fields: std::collections::BTreeMap<String, Value>,
    /// The board lane to put the new ticket in. Jira does not get it; empty
    /// leaves the ticket where its first status puts it.
    pub lane: String,
    /// The board that shows the new ticket (its JQL may not return it). Empty: the first board.
    pub board: String,
}

/// Fields that the dialog fills by itself, or that Jira fills.
const OWN_FIELDS: [&str; 9] = ["project", "issuetype", "summary", "description", "priority", "labels", "assignee", "reporter", "attachment"];

fn create_screen(list: &[Value]) -> CreateScreen {
    let mut screen = CreateScreen::default();
    for f in list {
        let id = if f["fieldId"].is_string() { s(&f["fieldId"]) } else { s(&f["key"]) };
        if id.is_empty() {
            continue;
        }
        screen.on_screen.push(id.clone());
        let options: Vec<FieldOption> = json_list(&f["allowedValues"])
            .map(|o| FieldOption {
                id: s(&o["id"]),
                name: if o["value"].is_string() { s(&o["value"]) } else { s(&o["name"]) },
            })
            .filter(|o| !o.id.is_empty())
            .collect();
        if id == "priority" {
            screen.priorities = options.iter().map(|o| o.name.clone()).collect();
        }
        let required = f["required"].as_bool().unwrap_or(false);
        let has_default = f["hasDefaultValue"].as_bool().unwrap_or(false);
        if !required || has_default || OWN_FIELDS.contains(&id.as_str()) {
            continue;
        }
        let schema = &f["schema"];
        let custom = s(&schema["custom"]);
        let kind = match (s(&schema["type"]).as_str(), s(&schema["items"]).as_str()) {
            ("string", _) if custom.ends_with(":textarea") => "textarea",
            ("string", _) => "text",
            ("number", _) => "number",
            ("date", _) => "date",
            ("option" | "component" | "version" | "priority", _) if !options.is_empty() => "select",
            ("array", "option" | "component" | "version") if !options.is_empty() => "multiselect",
            ("array", "string") => "labels",
            _ => "unsupported",
        };
        screen.fields.push(CreateField { id, name: s(&f["name"]), kind: kind.into(), options });
    }
    screen
}

/// The JSON value of a field from what the user gave.
fn field_value(f: &CreateField, v: &Value) -> Result<Option<Value>> {
    let text = match v {
        Value::String(t) => t.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let ids: Vec<String> = match v {
        Value::Array(a) => a.iter().map(s).filter(|x| !x.is_empty()).collect(),
        _ if !text.is_empty() => vec![text.clone()],
        _ => vec![],
    };
    if ids.is_empty() {
        bail!("Fill \"{}\": Jira needs it.", f.name);
    }
    Ok(Some(match f.kind.as_str() {
        "text" | "textarea" | "date" => json!(text),
        "number" => json!(text.parse::<f64>().map_err(|_| anyhow!("\"{}\" must be a number.", f.name))?),
        "select" => json!({ "id": ids[0] }),
        "multiselect" => json!(ids.iter().map(|i| json!({ "id": i })).collect::<Vec<_>>()),
        "labels" => json!(ids.iter().flat_map(|i| i.split([',', ' '])).map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>()),
        _ => bail!("Prompt Factory cannot fill \"{}\". Create the task in Prompt Factory only, or create it in Jira.", f.name),
    }))
}

/// Text as an ADF document, with the light Markdown that agents write:
/// paragraphs (a blank line between them), lines in a paragraph, `- ` or
/// `* ` bullets, `1.` numbered items, `code` and **bold**.
fn adf_from_text(text: &str) -> Value {
    let mut content: Vec<Value> = Vec::new();
    for block in text.split("\n\n").filter(|p| !p.trim().is_empty()) {
        // Lines of a block: a run of list items becomes one list.
        let mut lines: Vec<&str> = Vec::new();
        let mut items: Vec<Value> = Vec::new();
        let mut ordered = false;
        let flush_lines = |lines: &mut Vec<&str>, content: &mut Vec<Value>| {
            if lines.is_empty() {
                return;
            }
            let mut inline = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                if i > 0 {
                    inline.push(json!({ "type": "hardBreak" }));
                }
                inline.extend(adf_inline(line));
            }
            content.push(json!({ "type": "paragraph", "content": inline }));
            lines.clear();
        };
        let flush_items = |items: &mut Vec<Value>, ordered: bool, content: &mut Vec<Value>| {
            if !items.is_empty() {
                content.push(json!({ "type": if ordered { "orderedList" } else { "bulletList" }, "content": std::mem::take(items) }));
            }
        };
        for line in block.lines() {
            match list_item(line) {
                Some((num, rest)) => {
                    flush_lines(&mut lines, &mut content);
                    if !items.is_empty() && num != ordered {
                        flush_items(&mut items, ordered, &mut content);
                    }
                    ordered = num;
                    items.push(json!({ "type": "listItem", "content": [{ "type": "paragraph", "content": adf_inline(rest) }] }));
                }
                None => {
                    flush_items(&mut items, ordered, &mut content);
                    lines.push(line);
                }
            }
        }
        flush_lines(&mut lines, &mut content);
        flush_items(&mut items, ordered, &mut content);
    }
    json!({ "type": "doc", "version": 1, "content": content })
}

/// A Markdown list line: (numbered, the text after the marker).
fn list_item(line: &str) -> Option<(bool, &str)> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some((false, rest));
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 4 {
        let rest = &t[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((true, r));
        }
    }
    None
}

/// The text nodes of one line: `code` and **bold** get their marks.
fn adf_inline(line: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut push = |text: &str, mark: Option<&str>| {
        if text.is_empty() {
            return;
        }
        match mark {
            Some(m) => out.push(json!({ "type": "text", "text": text, "marks": [{ "type": m }] })),
            None => out.push(json!({ "type": "text", "text": text })),
        }
    };
    let mut rest = line;
    while !rest.is_empty() {
        let code = rest.find('`');
        let bold = rest.find("**");
        // The first marker that has its end on the line.
        let next = match (code, bold) {
            (Some(c), Some(b)) if b < c => Some((b, "**", "strong")),
            (Some(c), _) => Some((c, "`", "code")),
            (None, Some(b)) => Some((b, "**", "strong")),
            (None, None) => None,
        };
        let Some((at, marker, mark)) = next else { break };
        let after = &rest[at + marker.len()..];
        match after.find(marker).filter(|&end| end > 0) {
            Some(end) => {
                push(&rest[..at], None);
                push(&after[..end], Some(mark));
                rest = &after[end + marker.len()..];
            }
            None => {
                // No end: the marker is ordinary text.
                push(&rest[..at + marker.len()], None);
                rest = after;
            }
        }
    }
    push(rest, None);
    // Next to each other, plain texts make one node (fewer nodes, same text).
    let mut merged: Vec<Value> = Vec::new();
    for v in out {
        match (merged.last_mut(), v.get("marks").is_none()) {
            (Some(last), true) if last.get("marks").is_none() => {
                let joined = format!("{}{}", last["text"].as_str().unwrap_or_default(), v["text"].as_str().unwrap_or_default());
                last["text"] = json!(joined);
            }
            _ => merged.push(v),
        }
    }
    merged
}

/// The same light Markdown as Jira Data Center wiki markup: `code` becomes
/// {{code}} and **bold** becomes *bold*. Bullets and numbers stay: "- " and
/// "1. " lines read as lists there too.
fn wiki_from_text(text: &str) -> String {
    text.lines()
        .map(|line| {
            let mut out = String::new();
            for v in adf_inline(line) {
                let t = v["text"].as_str().unwrap_or_default();
                match v["marks"][0]["type"].as_str() {
                    Some("code") => out.push_str(&format!("{{{{{t}}}}}")),
                    Some("strong") => out.push_str(&format!("*{t}*")),
                    _ => out.push_str(t),
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_names_the_field_not_its_id() {
        let v = json!({ "errorMessages": [], "errors": { "customfield_11142": "Planned Fix version is required.", "summary": "Too long." } });
        assert_eq!(jira_error_text(&v), "Planned Fix version is required. summary: Too long.");
    }

    #[test]
    fn create_screen_asks_only_for_required_fields_with_no_default() {
        let list = json!([
            { "fieldId": "summary", "name": "Summary", "required": true, "schema": { "type": "string" } },
            { "fieldId": "priority", "name": "Priority", "required": false, "schema": { "type": "priority" },
              "allowedValues": [{ "id": "2", "name": "High" }, { "id": "3", "name": "Medium" }] },
            { "fieldId": "components", "name": "Component", "required": true, "schema": { "type": "array", "items": "component" },
              "allowedValues": [{ "id": "10", "name": "Web" }] },
            { "fieldId": "customfield_1", "name": "Team", "required": true, "schema": { "type": "option", "custom": "x:select" },
              "allowedValues": [{ "id": "7", "value": "Blue" }] },
            { "fieldId": "customfield_2", "name": "Notes", "required": true, "hasDefaultValue": true, "schema": { "type": "string" } },
            { "fieldId": "customfield_3", "name": "Who", "required": true, "schema": { "type": "user" } }
        ]);
        let sc = create_screen(list.as_array().unwrap());
        assert_eq!(sc.priorities, vec!["High", "Medium"]);
        assert!(sc.on_screen.contains(&"priority".to_string()));
        let kinds: Vec<(&str, &str)> = sc.fields.iter().map(|f| (f.id.as_str(), f.kind.as_str())).collect();
        assert_eq!(kinds, vec![("components", "multiselect"), ("customfield_1", "select"), ("customfield_3", "unsupported")]);
        assert_eq!(sc.fields[1].options[0].name, "Blue");
        assert_eq!(field_value(&sc.fields[0], &json!(["10"])).unwrap(), Some(json!([{ "id": "10" }])));
        assert!(field_value(&sc.fields[1], &json!("")).is_err());
        assert!(field_value(&sc.fields[2], &json!("x")).is_err());
    }

    #[test]
    fn adf_to_text() {
        let doc = json!({"type":"doc","version":1,"content":[
            {"type":"paragraph","content":[{"type":"text","text":"Hello "},{"type":"text","text":"world"}]},
            {"type":"bulletList","content":[
                {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]}]},
                {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}
            ]}
        ]});
        assert_eq!(rich_text(&doc), "Hello world\n\n- one\n- two");
    }

    #[test]
    fn suggestion_names_lose_their_marks() {
        assert_eq!(strip_tags("<b>Fr</b>an Ortiz - fran@example.com"), "Fran Ortiz - fran@example.com");
        assert_eq!(strip_tags("R&amp;D"), "R&D");
        assert_eq!(unique_names(["Bug", "bug", "", "Task"].into_iter().map(String::from)), ["Bug", "Task"]);
    }

    #[test]
    fn site_normalization() {
        assert_eq!(
            normalize_site("acme.atlassian.net/").unwrap(),
            "https://acme.atlassian.net"
        );
        assert_eq!(
            normalize_site("https://acme.atlassian.net/browse/PAY-1").unwrap(),
            "https://acme.atlassian.net"
        );
        assert_eq!(
            normalize_site("https://acme.atlassian.net/jira/software/projects/X").unwrap(),
            "https://acme.atlassian.net"
        );
        assert_eq!(
            normalize_site("https://corp.com/jira/browse/X-1").unwrap(),
            "https://corp.com/jira"
        );
        assert_eq!(
            normalize_site("https://corp.com/jira").unwrap(),
            "https://corp.com/jira"
        );
    }

    #[test]
    fn images_become_markers() {
        let doc = json!({"type":"doc","version":1,"content":[
            {"type":"paragraph","content":[{"type":"text","text":"See:"}]},
            {"type":"mediaSingle","content":[{"type":"media","attrs":{"id":"uuid-1","type":"file","alt":"shot.png"}}]},
            {"type":"mediaSingle","content":[{"type":"media","attrs":{"id":"uuid-2","type":"file","alt":"second.png"}}]}
        ]});
        assert_eq!(rich_text(&doc), "See:\n\n[image: shot.png]\n[image: second.png]");
        let ids = attachment_ids(&json!(
            "<p>See:</p><a href=\"/secure/attachment/10010/shot.png\"><img src=\"/rest/api/3/attachment/content/10010\"></a><img src=\"/rest/api/3/attachment/thumbnail/10011\">"
        ));
        assert_eq!(ids, ["10010", "10011"]);
        assert_eq!(rich_text_marked(&doc, &ids), "See:\n\n!att:10010!\n!att:10011!");
        assert_eq!(rich_text_marked(&doc, &ids[..1]), "See:\n\n!att:10010!\n!second.png!");
    }

    #[test]
    fn reply_mentions_the_author() {
        let j = Jira::new("https://acme.atlassian.net", "a@b.c", "t").unwrap();
        let m = Mention { id: "acc-1".into(), name: "Sam Lee".into() };
        let b = j.comment_body("Done.", Some(&m));
        assert_eq!(b["body"]["content"][0]["content"][0]["type"], "mention");
        assert_eq!(b["body"]["content"][0]["content"][0]["attrs"]["id"], "acc-1");
        assert_eq!(b["body"]["content"][0]["content"][2]["text"], "Done.");
        let dc = Jira::new("https://jira.corp.com", "", "t").unwrap();
        assert_eq!(dc.comment_body("Done.", Some(&Mention { id: "slee".into(), name: "Sam".into() }))["body"], "[~slee] Done.");
    }

    #[test]
    fn agent_markdown_becomes_adf_lists_and_marks() {
        let v = adf_from_text("Done: `abc123` is **live**.\n- one `a/b`\n- two\n1. first\n\nlast `open");
        let c = &v["content"];
        assert_eq!(c[0]["type"], "paragraph");
        assert_eq!(c[0]["content"][1], json!({ "type": "text", "text": "abc123", "marks": [{ "type": "code" }] }));
        assert_eq!(c[0]["content"][3], json!({ "type": "text", "text": "live", "marks": [{ "type": "strong" }] }));
        assert_eq!(c[1]["type"], "bulletList");
        assert_eq!(c[1]["content"].as_array().unwrap().len(), 2);
        assert_eq!(c[1]["content"][0]["content"][0]["content"][1]["marks"][0]["type"], "code");
        assert_eq!(c[2]["type"], "orderedList");
        // A backtick with no end stays text.
        assert_eq!(c[3]["content"], json!([{ "type": "text", "text": "last `open" }]));
        assert_eq!(rich_text(&v).lines().next(), Some("Done: abc123 is live."));
        assert_eq!(wiki_from_text("`a` and **b**\n- c"), "{{a}} and *b*\n- c");
    }

    #[test]
    fn adf_roundtrip_paragraphs() {
        let v = adf_from_text("a\nb\n\nc");
        assert_eq!(rich_text(&v), "a\nb\n\nc");
    }
}
