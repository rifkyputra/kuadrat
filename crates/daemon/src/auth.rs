//! Daemon authentication: one API token, presented as a bearer header or a
//! browser cookie, plus the Host and origin checks that keep DNS rebinding and
//! cross-origin form posts out.
//!
//! The token is 32 random bytes, hex-encoded, in `Paths.token_path` (mode
//! 0600). Equality goes through `HMAC(k, a) == HMAC(k, b)` with a per-process
//! random key — the same pattern as `hooks.rs` — so comparison does not
//! short-circuit on attacker-controlled input.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use anyhow::{bail, Context, Result};
use axum::extract::{Request, State};
use axum::http::uri::Authority;
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::pages::wants_html;
use crate::state::AppState;

type HmacSha256 = Hmac<Sha256>;

/// Shortest token file the daemon will accept.
const MIN_TOKEN_LEN: usize = 32;

/// Name of the browser session cookie. It holds the token itself.
pub const SESSION_COOKIE: &str = "kuadrat_session";

/// The daemon's API token. `Debug` never prints it.
pub struct ApiToken {
    token: String,
    /// Per-process HMAC key for constant-time comparison.
    key: [u8; 32],
}

impl std::fmt::Debug for ApiToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiToken(<redacted>)")
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .context("reading /dev/urandom")?;
    Ok(buf)
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

impl ApiToken {
    /// Read the token at `path`, or create it (32 random bytes, hex, mode 0600)
    /// if it does not exist. A file shorter than 32 characters is refused.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => return Self::from_file_contents(path, &text),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        }

        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let token = to_hex(&random_bytes::<32>()?);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Ok(mut file) => {
                file.write_all(token.as_bytes())
                    .and_then(|()| file.write_all(b"\n"))
                    .with_context(|| format!("writing {}", path.display()))?;
                Self::new(token)
            }
            // Another starter won the race: use theirs.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?;
                Self::from_file_contents(path, &text)
            }
            Err(e) => Err(e).with_context(|| format!("creating {}", path.display())),
        }
    }

    fn from_file_contents(path: &Path, text: &str) -> Result<Self> {
        let token = text.trim();
        if token.len() < MIN_TOKEN_LEN {
            bail!(
                "API token in {} is shorter than {MIN_TOKEN_LEN} characters; \
                 delete it and restart to generate a new one",
                path.display()
            );
        }
        Self::new(token.to_string())
    }

    fn new(token: String) -> Result<Self> {
        Ok(Self {
            token,
            key: random_bytes::<32>()?,
        })
    }

    /// A fixed token for tests.
    #[cfg(test)]
    pub fn for_tests(token: &str) -> Self {
        Self::new(token.to_string()).expect("urandom")
    }

    fn mac(&self, data: &[u8]) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("HMAC accepts any key length");
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    }

    /// Constant-time equality with the token.
    pub fn matches(&self, candidate: &str) -> bool {
        self.mac(candidate.as_bytes()) == self.mac(self.token.as_bytes())
    }
}

/// DNS-rebinding guard: `Host` must be a loopback IP literal or `localhost`,
/// on any port (an SSH tunnel often remaps it).
pub fn host_allowed(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let Ok(authority) = host.parse::<Authority>() else {
        return false;
    };
    let name = authority.host();
    if name.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let literal = name.trim_start_matches('[').trim_end_matches(']');
    literal
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// How a request presented the token, if it did.
#[derive(Debug, PartialEq, Eq)]
pub enum Credential {
    Bearer(String),
    Cookie(String),
    None,
}

/// The credential on a request. A bearer header wins over a cookie.
pub fn credential(headers: &HeaderMap) -> Credential {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    if let Some(token) = bearer {
        return Credential::Bearer(token.to_string());
    }
    match session_cookie(headers) {
        Some(token) => Credential::Cookie(token),
        None => Credential::None,
    }
}

fn session_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value.to_string())
}

/// CSRF check for cookie-authenticated non-safe requests and the login POST.
///
/// `Sec-Fetch-Site`, when present, must be `same-origin`; otherwise `Origin`,
/// when present, must name the same `host:port` as `Host`; with neither, no.
/// `SameSite` alone is not enough: cookies ignore ports, so another app on
/// `localhost:<any>` is same-site.
pub fn same_origin(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return site.as_bytes() == b"same-origin";
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(origin) = origin.parse::<Uri>() else {
        return false;
    };
    match origin.authority() {
        Some(authority) => authority.as_str().eq_ignore_ascii_case(host),
        None => false,
    }
}

/// The guard on every non-exempt route: Host → credential → token match →
/// (cookie + non-safe method) same-origin → handler. A failure says nothing
/// about which check failed.
pub async fn require(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    if !host_allowed(headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (token, by_cookie) = match credential(headers) {
        Credential::Bearer(t) => (t, false),
        Credential::Cookie(t) => (t, true),
        Credential::None => return unauthorized(headers),
    };
    if !st.api_token.matches(&token) {
        return unauthorized(headers);
    }
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if by_cookie && !safe && !same_origin(headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

/// A browser goes to the sign-in page; anything else gets a bare 401.
fn unauthorized(headers: &HeaderMap) -> Response {
    if wants_html(headers) {
        Redirect::to("/login").into_response()
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "unauthorized" })),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        map
    }

    #[test]
    fn host_allowlist_is_loopback_on_any_port() {
        for (host, ok) in [
            ("127.0.0.1:7457", true),
            ("127.0.0.53:9999", true),
            ("[::1]:7457", true),
            ("localhost:8080", true),
            ("localhost", true),
            ("evil.example:7457", false),
            ("127.0.0.1.evil.example", false),
            ("10.0.0.1:7457", false),
        ] {
            assert_eq!(host_allowed(&headers(&[("host", host)])), ok, "{host}");
        }
        assert!(!host_allowed(&HeaderMap::new()), "missing Host");
    }

    #[test]
    fn credential_prefers_bearer_over_cookie() {
        assert_eq!(
            credential(&headers(&[("authorization", "Bearer abc")])),
            Credential::Bearer("abc".into())
        );
        assert_eq!(
            credential(&headers(&[("cookie", "theme=dark; kuadrat_session=xyz")])),
            Credential::Cookie("xyz".into())
        );
        assert_eq!(
            credential(&headers(&[
                ("cookie", "kuadrat_session=xyz"),
                ("authorization", "Bearer abc"),
            ])),
            Credential::Bearer("abc".into())
        );
        assert_eq!(
            credential(&headers(&[("cookie", "other=1")])),
            Credential::None
        );
        assert_eq!(credential(&HeaderMap::new()), Credential::None);
    }

    #[test]
    fn same_origin_by_sec_fetch_site() {
        for (site, ok) in [
            ("same-origin", true),
            ("same-site", false),
            ("cross-site", false),
            ("none", false),
        ] {
            let h = headers(&[
                ("host", "127.0.0.1:7457"),
                ("origin", "http://127.0.0.1:7457"),
                ("sec-fetch-site", site),
            ]);
            assert_eq!(same_origin(&h), ok, "{site}");
        }
    }

    #[test]
    fn same_origin_by_origin_when_sec_fetch_site_is_absent() {
        let with =
            |origin: &str| same_origin(&headers(&[("host", "localhost:7457"), ("origin", origin)]));
        assert!(with("http://localhost:7457"));
        assert!(!with("http://localhost:3000"), "another app on localhost");
        assert!(!with("null"));
        assert!(!with("http://evil.example"));
        assert!(!same_origin(&headers(&[("host", "localhost:7457")])));
    }

    #[test]
    fn creates_a_64_hex_token_with_mode_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib/kuadrat/api-token");
        let token = ApiToken::load_or_create(&path).expect("create");
        let on_disk = std::fs::read_to_string(&path).unwrap();
        let on_disk = on_disk.trim();
        assert_eq!(on_disk.len(), 64);
        assert!(on_disk.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(token.matches(on_disk));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn a_second_call_returns_the_same_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("api-token");
        let first = ApiToken::load_or_create(&path).unwrap();
        let second = ApiToken::load_or_create(&path).unwrap();
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(first.matches(on_disk.trim()));
        assert!(second.matches(on_disk.trim()));
    }

    #[test]
    fn a_short_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("api-token");
        std::fs::write(&path, "short\n").unwrap();
        let err = ApiToken::load_or_create(&path).expect_err("too short");
        assert!(!err.to_string().contains("short\n"));
    }

    #[test]
    fn matches_only_the_exact_token() {
        let token = ApiToken::for_tests("0123456789abcdef0123456789abcdef");
        assert!(token.matches("0123456789abcdef0123456789abcdef"));
        assert!(!token.matches("0123456789abcdef0123456789abcde"));
        assert!(!token.matches("0123456789abcdef0123456789abcdef0"));
        assert!(!token.matches(""));
        assert!(!token.matches("0123456789ABCDEF0123456789ABCDEF"));
    }

    #[test]
    fn debug_never_contains_the_token() {
        let token = ApiToken::for_tests("0123456789abcdef0123456789abcdef");
        let shown = format!("{token:?}");
        assert_eq!(shown, "ApiToken(<redacted>)");
        assert!(!shown.contains("0123456789abcdef"));
    }
}

/// The guard, exercised through the real router.
#[cfg(test)]
mod router_tests {
    use crate::api::tests::{
        body_text, harness_parts, harness_with_journal, harness_with_spec, register, TEST_TOKEN,
    };
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn request(method: &str, path: &str, headers: &[(&str, String)]) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            builder = builder.header(*name, value);
        }
        builder.body(Body::empty()).expect("request")
    }

    fn host() -> (&'static str, String) {
        ("host", "127.0.0.1:7457".into())
    }

    fn bearer(token: &str) -> (&'static str, String) {
        ("authorization", format!("Bearer {token}"))
    }

    fn session() -> (&'static str, String) {
        ("cookie", format!("kuadrat_session={TEST_TOKEN}"))
    }

    #[tokio::test]
    async fn no_credential_on_json_is_a_bare_401() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(request("GET", "/api/apps", &[host()]))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_text(res).await, r#"{"error":"unauthorized"}"#);
    }

    #[tokio::test]
    async fn no_credential_from_a_browser_redirects_to_login() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(request(
                "GET",
                "/",
                &[host(), ("accept", "text/html,application/xhtml+xml".into())],
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers().get("location").and_then(|v| v.to_str().ok()),
            Some("/login")
        );
    }

    #[tokio::test]
    async fn a_wrong_bearer_is_a_401_that_does_not_echo_it() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(request(
                "GET",
                "/api/apps",
                &[host(), bearer("wrong-token-wrong-token-wrong-token")],
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert!(!body_text(res).await.contains("wrong-token"));
    }

    #[tokio::test]
    async fn a_bearer_post_is_accepted_even_with_a_cross_site_origin() {
        let (app, store, _hub, _d) = harness_with_spec();
        let res = app
            .oneshot(request(
                "POST",
                "/api/apps/web/deploy",
                &[
                    host(),
                    bearer(TEST_TOKEN),
                    ("origin", "http://evil.example".into()),
                    ("sec-fetch-site", "cross-site".into()),
                ],
            ))
            .await
            .expect("send");
        assert!(res.status().is_success(), "{}", res.status());
        assert_eq!(store.recent_deploys("web", 10).expect("read").len(), 1);
    }

    #[tokio::test]
    async fn a_cross_site_cookie_post_is_refused_and_deploys_nothing() {
        let (app, store, _hub, _d) = harness_with_spec();
        let res = app
            .oneshot(request(
                "POST",
                "/api/apps/web/deploy",
                &[
                    host(),
                    session(),
                    ("sec-fetch-site", "cross-site".into()),
                    ("origin", "http://evil.example".into()),
                ],
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(store.recent_deploys("web", 10).expect("read").is_empty());
    }

    #[tokio::test]
    async fn a_same_origin_cookie_post_is_accepted() {
        let (app, store, _hub, _d) = harness_with_spec();
        let res = app
            .oneshot(request(
                "POST",
                "/api/apps/web/deploy",
                &[
                    host(),
                    session(),
                    ("sec-fetch-site", "same-origin".into()),
                    ("accept", "text/html".into()),
                ],
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(store.recent_deploys("web", 10).expect("read").len(), 1);
    }

    #[tokio::test]
    async fn a_foreign_host_is_refused_even_with_a_valid_bearer() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(request(
                "GET",
                "/api/apps",
                &[("host", "evil.example".into()), bearer(TEST_TOKEN)],
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(body_text(res).await.is_empty());
    }

    #[tokio::test]
    async fn assets_need_no_credential() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(request("GET", "/assets/htmx.min.js", &[]))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::OK);
    }

    /// `EventSource` cannot set headers, so the cookie is its only way in.
    #[tokio::test]
    async fn a_cookie_get_opens_the_log_stream() {
        let (app, store, _hub, _d) = harness_with_journal(vec!["one".into()]);
        register(&store, "web");
        let res = app
            .oneshot(request(
                "GET",
                "/api/apps/web/logs/stream",
                &[host(), session(), ("accept", "text/event-stream".into())],
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::OK);
    }
}
