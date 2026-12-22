//! Links to T3 Code threads.



/// T3 Code's hosted app. Its thread links open the thread in the desktop app
/// or in a browser, so they work outside T3 Code.
const HOSTED_APP: &str = "https://app.t3.codes";

/// An openable web link to a T3 thread. Agents give `t3-thread://v2/<env>/<id>`
/// links, often as Markdown (`[title](link)`); only T3 Code's own chat can open
/// those. Turn them into T3's hosted link, the one "Copy thread" copies.
/// A web link stays as it is. Empty when there is not enough to make a link.
pub fn thread_url(link: &str, environment_id: &str, thread_id: &str) -> String {
    let link = link.trim();
    // `[title](href)` or `<href>`: take the href.
    let href = if let Some(open) = link.rfind("](") {
        link[open + 2..].trim_end_matches(')').trim_start_matches('<').trim_end_matches('>')
    } else {
        link.trim_start_matches('<').trim_end_matches('>')
    };
    if href.starts_with("https://") || href.starts_with("http://") {
        return href.to_string();
    }
    let (env, id) = if let Some(path) = href.strip_prefix("t3-thread://v2/") {
        match path.split_once('/') {
            Some((e, i)) => (e.to_string(), i.to_string()),
            None => (String::new(), String::new()),
        }
    } else if let Some(id) = href.strip_prefix("t3-thread://v1/") {
        (environment_id.to_string(), id.to_string())
    } else {
        (environment_id.to_string(), thread_id.to_string())
    };
    if env.is_empty() || id.is_empty() {
        return String::new();
    }
    let seg = |s: &str| uri_component(&percent_decode(s));
    format!("{HOSTED_APP}/threads/{}/{}", seg(&env), seg(&id))
}

/// The T3 Code desktop link for a hosted thread link: `t3code://threads/<env>/<id>`.
/// The system gives this scheme to the T3 Code app, so the thread opens there,
/// not in a browser. None for any other link.
pub fn thread_app_link(url: &str) -> Option<String> {
    let rest = url.strip_prefix(HOSTED_APP)?.strip_prefix("/threads/")?;
    let (env, id) = rest.trim_end_matches('/').split_once('/')?;
    let ok = |s: &str| !s.is_empty() && !s.contains(['/', '?', '#']);
    (ok(env) && ok(id)).then(|| format!("t3code://threads/{env}/{id}"))
}

/// JavaScript's `encodeURIComponent`, which T3 uses for link segments.
pub fn uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(super) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}
