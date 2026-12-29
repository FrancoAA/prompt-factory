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
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub author: String,
    pub created: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub id: String,
    pub name: String,
    pub to_status: String,
    pub to_category: String,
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
            .user_agent("prompt-factory-2")
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self {
            http,
            site,
            auth,
            cloud,
        })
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
        let req = req.header("Authorization", &self.auth);
        let (status, text) = crate::http::fetch(&self.http, req, "Jira", "Cannot reach Jira").await?;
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
            .map(comment_of)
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

    /// All statuses, by name, each once.
    pub async fn statuses(&self) -> Result<Vec<String>> {
        let v = self.send(self.http.get(self.api("status"))).await?;
        Ok(unique_names(json_list(&v).map(|st| s(&st["name"]))))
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

fn comment_of(c: &Value) -> Comment {
    Comment { author: s(&c["author"]["displayName"]), created: s(&c["created"]), body: rich_text(&c["body"]) }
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
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Object(_) => {
            let mut out = String::new();
            adf_walk(v, &mut out, 0);
            collapse_blank_lines(out.trim())
        }
        _ => String::new(),
    }
}

fn adf_walk(node: &Value, out: &mut String, depth: usize) {
    let t = node["type"].as_str().unwrap_or("");
    match t {
        "media" => {
            let alt = node["attrs"]["alt"].as_str().unwrap_or("").trim();
            out.push_str(&if alt.is_empty() { "[image]".to_string() } else { format!("[image: {alt}]") });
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
                    adf_walk(item, out, depth + 1);
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
            } else if t == "tableRow" {
                out.push_str("| ");
                for c in children.into_iter().flatten() {
                    let mut cell = String::new();
                    adf_walk(c, &mut cell, depth);
                    out.push_str(cell.trim().replace('\n', " ").as_str());
                    out.push_str(" | ");
                }
                out.push('\n');
            } else {
                for c in children.into_iter().flatten() {
                    adf_walk(c, out, depth);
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

/// A Jira project, for the Project filter.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraProject {
    pub key: String,
    pub name: String,
}

fn project_of(v: &Value) -> JiraProject {
    JiraProject { key: s(&v["key"]), name: s(&v["name"]) }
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

}
