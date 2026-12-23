//! One request to Jira, GitLab or GitHub, with its lines in the debug log.

use crate::debug;
use anyhow::{Context, Result};
use reqwest::{Client, RequestBuilder, StatusCode};

/// Sends a request and reads the body as text. `name` is the service, for the
/// log and the errors. With `missing_ok` a 404 is a normal answer, not an error.
pub async fn fetch(client: &Client, req: RequestBuilder, name: &str, unreachable: &'static str, missing_ok: bool) -> Result<(StatusCode, String)> {
    let area = name.to_lowercase();
    let req = req
        .header("Accept", "application/json")
        .build()
        .with_context(|| format!("Bad {name} request"))?;
    let what = debug::on().then(|| format!("{} {}", req.method(), debug::url_text(req.url())));
    let t0 = std::time::Instant::now();
    let resp = match client.execute(req).await {
        Ok(r) => r,
        Err(e) => {
            if let Some(w) = &what {
                debug::error(&area, &format!("{w} failed after {} ms: {}", debug::ms(t0), debug::chain(&e)));
            }
            return Err(anyhow::Error::new(e).context(unreachable));
        }
    };
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if missing_ok && status == StatusCode::NOT_FOUND {
        if let Some(w) = &what {
            debug::log(&area, &format!("{w} → 404 in {} ms (not there)", debug::ms(t0)));
        }
    } else {
        debug::http(&area, &what, t0, status, &text);
    }
    Ok((status, text))
}
