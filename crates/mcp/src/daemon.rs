//! The seam to the kuadrat daemon: loopback HTTP through `curl`, behind a
//! trait so every test above this line drives a fake instead of a socket.
//!
//! This crate deliberately does not link `kuadrat-core`, so it cannot use
//! `core`'s `Executor` seam — the test seam here is one level up (the whole
//! daemon), which is what the design asks for. The curl mechanics mirror
//! `crates/cli/src/daemon_client.rs` deliberately, including its
//! unreachable/refused taxonomy and its proxy-bypass reasoning: `--noproxy '*'`
//! is what stops a proxy from answering in the daemon's place. `split_status`
//! and the error-field parse are lifted from that module rather than shared
//! with it — a crate for two ten-line functions would be a third thing to keep
//! in sync.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;

use tokio::io::AsyncWriteExt;

/// The two verbs the six tools need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
}

/// What asking the daemon produced. The unreachable/refused distinction is
/// load-bearing: `Unreachable` means nothing was listening; `Refused` is the
/// daemon's own answer and carries its message.
#[derive(Debug, Clone)]
pub enum Answer {
    Ok {
        body: String,
    },
    Refused {
        status: Option<u16>,
        message: String,
    },
    Unreachable,
}

#[async_trait::async_trait]
pub trait Daemon: Send + Sync {
    async fn request(&self, method: Method, path_and_query: &str) -> Answer;
}

/// curl's exit status for "failed to connect to host" (`man curl` EXIT
/// CODES) — the one exit read as *unreachable*.
const CURL_COULD_NOT_CONNECT: i32 = 7;

/// The daemon over loopback, one `curl` per request, authenticated with the
/// API token sent as `-H @-` on curl's stdin — never on argv.
pub struct CurlDaemon {
    listen: SocketAddr,
    token_path: PathBuf,
    token: Option<String>,
}

impl std::fmt::Debug for CurlDaemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CurlDaemon")
            .field("listen", &self.listen)
            .field("token_path", &self.token_path)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl CurlDaemon {
    /// `KUADRAT_TOKEN_FILE` if set, else `default_token_path` (the caller's
    /// `Paths.token_path` — this crate does not link `core`). An unreadable
    /// file is reported by [`probe`] at startup, not here.
    pub fn new(listen: SocketAddr, default_token_path: &Path) -> Self {
        let token_path = std::env::var_os("KUADRAT_TOKEN_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_token_path.to_path_buf());
        let token = std::fs::read_to_string(&token_path)
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        Self {
            listen,
            token_path,
            token,
        }
    }

    async fn run_curl(&self, method: Method, url: &str) -> std::io::Result<std::process::Output> {
        let mut child = tokio::process::Command::new("curl")
            .args(curl_args(method, url, self.token.is_some()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        if let Some(token) = &self.token {
            stdin
                .write_all(format!("Authorization: Bearer {token}\n").as_bytes())
                .await?;
        }
        drop(stdin);
        child.wait_with_output().await
    }
}

/// What a 401 means to the operator: the file it came from (never the token)
/// and the two ways to fix it.
fn unauthorized_message(token_path: &Path, had_token: bool) -> String {
    if had_token {
        format!(
            "the daemon did not accept the API token at {} (stale after a rotation?); \
             run as root or set KUADRAT_TOKEN_FILE",
            token_path.display()
        )
    } else {
        format!(
            "cannot read API token at {}; run as root or set KUADRAT_TOKEN_FILE",
            token_path.display()
        )
    }
}

#[async_trait::async_trait]
impl Daemon for CurlDaemon {
    async fn request(&self, method: Method, path_and_query: &str) -> Answer {
        let url = format!("http://{}{}", self.listen, path_and_query);
        let out = match self.run_curl(method, &url).await {
            Ok(out) => out,
            // Could not even spawn curl: no response was received either way.
            Err(_) => return Answer::Unreachable,
        };

        let status = out.status.code().unwrap_or(-1);
        if status == CURL_COULD_NOT_CONNECT {
            return Answer::Unreachable;
        }

        let stdout = String::from_utf8_lossy(&out.stdout);
        let (body, http_status) = split_status(&stdout);
        if status == 0 {
            Answer::Ok {
                body: body.to_string(),
            }
        } else if http_status == Some(401) {
            Answer::Refused {
                status: http_status,
                message: unauthorized_message(&self.token_path, self.token.is_some()),
            }
        } else {
            let message = error_message(body).unwrap_or_else(|| body.trim().to_string());
            Answer::Refused {
                status: http_status,
                message,
            }
        }
    }
}

/// The exact flags, pure so the proxy-bypass invariant is testable without
/// running curl. `--fail-with-body` keeps the body on a 4xx/5xx and
/// `-w '\n%{http_code}'` appends the real status after it. `-H @-` (when
/// there is a token) makes curl read the `Authorization` line from stdin.
pub fn curl_args(method: Method, url: &str, token_on_stdin: bool) -> Vec<String> {
    let mut args = vec!["-sS".to_string()];
    if let Method::Post = method {
        args.push("-X".into());
        args.push("POST".into());
    }
    args.extend([
        "-H".into(),
        "Accept: application/json".into(),
        "--fail-with-body".into(),
        "--noproxy".into(),
        "*".into(),
        "-w".into(),
        "\n%{http_code}".into(),
    ]);
    if token_on_stdin {
        args.push("-H".into());
        args.push("@-".into());
    }
    args.push(url.to_string());
    args
}

/// Split curl's `-w '\n%{http_code}'` output into body and status, when the
/// trailing line really is one.
fn split_status(stdout: &str) -> (&str, Option<u16>) {
    match stdout.rsplit_once('\n') {
        Some((body, code)) if code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()) => {
            (body, code.parse().ok())
        }
        _ => (stdout, None),
    }
}

/// The daemon's `{"error": "..."}` body, when it is one.
fn error_message(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()?
        .get("error")?
        .as_str()
        .map(|s| s.to_string())
}

/// The startup gate: one path, always. A daemon that answers — even with a
/// refusal — is a daemon; only silence is fatal, and the message names the
/// one command that fixes it. The probe is authenticated like every other
/// call, so a 401 (a missing or stale token) is also fatal here — reported
/// once at startup rather than as an error on every tool call.
pub async fn probe(daemon: &dyn Daemon) -> anyhow::Result<()> {
    match daemon.request(Method::Get, "/api/apps").await {
        Answer::Unreachable => {
            anyhow::bail!("no kuadrat daemon is listening — start one with `kuadrat serve`")
        }
        Answer::Refused {
            status: Some(401),
            message,
        } => anyhow::bail!("{message}"),
        _ => Ok(()),
    }
}

/// Percent-encode one path segment: everything but RFC 3986's unreserved
/// marks, matching the daemon's own `path_segment`.
pub fn path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A scripted daemon for tests, in `core`'s `FakeExecutor` style: expectations
/// per (method, path), consumed in order; every call recorded. An unscripted
/// path is a `Refused` naming itself, so a failing test names the missing
/// expectation.
pub struct FakeDaemon {
    scripted: Mutex<HashMap<(Method, String), VecDeque<Answer>>>,
    calls: Mutex<Vec<(Method, String)>>,
}

impl FakeDaemon {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            scripted: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn expect(&self, method: Method, path: &str, answer: Answer) {
        self.scripted
            .lock()
            .expect("lock")
            .entry((method, path.to_string()))
            .or_default()
            .push_back(answer);
    }

    pub fn calls(&self) -> Vec<(Method, String)> {
        self.calls.lock().expect("lock").clone()
    }
}

#[async_trait::async_trait]
impl Daemon for FakeDaemon {
    async fn request(&self, method: Method, path_and_query: &str) -> Answer {
        self.calls
            .lock()
            .expect("lock")
            .push((method, path_and_query.to_string()));
        self.scripted
            .lock()
            .expect("lock")
            .get_mut(&(method, path_and_query.to_string()))
            .and_then(VecDeque::pop_front)
            .unwrap_or_else(|| Answer::Refused {
                status: None,
                message: format!("unscripted: {method:?} {path_and_query}"),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// curl exit 7 is "failed to connect": the one and only Unreachable.
    /// Everything else completed an HTTP exchange and is the daemon's answer.
    /// (Same taxonomy as crates/cli/src/daemon_client.rs, same reason.)
    #[test]
    fn curl_args_carry_the_proxy_bypass_and_the_status_trailer() {
        let args = curl_args(
            Method::Post,
            "http://127.0.0.1:7457/api/apps/web/deploy",
            true,
        );
        assert!(
            args.windows(2).any(|w| w[0] == "--noproxy" && w[1] == "*"),
            "{args:?}"
        );
        assert!(args.contains(&"--fail-with-body".to_string()), "{args:?}");
        assert!(
            args.windows(2)
                .any(|w| w[0] == "-w" && w[1] == "\n%{http_code}"),
            "{args:?}"
        );
        assert!(
            args.windows(2).any(|w| w[0] == "-X" && w[1] == "POST"),
            "{args:?}"
        );
    }

    #[test]
    fn split_status_reads_the_appended_code_and_leaves_the_body() {
        let (body, status) = split_status("{\"error\":\"no app web\"}\n404");
        assert_eq!(body, "{\"error\":\"no app web\"}");
        assert_eq!(status, Some(404));
    }

    /// The startup rule: no daemon → an error naming `kuadrat serve`, so an
    /// operator reading the exit message knows the one command to run.
    #[tokio::test]
    async fn probe_with_no_daemon_names_kuadrat_serve() {
        let fake = FakeDaemon::new();
        fake.expect(Method::Get, "/api/apps", Answer::Unreachable);
        let err = probe(&fake).await.unwrap_err();
        assert!(err.to_string().contains("kuadrat serve"), "{err}");
    }

    /// A refusal is an answering daemon: the probe succeeds. (A daemon with a
    /// broken store still serialises deploys; refusing to start the MCP
    /// surface over it would help nobody.)
    #[tokio::test]
    async fn probe_accepts_any_daemon_that_answers() {
        let fake = FakeDaemon::new();
        fake.expect(
            Method::Get,
            "/api/apps",
            Answer::Refused {
                status: Some(500),
                message: "broken".into(),
            },
        );
        probe(&fake).await.expect("an answering daemon is a daemon");
    }

    /// The token reaches curl on stdin only: `curl_args` never takes it, and
    /// the `Debug` form a log line would print redacts it.
    #[test]
    fn the_token_is_never_on_curl_argv() {
        let path = std::env::temp_dir().join(format!("kuadrat-mcp-token-{}", std::process::id()));
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        std::fs::write(&path, format!("{token}\n")).expect("write");
        let daemon = CurlDaemon::new("127.0.0.1:7457".parse().unwrap(), &path);
        assert_eq!(daemon.token.as_deref(), Some(token));
        let args = curl_args(Method::Get, "http://127.0.0.1:7457/api/apps", true);
        assert!(args.iter().all(|a| !a.contains(token)), "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "-H" && w[1] == "@-"));
        assert!(!format!("{daemon:?}").contains(token));
        let bare = curl_args(Method::Get, "http://127.0.0.1:7457/api/apps", false);
        assert!(!bare.iter().any(|a| a == "@-"), "{bare:?}");
        std::fs::remove_file(&path).expect("cleanup");
    }

    /// A missing token is reported once, at startup, naming the file.
    #[tokio::test]
    async fn probe_fails_once_at_startup_when_the_token_is_unreadable() {
        let fake = FakeDaemon::new();
        fake.expect(
            Method::Get,
            "/api/apps",
            Answer::Refused {
                status: Some(401),
                message: unauthorized_message(Path::new("/var/lib/kuadrat/api-token"), false),
            },
        );
        let err = probe(&fake).await.unwrap_err().to_string();
        assert!(
            err.contains("cannot read API token at /var/lib/kuadrat/api-token"),
            "{err}"
        );
        assert!(err.contains("KUADRAT_TOKEN_FILE"), "{err}");
    }
}
