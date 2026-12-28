//! Web access (Settings → App → Web access): serves the board to browsers.
//!
//! The browser gets the same UI as the window. `POST /api/invoke/<command>`
//! runs the same command functions as the window (see `web_invoke` in
//! main.rs), and `GET /api/events` streams each snapshot as a server-sent
//! event. Jira files come from `/files/<id>`.
//!
//! The page gives full control of Prompt Factory, so each request needs the access
//! token. The access link (`/?token=…`) puts it in an HttpOnly cookie. POST
//! requests from other origins are refused. A new token signs out all browsers.
//!
//! The same server answers MCP clients at `/mcp` (see mcp.rs), with their own
//! token. It runs when browsers or MCP (or both) are on; each part answers only
//! when it is on.

use crate::config::{self, Vault};
use crate::engine::{S, Snapshot};
use axum::{
    Form, Json, Router,
    body::{Body, Bytes},
    extract::{Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{broadcast, oneshot, watch};

const COOKIE: &str = "handoff_web";
/// The keyring entry of the token.
const TOKEN_ID: &str = "access";

static TOKEN: Mutex<String> = Mutex::new(String::new());
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
static LAST_ERROR: Mutex<String> = Mutex::new(String::new());
static CLIENTS: AtomicUsize = AtomicUsize::new(0);
/// Settings → App → Web access: "Serve the board to browsers" and "Accept MCP connections".
static BROWSERS: AtomicBool = AtomicBool::new(false);
static MCP: AtomicBool = AtomicBool::new(false);
/// One start or stop at a time.
static APPLY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Running {
    addr: SocketAddr,
    stop: oneshot::Sender<()>,
}

/// Snapshots for the open event streams, as JSON.
fn events() -> &'static broadcast::Sender<Arc<str>> {
    static EVENTS: OnceLock<broadcast::Sender<Arc<str>>> = OnceLock::new();
    EVENTS.get_or_init(|| broadcast::channel(16).0)
}

/// Goes up when the server stops or the token changes: open event streams end.
fn epoch() -> &'static watch::Sender<u64> {
    static EPOCH: OnceLock<watch::Sender<u64>> = OnceLock::new();
    EPOCH.get_or_init(|| watch::channel(0).0)
}

/// Sends a snapshot to the open browsers. Does nothing when none is open.
pub fn publish(snap: &Snapshot) {
    let tx = events();
    if tx.receiver_count() > 0
        && let Ok(s) = serde_json::to_string(snap)
    {
        let _ = tx.send(s.into());
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebStatus {
    pub enabled: bool,
    pub address: String,
    pub port: u16,
    pub running: bool,
    /// Why the server did not start. Empty when it runs or is off.
    pub error: String,
    /// Addresses to open, without the token.
    pub urls: Vec<String>,
    pub token: String,
    /// Open browser pages (event streams).
    pub clients: usize,
    pub mcp: bool,
    pub mcp_board: String,
    pub mcp_lane: String,
    /// The MCP token, when MCP is on and the server runs.
    pub mcp_token: String,
    /// The bots that called in the last 24 hours, and the last call.
    pub mcp_calls: crate::mcp::Calls,
}

pub fn status(sh: &S) -> WebStatus {
    let w = sh.config().web;
    let addr = RUNNING.lock().unwrap().as_ref().map(|r| r.addr);
    WebStatus {
        enabled: w.enabled,
        address: w.address,
        port: w.port,
        running: addr.is_some(),
        error: LAST_ERROR.lock().unwrap().clone(),
        urls: addr.map(urls).unwrap_or_default(),
        token: if addr.is_some() && w.enabled { token() } else { String::new() },
        clients: CLIENTS.load(Ordering::Relaxed),
        mcp_token: if addr.is_some() && w.mcp { crate::mcp::token() } else { String::new() },
        mcp_calls: crate::mcp::calls(),
        mcp: w.mcp,
        mcp_board: w.mcp_board,
        mcp_lane: w.mcp_lane,
    }
}

/// The addresses where other computers find the server.
fn urls(addr: SocketAddr) -> Vec<String> {
    let port = addr.port();
    if !addr.ip().is_unspecified() {
        return vec![format!("http://{}/", SocketAddr::new(addr.ip(), port))];
    }
    // The address of the default route, and of Tailscale when it has a route.
    // A UDP connect sends no packet; it only picks the local address.
    let mut ips: Vec<IpAddr> = vec![];
    for probe in ["192.0.2.1:9", "100.100.100.100:53"] {
        let ip = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| s.connect(probe).and_then(|_| s.local_addr()))
            .map(|a| a.ip());
        if let Ok(ip) = ip
            && !ip.is_loopback()
            && !ip.is_unspecified()
            && !ips.contains(&ip)
        {
            ips.push(ip);
        }
    }
    let mut out: Vec<String> = ips.into_iter().map(|ip| format!("http://{}/", SocketAddr::new(ip, port))).collect();
    out.push(format!("http://127.0.0.1:{port}/"));
    out
}

fn token() -> String {
    TOKEN.lock().unwrap().clone()
}

fn load_or_make_token() -> anyhow::Result<()> {
    if let Some(t) = config::load_secret(Vault::Web, TOKEN_ID) {
        *TOKEN.lock().unwrap() = t;
        return Ok(());
    }
    new_token()
}

/// `n` random bytes as hex.
pub fn random_hex(n: usize) -> anyhow::Result<String> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("No random numbers: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Makes a new access token. Browsers with the old one must sign in again.
pub fn new_token() -> anyhow::Result<()> {
    let t = random_hex(32)?;
    config::store_secret(Vault::Web, TOKEN_ID, &t)?;
    *TOKEN.lock().unwrap() = t;
    epoch().send_modify(|e| *e += 1);
    Ok(())
}

/// Starts, stops or moves the server to match Settings → App → Web access.
/// A change that keeps the address only turns browsers or MCP on or off: the
/// server goes on, so the other part is not cut off.
pub async fn apply(sh: &S) {
    let _one = APPLY.lock().await;
    let w = sh.config().web;
    let fail = |e: String| *LAST_ERROR.lock().unwrap() = e;
    let want = (w.enabled || w.mcp).then(|| w.address.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, w.port)));
    let keep = matches!(&want, Some(Ok(a)) if RUNNING.lock().unwrap().as_ref().is_some_and(|r| r.addr == *a));
    if !keep {
        let old = RUNNING.lock().unwrap().take();
        if let Some(r) = old {
            let _ = r.stop.send(());
        }
    }
    // Open browser pages stop when browsers go off (or the server moves).
    if !keep || BROWSERS.load(Ordering::Relaxed) != w.enabled {
        epoch().send_modify(|e| *e += 1);
    }
    LAST_ERROR.lock().unwrap().clear();
    BROWSERS.store(false, Ordering::Relaxed);
    MCP.store(false, Ordering::Relaxed);
    let Some(want) = want else {
        return;
    };
    if w.enabled
        && let Err(e) = load_or_make_token()
    {
        return fail(format!("Could not save the access token: {e}"));
    }
    if w.mcp
        && let Err(e) = crate::mcp::load_or_make_token()
    {
        return fail(format!("Could not save the MCP token: {e}"));
    }
    let Ok(addr) = want else {
        return fail(format!("{} is not an IP address.", w.address));
    };
    BROWSERS.store(w.enabled, Ordering::Relaxed);
    MCP.store(w.mcp, Ordering::Relaxed);
    if keep {
        return;
    }
    // The old server can need a moment to free the port.
    let mut tries = 0;
    let listener = loop {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => break l,
            Err(_) if tries < 10 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            Err(e) => return fail(format!("Could not listen on {addr}: {e}")),
        }
    };
    let (stop, stopped) = oneshot::channel();
    let app = router(sh.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await;
    });
    *RUNNING.lock().unwrap() = Some(Running { addr, stop });
}

fn router(sh: S) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/login", post(login))
        .route("/api/events", get(stream))
        .route("/api/invoke/{cmd}", post(invoke))
        .route("/files/{id}", get(image))
        .route("/files/{id}/{kind}", get(file))
        .route("/mcp", post(crate::mcp::post).get(crate::mcp::no_stream).delete(crate::mcp::end_session))
        .fallback(get(asset))
        .layer(middleware::from_fn(guard))
        .with_state(sh)
}

/// Same length and same bytes, in a time that does not depend on where they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn signed_in(h: &HeaderMap) -> bool {
    let t = token();
    !t.is_empty()
        && h.get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
            .any(|v| same(v, &t))
}

/// A POST must come from a page of this server (or have no Origin, as from curl).
fn same_origin(h: &HeaderMap) -> bool {
    let Some(origin) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    !host.is_empty() && (origin == format!("http://{host}") || origin == format!("https://{host}"))
}

/// Sign-in, origin check and security headers for every request.
async fn guard(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    // Debug log of each request, except the debug page's own polling.
    let what = (crate::debug::on() && !path.starts_with("/api/invoke/debug_") && path != "/favicon.ico")
        .then(|| format!("{} {}", req.method(), req.uri().path_and_query().map_or(path.clone(), |p| p.to_string())));
    let t0 = std::time::Instant::now();
    let res = guarded(req, next, &path).await;
    if let Some(w) = what {
        let line = format!("{w} → {} in {} ms", res.status().as_u16(), crate::debug::ms(t0));
        if res.status().is_client_error() || res.status().is_server_error() {
            crate::debug::error("web", &line);
        } else {
            crate::debug::log("web", &line);
        }
    }
    res
}

/// The sign-in page and its form. The page shows the logo, so the two images need no sign-in too.
fn needs_no_sign_in(path: &str) -> bool {
    matches!(path, "/" | "/login" | "/logo.png" | "/favicon.png")
}

async fn guarded(req: Request, next: Next, path: &str) -> Response {
    let open = needs_no_sign_in(path);
    if req.method() == Method::POST && !same_origin(req.headers()) {
        return (StatusCode::FORBIDDEN, "Requests from other sites are not allowed.").into_response();
    }
    // MCP checks its own token (mcp.rs); the browser cookie does not open it.
    let mcp = path == "/mcp";
    let on = if mcp { MCP.load(Ordering::Relaxed) } else { BROWSERS.load(Ordering::Relaxed) };
    let mut res = if !on {
        let what = if mcp { "MCP is off in Prompt Factory." } else { "Web access for browsers is off in Prompt Factory." };
        (StatusCode::NOT_FOUND, what).into_response()
    } else if !mcp && !open && !signed_in(req.headers()) {
        if path.starts_with("/api/") || path.starts_with("/files/") {
            (StatusCode::UNAUTHORIZED, Json("Sign in again.")).into_response()
        } else {
            (StatusCode::SEE_OTHER, [(header::LOCATION, "/")]).into_response()
        }
    } else {
        next.run(req).await
    };
    let h = res.headers_mut();
    let set = |h: &mut HeaderMap, k: header::HeaderName, v: &'static str| {
        h.entry(k).or_insert(HeaderValue::from_static(v));
    };
    set(h, header::X_FRAME_OPTIONS, "DENY");
    set(h, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(h, header::REFERRER_POLICY, "no-referrer");
    set(h, header::CACHE_CONTROL, "no-store");
    set(
        h,
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; img-src 'self' https: data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; form-action 'self'",
    );
    res
}

fn set_cookie() -> Response {
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, "/".to_string()),
            (
                header::SET_COOKIE,
                format!("{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000", token()),
            ),
        ],
    )
        .into_response()
}

async fn index(Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if let Some(t) = q.get("token") {
        let good = token();
        if !good.is_empty() && same(t.trim(), &good) {
            // The redirect takes the token out of the address bar.
            return set_cookie();
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        return login_page("This access link is not valid any more. Copy a new one from Prompt Factory → Settings → App → Web access.");
    }
    if signed_in(&headers) {
        return asset_named("index.html");
    }
    login_page("")
}

#[derive(serde::Deserialize)]
struct Login {
    token: String,
}

async fn login(Form(f): Form<Login>) -> Response {
    let good = token();
    let t = f.token.trim();
    // A pasted access link works too.
    let t = t.rsplit_once("token=").map(|(_, t)| t).unwrap_or(t);
    if !good.is_empty() && same(t, &good) {
        return set_cookie();
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    login_page("That token is not correct.")
}

fn login_page(error: &str) -> Response {
    let error = if error.is_empty() {
        String::new()
    } else {
        format!("<p class=\"err\" role=\"alert\">{}</p>", html_escape(error))
    };
    let html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Prompt Factory</title><link rel="icon" type="image/png" href="/favicon.png"><style>
:root {{ --bg:#f6f6f7; --card:#fff; --text:#18181b; --muted:#6b6b75; --line:#e2e2e6; --accent:#3b5bdb; --err:#c92a2a; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#111113; --card:#1a1a1d; --text:#ececef; --muted:#9a9aa3; --line:#2c2c31; --accent:#7c93f5; --err:#ff8787; }} }}
* {{ box-sizing:border-box; }}
body {{ margin:0; min-height:100vh; display:grid; place-items:center; padding:16px; background:var(--bg); color:var(--text); font:14px/1.5 system-ui, sans-serif; }}
main {{ width:100%; max-width:380px; background:var(--card); border:1px solid var(--line); border-radius:12px; padding:24px; }}
.mark {{ display:block; width:40px; height:40px; background:var(--text); -webkit-mask:url(/logo.png) center / contain no-repeat; mask:url(/logo.png) center / contain no-repeat; }}
h1 {{ font-size:18px; margin:14px 0 4px; }} p {{ margin:0 0 16px; color:var(--muted); }}
label {{ display:block; font-weight:600; font-size:13px; margin-bottom:6px; }}
input {{ width:100%; padding:9px 10px; border-radius:8px; border:1px solid var(--line); background:var(--bg); color:var(--text); font:13px ui-monospace, monospace; }}
button {{ margin-top:14px; width:100%; padding:9px; border:0; border-radius:8px; background:var(--accent); color:#fff; font-weight:600; font-size:14px; cursor:pointer; }}
.err {{ color:var(--err); margin:12px 0 0; }}
</style></head><body><main>
<span class="mark" aria-hidden="true"></span>
<h1>Sign in to Prompt Factory</h1>
<p>Open the access link from Prompt Factory → Settings → App → Web access, or paste the link or its token here.</p>
<form method="post" action="/login"><label for="t">Access link or token</label>
<input id="t" name="token" type="password" autocomplete="off" autofocus required>
<button type="submit">Sign in</button></form>{error}
</main></body></html>"#
    );
    let code = if error.is_empty() { StatusCode::OK } else { StatusCode::UNAUTHORIZED };
    (code, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Counts the open event streams.
struct Client;
impl Client {
    fn new() -> Self {
        CLIENTS.fetch_add(1, Ordering::Relaxed);
        Client
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        CLIENTS.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn stream() -> impl IntoResponse {
    let rx = events().subscribe();
    let mut ep = epoch().subscribe();
    ep.mark_unchanged();
    let s = futures_util::stream::unfold((rx, ep, Client::new()), |(mut rx, mut ep, c)| async move {
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Ok(s) => {
                        let e = Event::default().event("snapshot").data(&*s);
                        return Some((Ok::<Event, Infallible>(e), (rx, ep, c)));
                    }
                    // A slow browser skips snapshots; the next one has all the state.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return None,
                },
                _ = ep.changed() => return None,
            }
        }
    });
    Sse::new(s).keep_alive(KeepAlive::default())
}

/// The body is JSON. Other types are refused: a form on another site cannot
/// send JSON without a CORS check.
pub fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"))
}

async fn invoke(State(sh): State<S>, Path(cmd): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    if !is_json(&headers) {
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, Json("Send JSON.")).into_response();
    }
    let args: serde_json::Value = if body.is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => return (StatusCode::BAD_REQUEST, Json(format!("Bad JSON: {e}"))).into_response(),
        }
    };
    match crate::web_invoke(&sh.app, &cmd, args).await {
        Ok(text) => ([(header::CONTENT_TYPE, "application/json")], text).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(e)).into_response(),
    }
}

/// An image attachment, as `jira-file://` serves it in the window.
async fn image(State(sh): State<S>, Path(id): Path<String>) -> Response {
    let r = crate::files::respond(sh.jira(), &format!("/{id}")).await;
    let (parts, body) = r.into_parts();
    Response::from_parts(parts, Body::from(body))
}

/// `/files/<id>/thumb` (an image's thumbnail) or `/files/<id>/download` (any file).
async fn file(State(sh): State<S>, Path((id, kind)): Path<(String, String)>) -> Response {
    if kind == "thumb" {
        let r = crate::files::respond(sh.jira(), &format!("/{id}/thumb")).await;
        let (parts, body) = r.into_parts();
        return Response::from_parts(parts, Body::from(body));
    }
    if kind != "download" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let copy = match sh.jira() {
        Ok(j) => crate::files::local_copy(&j, &id).await,
        Err(e) => Err(e),
    };
    let read = copy.and_then(|(path, _)| Ok((std::fs::read(&path)?, path)));
    match read {
        Ok((bytes, path)) => {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            (
                [
                    (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename*=UTF-8''{}", crate::engine::uri_component(&name)),
                    ),
                ],
                bytes,
            )
                .into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    }
}

/// The UI files with their contents, built into the binary.
macro_rules! ui_files {
    ($($name:literal),* $(,)?) => { &[$(($name, include_bytes!(concat!("../ui/", $name)))),*] };
}
const FILES: &[(&str, &[u8])] = ui_files![
    "index.html",
    "theme.js",
    "core.js",
    "icons.js",
    "helpers.js",
    "state.js",
    "shell.js",
    "motion.js",
    "board.js",
    "many.js",
    "drawer.js",
    "results.js",
    "thread.js",
    "details.js",
    "reviews.js",
    "modals.js",
    "dispatch.js",
    "newboard.js",
    "settings.js",
    "settings-connections.js",
    "settings-board.js",
    "settings-stages.js",
    "settings-actions.js",
    "settings-app.js",
    "settings-worktrees.js",
    "stats.js",
    "tasks.js",
    "adding.js",
    "setup.js",
    "autopilot.js",
    "boot.js",
    "styles.css",
    "logo.png",
    "board-logo.png",
    "avatar.png",
    "favicon.png",
    "fonts/inter-latin-wght-normal.woff2",
    "fonts/inter-latin-ext-wght-normal.woff2",
    "fonts/jetbrains-mono-latin-wght-normal.woff2",
    "fonts/jetbrains-mono-latin-ext-wght-normal.woff2",
];

fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        _ => "image/png",
    }
}

fn asset_named(name: &str) -> Response {
    match FILES.iter().find(|f| f.0 == name) {
        Some((_, bytes)) => ([(header::CONTENT_TYPE, mime(name)), (header::CACHE_CONTROL, "no-cache")], *bytes).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn asset(uri: Uri) -> Response {
    asset_named(uri.path().trim_start_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_and_cookie_checks() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "10.0.0.5:7437".parse().unwrap());
        assert!(same_origin(&h));
        h.insert(header::ORIGIN, "http://10.0.0.5:7437".parse().unwrap());
        assert!(same_origin(&h));
        h.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!same_origin(&h));

        *TOKEN.lock().unwrap() = "abc123".into();
        let mut h = HeaderMap::new();
        assert!(!signed_in(&h));
        h.insert(header::COOKIE, "x=1; handoff_web=abc12".parse().unwrap());
        assert!(!signed_in(&h));
        h.insert(header::COOKIE, "x=1; handoff_web=abc123".parse().unwrap());
        assert!(signed_in(&h));
        h.insert(header::COOKIE, "handoff_webx=abc123".parse().unwrap());
        assert!(!signed_in(&h));
        *TOKEN.lock().unwrap() = String::new();
        h.insert(header::COOKIE, "handoff_web=".parse().unwrap());
        assert!(!signed_in(&h));
    }

    #[test]
    fn a_browser_gets_each_script_of_the_page() {
        let page = include_str!("../ui/index.html");
        let on_page: Vec<&str> = page.split("<script src=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
        let served: Vec<&str> = FILES.iter().map(|f| f.0).filter(|n| n.ends_with(".js")).collect();
        assert_eq!(on_page, served);
        let mut on_disk: Vec<String> = std::fs::read_dir("ui").unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".js")).collect();
        on_disk.sort();
        let mut served = served;
        served.sort();
        assert_eq!(on_disk, served);
    }

    #[test]
    fn the_logo_is_public_and_nothing_else_is() {
        for p in ["/", "/login", "/logo.png", "/favicon.png"] {
            assert!(needs_no_sign_in(p), "{p}");
        }
        for p in ["/core.js", "/styles.css", "/api/events", "/files/1", "/logo.png/x", "/LOGO.png"] {
            assert!(!needs_no_sign_in(p), "{p}");
        }
        for f in ["logo.png", "favicon.png"] {
            let r = asset_named(f);
            assert_eq!(r.status(), StatusCode::OK);
            assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
        }
    }
}
