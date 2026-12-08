# kuadrat P1 · Daemon Authentication and CSRF Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Loopback stops being the only thing guarding the daemon. Every non-hook route requires
a credential, browser POSTs from another origin are refused, and a DNS-rebinding page can't read
or write through the daemon.

**Architecture:** `daemon`-centred. There's one API token file, which the daemon creates on first
start and which clients read. One axum middleware (`crates/daemon/src/auth.rs`) checks the Host
header, authenticates the request, and, for browser POSTs authenticated by cookie, checks
Origin/`Sec-Fetch-Site`. The CLI and MCP clients send the token through curl **stdin**, never on
argv. `core` only gains a path.

**Tech Stack:** Rust 2021, axum 0.7 middleware (`from_fn_with_state`), maud, curl. **No new
dependencies.** Randomness comes from `/dev/urandom`, and constant-time comparison reuses
`hooks.rs`'s HMAC-both-sides pattern.

**Source:** [`docs/known-gaps.md`](../known-gaps.md) → *From H6 — the form routes have no CSRF
defence* and *From phase 5 — the MCP surface trusts loopback exactly as far as the daemon does*.
Both entries require auth and CSRF to land **in the same change**. This plan is that change.

## Why now

Loopback-only means a remote attacker needs a foothold on the operator. It doesn't stop:

- **Cross-origin form POSTs.** Any page open in the operator's browser can submit to
  `127.0.0.1:7457/api/apps/:name/deploy` or `/apps`.
- **DNS rebinding.** A page on `evil.example` rebinds its name to `127.0.0.1`. It's then
  same-origin with itself and can *read* responses too, including `/api/apps/:name/logs`, which
  may contain secrets (known-gaps, *journald content is not sanitised*).
- **Any local process or user.** On a shared host, every UID can reach 127.0.0.1, and the daemon
  writes systemd units as root.

## Decisions

1. **Stay loopback-only.** `Config::validate`'s refusal doesn't change. Serving on a non-loopback
   address would also need TLS and is out of scope. This plan hardens the address the daemon
   already binds.
2. **One bearer token, no user accounts.** The daemon has one operator role. The token is 32
   bytes from `/dev/urandom`, hex-encoded (64 characters). The daemon creates it on first start
   at `Paths.token_path` (next to the SQLite DB: `/var/lib/kuadrat/api-token`, or
   `<root>/…` under `--root`) with `create_new` + mode `0600`. A second start reuses it.
   **Rotation:** `sudo rm` the file and `systemctl restart kuadrat`. No new CLI command.
3. **Two ways to present it:**
   - `Authorization: Bearer <token>` for the CLI, MCP, scripts, and anything using curl.
   - Cookie `kuadrat_session=<token>; HttpOnly; SameSite=Strict; Path=/` for the browser. The
     cookie holds the token itself, so there's no session table. Rotating the token logs every
     browser out, which is acceptable. There's no `Secure` flag because the transport is plain
     HTTP over loopback or an SSH tunnel.
4. **Browser login: paste the token into a form.** `GET /login` shows a single password field.
   `POST /login` checks it and sets the cookie. `POST /logout` clears it. The operator gets the
   token with `sudo cat /var/lib/kuadrat/api-token`. It's never put in a URL, so it doesn't end up
   in browser history or referrer headers.
5. **CSRF: check the origin, not just SameSite.** Cookies ignore ports, so any other app on
   `localhost:<any>` counts as *same-site*, and `SameSite=Strict` still sends the cookie. So for a
   **cookie-authenticated** request with a non-safe method (anything but GET/HEAD/OPTIONS), and
   for `POST /login`:
   - `Sec-Fetch-Site` present → it must be `same-origin`;
   - otherwise `Origin` present → its `host:port` must equal the request's `Host`;
   - neither present → 403.

   **Bearer-authenticated requests skip this check.** A browser can't attach `Authorization` to a
   cross-origin request without a CORS preflight, and the daemon never answers one.
6. **Host allowlist (DNS rebinding).** On every non-hook route, `Host` must be a loopback IP
   literal (`127.0.0.0/8`, `[::1]`) or `localhost`, **on any port**, because an SSH tunnel often
   remaps the port. Anything else gets **403** with no body details.
7. **What's exempt:**
   - `/hooks/*`: they arrive through the operator's Caddy with a public `Host` and are already
     authenticated by the forge's HMAC or token.
   - `/assets/*`: static, vendored, and public.
   - `GET /login`, `POST /login`, `POST /logout`.

   Everything else requires the credential, **including GETs**, because logs and specs can carry
   secrets and rebinding can read GET responses.
8. **Unauthenticated responses depend on the client.** A request that `Accept`s `text/html`
   gets a 303 to `/login`. Everything else gets `401 {"error":"unauthorized"}` with no hint about
   what was wrong.
9. **Client token lookup.** `KUADRAT_TOKEN_FILE` if set, else `Paths.token_path`. The token
   travels as `curl -H @-` with the header line on stdin (the CLI uses
   `Executor::run_with_stdin`; MCP uses `Stdio::piped()`). If the file can't be read, the request
   goes out without a token and the daemon's 401 comes back as a **refusal**: the CLI never falls
   back to a local deploy while a daemon is answering. The refusal message names the file and
   says to run as root or set `KUADRAT_TOKEN_FILE`.

## Global Constraints

- **`core` stays socketless and filesystem-free** (ADR-0002). `core` gets `Paths.token_path`
  only. Reading and creating the file happens in `daemon` (the server) and `cli`/`mcp` (clients).
- **No new crates.** Token bytes come from `/dev/urandom`; hex encoding is written by hand;
  comparison uses the `HMAC(k,a) == HMAC(k,b)` pattern from `hooks.rs`; cookies are parsed by
  splitting the `Cookie` header.
- **The token is never on argv, in a log line, in an error body, or in a URL.** Tests assert this
  for the CLI and MCP curl invocations.
- **No adblock-bait words in DOM ids or classes** (workspace rule): the login form uses
  `id="signin"`, never anything containing `cookie`, `consent`, `banner`, or `popup`.
- **`make check` must pass.** Prefix cargo with `PATH=$HOME/.cargo/bin:$PATH`.
- **Baselines, measured 2026-09-22 at `2d921d4`:** cli **30**, core **217**, daemon **109**,
  mcp **22**.
- Commit after every task with a Conventional Commit subject.

## File Structure

| File | Responsibility |
|---|---|
| `crates/core/src/workloads/paths.rs` | *Modify.* `token_path`, default and rooted |
| `crates/daemon/src/auth.rs` | *Create.* Token load/create, credential extraction, host + CSRF checks, the middleware |
| `crates/daemon/src/state.rs` | *Modify.* `AppState.api_token` |
| `crates/daemon/src/lib.rs` | *Modify.* Load the token before bind |
| `crates/daemon/src/api.rs` | *Modify.* Split the router into exempt and guarded routes; test harness sends credentials |
| `crates/daemon/src/pages.rs` | *Modify.* Login page, logout button in the shell |
| `crates/cli/src/daemon_client.rs` | *Modify.* Send the token via stdin |
| `crates/mcp/src/daemon.rs` | *Modify.* Same |
| `scripts/serve-acceptance.sh` | *Modify.* Authenticate; add the negative checks |
| `README.md`, `packaging/kuadrat.service` | *Modify.* How to log in and rotate the token |
| `docs/known-gaps.md` | *Modify.* Close the CSRF and MCP-loopback entries |

---

## Task 1 — `Paths.token_path`

- [x] Add `token_path: PathBuf` to `Paths`. Default: `/var/lib/kuadrat/api-token`, the same
  directory as `db_path`. Rooted: `<root>/…`, following `db_path`'s pattern.
- [x] Test it next to the existing `Paths` tests.
- [x] Commit: `feat(core): add the API token path`.

## Task 2 — Token storage and comparison (`auth.rs`, pure parts)

- [x] `pub struct ApiToken(String)` with a manual `Debug` that prints `ApiToken(<redacted>)`.
- [x] `ApiToken::load_or_create(path) -> Result<ApiToken>`: read it if it exists and trim it.
  Refuse to start if it's shorter than 32 characters. Otherwise read 32 bytes from
  `/dev/urandom`, hex-encode them, and write with `OpenOptions::create_new(true).mode(0o600)`.
  If `create_new` hits `AlreadyExists` because another starter won the race, read that file
  instead.
- [x] `ApiToken::matches(&self, candidate: &str) -> bool` compares HMAC-both-sides with a
  per-process random key, as `hooks.rs` does.
- [x] Tests (tempdir):
  - creates a 64-hex-character token with mode 0600;
  - the second call returns the same token;
  - a short file is refused;
  - `matches` is true only for the exact token;
  - `Debug` never contains the token.
- [x] Commit: `feat(daemon): API token creation and constant-time match`.

## Task 3 — Request checks (`auth.rs`, pure functions)

- [x] `fn host_allowed(headers) -> bool`, per decision 6. Parse the `Host` header with
  `http::uri::Authority`. Test table: `127.0.0.1:7457` ✓, `127.0.0.53:9999` ✓, `[::1]:7457` ✓,
  `localhost:8080` ✓, `evil.example:7457` ✗, `127.0.0.1.evil.example` ✗, missing ✗.
- [x] `enum Credential { Bearer(String), Cookie(String), None }` and
  `fn credential(headers) -> Credential`. Bearer wins if both are present.
- [x] `fn same_origin(headers) -> bool`, per decision 5. Test table: `Sec-Fetch-Site`
  `same-origin` ✓, `same-site` ✗, `cross-site` ✗, `none` ✗; with no `Sec-Fetch-Site`, `Origin`
  equal to `Host` ✓, a different port ✗ (the `localhost:3000` case), `null` ✗; neither header ✗.
- [x] Commit: `feat(daemon): host allowlist, credential extraction and origin checks`.

## Task 4 — Middleware and router split

- [x] `AppState` gains `api_token: Arc<ApiToken>`. `lib::serve` loads it right after
  `config.validate()`, before `reconcile`, so a bad token file stops startup before anything
  else runs.
- [x] `auth::require(State, Request, Next)`, in this order: host check → credential → token
  match → (cookie credential and non-safe method) same-origin check → `next`. Failures return
  403, 401, or 303 per decision 8. Nothing that reveals which check failed.
- [x] `api::router` becomes two routers merged: `open` (`/hooks/*`, `/assets/*`, `/login`,
  `/logout`) and `guarded` (everything else, wrapped in
  `.route_layer(from_fn_with_state(state.clone(), auth::require))`).
- [x] Test harness: pin a known token in the harness `AppState`. Add `authed(req)`, which adds
  the bearer header, and switch existing tests to it. That's mechanical: count the tests before
  and after and confirm the numbers match.
- [x] New router tests:
  - no credential + JSON → 401;
  - no credential + `Accept: text/html` → 303 `/login`;
  - a wrong bearer → 401;
  - bearer POST deploy → accepted, even with a cross-site `Origin` (decision 5 exemption);
  - cookie POST with `Sec-Fetch-Site: cross-site` → 403, and no deploy row was created;
  - cookie POST with `Sec-Fetch-Site: same-origin` → accepted;
  - `Host: evil.example` with a valid bearer → 403;
  - `/hooks/github/:app` with a public `Host` and a valid signature → still works, no token;
  - `/assets/htmx.min.js` without a credential → 200;
  - a cookie GET on the SSE stream route → 200 (browsers can't set headers on `EventSource`, so
    the cookie is the only way in).
- [x] Commit: `feat(daemon): require a credential on every non-hook route`.

## Task 5 — Login and logout pages

- [x] `GET /login`: a maud page in the existing shell with `form id="signin" method="post"`, one
  `input type="password" name="token"` with `autocomplete="current-password"`, and one submit
  button.
- [x] `POST /login`: run the same-origin check first (login CSRF), then `matches`. On success,
  `Set-Cookie` per decision 3 and a 303 to `/`. On failure, re-render with a generic "token not
  accepted".
- [x] `POST /logout`: guarded by the same-origin check. Expire the cookie and 303 to `/login`.
  Add a logout button to the shell header.
- [x] Tests:
  - a successful login sets the cookie with `HttpOnly` and `SameSite=Strict`;
  - a wrong token sets no cookie;
  - a cross-site login POST → 403;
  - logout clears the cookie;
  - the page HTML contains no id or class with `cookie`, `consent`, `banner`, or `popup`.
- [x] Commit: `feat(daemon): browser sign-in with the API token`.

## Task 6 — CLI client

- [x] `daemon_client`: resolve the token path (decision 9) and read it. Add `-H @-` to the curl
  args and pass `Authorization: Bearer <token>\n` as stdin through `run_with_stdin`. If the file
  can't be read, send no stdin header; the daemon's 401 becomes `Handoff::Refused` with the
  decision-9 message.
- [x] Tests (`FakeExecutor`):
  - the token is **not** in the recorded args;
  - stdin carries the header;
  - a 401 is `Refused` and never `Unreachable`, so there's no local fallback;
  - `--root` still skips curl entirely.
- [x] Commit: `feat(cli): authenticate the daemon handoff`.

## Task 7 — MCP client

- [x] `CurlDaemon::request`: same token resolution. `curl_args` gains `-H @-`; the process uses
  `.stdin(Stdio::piped())` and writes the header line before awaiting `output`.
- [x] Tests:
  - `curl_args` never contains the token;
  - the startup probe (`GET`) is authenticated too, so a missing token is reported **once at
    startup** as "cannot read API token at …", not as a per-call error on every tool.
- [x] Commit: `feat(mcp): authenticate daemon requests`.

## Task 8 — Acceptance, docs, known-gaps

- [x] `scripts/serve-acceptance.sh`: read the token from the rooted path, and send
  `-H @-`/stdin on every existing curl. Add four negative checks against the live daemon:
  - no token → 401;
  - wrong `Host` → 403;
  - cookie POST with a cross-site `Origin` → 403;
  - a hook with no token but a valid signature → accepted.

  Run it as root: `sudo bash scripts/serve-acceptance.sh`, then `scripts/verify-all.sh`.
- [x] `README.md`: a "Signing in" section covering `sudo cat /var/lib/kuadrat/api-token`, the
  login page, rotation (rm + restart), and `KUADRAT_TOKEN_FILE` for a non-root MCP client.
- [x] `packaging/kuadrat.service`: a comment that the token lives in `/var/lib/kuadrat` and must
  stay root-only.
- [x] `docs/known-gaps.md`: mark *the form routes have no CSRF defence* and *the MCP surface
  trusts loopback* **Closed 2026-09-22**, pointing at this plan. Record the residuals:
  - no multi-user accounts or audit of who acted;
  - a local root user can read the token, which is by design since root already owns the host;
  - non-loopback binding is still refused and would need TLS first.
- [x] Commit: `docs: record daemon auth and close the CSRF gap`.

## Done when

- `make check` is green. daemon ≥ 109, cli ≥ 30, and mcp ≥ 22, each plus its new tests, with no
  existing test removed.
- `sudo bash scripts/serve-acceptance.sh` passes on a real host, including the four negative
  checks.
- A browser session against the live daemon: `/` redirects to `/login`; pasting the token signs
  in; redeploy works; `/app/:name?follow=1` streams; logout returns to `/login`.
- `ps -ef | grep curl` during a CLI deploy shows no token.

## Completion note (2026-12-08)

Executed on `main` from `de766ef` (v0.3.1), one commit per task. `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings` and `cargo test --all` were green before every commit.

**Measured test counts** (baseline at `de766ef` → after): core 220 → **221**, daemon 120 →
**145**, cli 30 → **34**, mcp 22 → **24**; 392 → **424** in total. No existing test was removed.
The Task 4 switch to authenticated requests kept the daemon count at 129 before and after.

**Deviations from the plan, each the smallest one that worked:**

- **Routes added since the plan** (`/api/apps/:name/start|stop|restart`, `/deploy/:id/summary`,
  `/deploys`, `/new`, `/apps`, both stream routes) are all in the guarded router.
- **`AppState::new` takes the token as a parameter** instead of gaining a defaulted field, so no
  code path can build a state without one. Test harnesses pin `TEST_TOKEN`. `authed(req)` is
  applied inside the shared request helpers (`get`, `post`, `post_json`, …) and at the few raw
  `Request::builder()` call sites. Per-test edits were not needed.
- **The Host allowlist also covers `GET`/`POST /login` and `POST /logout`.** Decision 7 exempts
  them from the token but not from decision 6.
- **A rejected sign-in re-renders with status 401**, not 200.
- **The sign-out button is in the sidebar footer** (`form id="signout"`), since the shell has no
  header. The sign-in page hides the navigation and sign-out.
- **The CLI's 401 refusal** has one message for both a missing and a stale token. It names the
  file and `KUADRAT_TOKEN_FILE`. MCP tells the two apart ("cannot read API token at …" vs "did
  not accept the API token at …").
- **The MCP token test uses `std::env::temp_dir()`** to avoid adding a `tempfile` dev-dependency
  to `kuadrat-mcp`.
- **`serve-acceptance.sh` is unrooted**, so it reads the token from `/var/lib/kuadrat/api-token`,
  not a rooted path. Its signed-hook check sends a signed *tag* push, which is answered
  `200 {"ignored": …}` without starting a second deploy.
- **Closed date in `known-gaps.md` is 2026-12-08**, the day this landed, not 2026-09-22.

**Acceptance.** `scripts/serve-acceptance.sh` was updated but **not run** on the build host. It
uses the default paths, so it would share `/var/lib/kuadrat` (DB and token) and
`/etc/containers/systemd` with the kuadrat daemon installed there. The same checks were run by
hand against a real `kuadrat --root <tmp> serve --listen 127.0.0.1:17991`:

- 401 with no token, and a 303 to `/login` for a browser;
- 403 with an empty body for `Host: evil.example`;
- 403 for a cookie POST with a cross-site `Origin`, and 200 for a same-origin one;
- the cookie GET works;
- the assets need no token;
- the sign-in sets `HttpOnly; SameSite=Strict`, and sign-out sets `Max-Age=0`;
- a signed hook with `Host: deploy.example.com` and no token is answered 200, while a bad
  signature gets 401;
- `kuadrat mcp` exits once at startup with "cannot read API token at …" when the token is
  unreadable, and serves `list_apps` when it is readable.

The token file was created with mode 600 and never appeared in the daemon's output.

**Still to do on a disposable host:**

- `sudo bash scripts/serve-acceptance.sh`;
- the browser walk-through in *Done when* (redeploy, `?follow=1` streaming);
- a `ps -ef | grep curl` spot check during a real CLI handoff. Unit tests assert that the token
  is not on argv.
