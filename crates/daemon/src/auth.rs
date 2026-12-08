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
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Shortest token file the daemon will accept.
const MIN_TOKEN_LEN: usize = 32;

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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
