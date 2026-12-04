//! Jira attachments for the page. Jira needs the user's credentials for each
//! file, and an `<img>` cannot send them. So the page loads
//! `jira-file://localhost/<id>` (or `/<id>/thumb`), and the backend fetches the
//! file with the credentials. Only images go to the page; other files open in
//! their own app from a local copy.

use crate::jira::{Attachment, Jira};
use anyhow::{Result, anyhow, bail};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use tauri::http::{Response, StatusCode, header};

/// Attachment details by id, from the last ticket panels the user opened.
static META: LazyLock<Mutex<HashMap<String, Attachment>>> = LazyLock::new(Default::default);
/// Recent image bytes, so that a panel opened again does not download again.
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
const CACHE_MAX: usize = 96 * 1024 * 1024;

#[derive(Default)]
struct Cache {
    map: HashMap<String, (Vec<u8>, String)>,
    order: VecDeque<String>,
    size: usize,
}

pub fn remember(list: &[Attachment]) {
    let mut m = META.lock().unwrap();
    for a in list {
        m.insert(a.id.clone(), a.clone());
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

async fn meta(jira: &Jira, id: &str) -> Result<Attachment> {
    if !valid_id(id) {
        bail!("Bad attachment id.");
    }
    if let Some(a) = META.lock().unwrap().get(id).cloned() {
        return Ok(a);
    }
    let a = jira.attachment(id).await?;
    remember(std::slice::from_ref(&a));
    Ok(a)
}

/// An image attachment (or its thumbnail) as bytes and a media type.
pub async fn image(jira: &Jira, id: &str, thumb: bool) -> Result<(Vec<u8>, String)> {
    let key = format!("{id}/{thumb}");
    if let Some(hit) = CACHE.lock().unwrap().map.get(&key).cloned() {
        return Ok(hit);
    }
    let a = meta(jira, id).await?;
    let url = if thumb && !a.thumbnail_url.is_empty() { &a.thumbnail_url } else { &a.content_url };
    if url.is_empty() {
        bail!("Jira gave no address for this attachment.");
    }
    let (bytes, served) = jira.download(url).await?;
    // Jira often serves files as application/octet-stream. Trust its file record then.
    let mime = if served.starts_with("image/") { served } else { a.mime_type.clone() };
    if !mime.starts_with("image/") {
        bail!("This attachment is not an image.");
    }
    let mut c = CACHE.lock().unwrap();
    if bytes.len() < CACHE_MAX / 4 {
        c.size += bytes.len();
        c.order.push_back(key.clone());
        c.map.insert(key, (bytes.clone(), mime.clone()));
        while c.size > CACHE_MAX {
            let Some(old) = c.order.pop_front() else { break };
            if let Some((b, _)) = c.map.remove(&old) {
                c.size -= b.len();
            }
        }
    }
    Ok((bytes, mime))
}

/// The response for `jira-file://localhost/<id>[/thumb]`.
pub async fn respond(jira: Result<Jira>, path: &str) -> Response<Vec<u8>> {
    let mut parts = path.trim_matches('/').split('/');
    let id = parts.next().unwrap_or("").to_string();
    let thumb = parts.next() == Some("thumb");
    let result = match jira {
        Ok(j) => image(&j, &id, thumb).await,
        Err(e) => Err(e),
    };
    match result {
        Ok((bytes, mime)) => Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, max-age=3600")
            .header("X-Content-Type-Options", "nosniff")
            .header(header::CONTENT_SECURITY_POLICY, "sandbox")
            .body(bytes)
            .unwrap(),
        Err(e) => Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .header(header::CONTENT_TYPE, "text/plain")
            .body(e.to_string().into_bytes())
            .unwrap(),
    }
}

/// File types that run code when opened. These are never opened: the folder opens instead.
const RISKY: &[&str] = &[
    "desktop", "sh", "bash", "zsh", "run", "bin", "appimage", "exe", "msi", "bat", "cmd", "com", "ps1",
    "jar", "py", "pl", "rb", "js", "vbs", "scr", "lnk", "app", "command", "deb", "rpm", "pkg", "dmg",
];

/// Downloads an attachment to the cache folder. Returns the file path and
/// true when it is safe to open the file itself (else open its folder).
pub async fn local_copy(jira: &Jira, id: &str) -> Result<(PathBuf, bool)> {
    let a = meta(jira, id).await?;
    let name: String = a
        .filename
        .chars()
        .map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c })
        .collect();
    let name = name.trim_start_matches('.').to_string();
    let name = if name.is_empty() { format!("attachment-{id}") } else { name };
    let dir = dirs::cache_dir()
        .ok_or_else(|| anyhow!("No cache folder."))?
        .join("handoff")
        .join("attachments")
        .join(id);
    let path = dir.join(&name);
    if !path.exists() {
        let (bytes, _) = jira.download(&a.content_url).await?;
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{name}.part"));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path)?;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Ok((path, !RISKY.contains(&ext.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_digits_only() {
        assert!(valid_id("10010"));
        assert!(!valid_id("../etc"));
        assert!(!valid_id(""));
        assert!(!valid_id("12a"));
    }
}
