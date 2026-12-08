//! The operator's pages.
//!
//! Rendered with `maud`, which escapes every interpolation by default. That
//! default is the whole reason it is here: these pages carry journald content,
//! which kuadrat cannot vouch for — `known-gaps.md` records it as "whatever
//! the application wrote to its stdout and stderr". `maud::PreEscaped` does
//! not appear in this module, and should not.
//!
//! Layout (phase 8, `docs/design/2026-12-08-phase-8-friendlier-console.md`):
//! a Coolify-style console — a sidebar shell, app cards on the dashboard, a
//! dedicated "New app" page, and a deploy page with a stage stepper.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Form, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use kuadrat_core::deploy::DeployStatus;
use kuadrat_core::events::{EventKind, StoredEvent};
use kuadrat_core::logs::{follow, tail};
use kuadrat_core::store::DeployRow;
use kuadrat_core::workloads::query::status;
use maud::{html, Markup, DOCTYPE};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde::Deserialize;

use crate::api::{registration, summarise, LOG_STREAM_BACKLOG, LOG_STREAM_DEADLINE};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::stream::{events_sse, lines_sse};

/// Everything but RFC 3986's unreserved marks (`-`, `.`, `_`, `~`) — in
/// particular `/`, so a name containing one cannot climb out of the path
/// segment it is placed in.
const PATH_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Percent-encode an app name for use as one path segment, in a redirect
/// `Location` or an `href`/`action`. An app name is operator-chosen and not
/// guaranteed to be ASCII — `Store::register_app` only requires the derived
/// *slug* to be non-empty, not the name itself — so unescaped it can carry
/// bytes a `Location` header cannot hold at all (`axum::response::Redirect`
/// panics on those) or that would silently break an `href` (`&`, `#`, `?`).
/// The route on the other end is exact: axum percent-decodes `:name` when
/// matching `GET /app/:name`, so an encoded outbound path decodes back to the
/// same name on the way in.
pub(crate) fn path_segment(name: &str) -> String {
    utf8_percent_encode(name, PATH_SEGMENT).to_string()
}

/// Whether this caller is a browser.
///
/// The redirect is the exception, not the default: browsers reliably send
/// `text/html` in `Accept`, while an API client that forgets the header would
/// be turned into a redirect follower by the opposite test. Defaulting to JSON
/// keeps every existing caller — the CLI, curl, the tests — working unchanged.
pub(crate) fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("text/html"))
}

fn app_href(name: &str) -> String {
    format!("/app/{}", path_segment(name))
}

/// A workload state as a pill — dot + word, never color alone. Derived from
/// the label text in one place so the app list and the app detail page, which
/// both show a `WorkloadState` label, cannot pick different colours for the
/// same word. (`pill`, not `badge`: "badge" contains the adblock-bait
/// substring "ad".)
fn status_pill(label: &str) -> Markup {
    html! { span class={ "pill" (status_tone(label)) } { (label) } }
}

/// The tone suffix a workload state's pill and dot share.
fn status_tone(label: &str) -> &'static str {
    match label {
        "Running" => " pill-ok",
        "Failed" => " pill-err",
        "Stopped" | "Not installed" => " pill-off",
        _ => "",
    }
}

/// A deploy's status as a pill, from the store's own status strings, worded
/// for a person (`rolled_back` → "rolled back").
fn deploy_status_pill(status: &str) -> Markup {
    let class = match status {
        "done" => "pill pill-ok",
        "failed" => "pill pill-err",
        "rolled_back" => "pill pill-warn",
        "in_progress" => "pill pill-run",
        _ => "pill",
    };
    html! { span class=(class) { (status.replace('_', " ")) } }
}

/// Deploys shown on an app's page. Fixed by the design document rather than
/// left to taste, so the page and anyone reading the spec agree.
const RECENT_DEPLOYS: usize = 10;

/// Deploys on the fleet-wide Deployments page, newest first across all apps.
const FLEET_DEPLOYS: usize = 50;

/// Log lines tailed on an app's page — the same default the JSON logs endpoint
/// uses, so the page and the API mean the same thing by "the recent log".
const LOG_LINES: usize = 100;

/// The deploy loop's stages, in the order the state machine runs them — the
/// deploy page's stepper draws one step per entry.
const STAGES: [&str; 6] = [
    "detect",
    "build",
    "secrets",
    "apply",
    "route",
    "healthcheck",
];

// ------------------------------------------------------------------ time

/// Seconds since the epoch for a store timestamp (`datetime('now')`, UTC,
/// `YYYY-MM-DD HH:MM:SS`). Days-from-civil after Howard Hinnant — a dozen
/// lines instead of a date crate.
fn epoch_secs(at: &str) -> Option<i64> {
    let (d, t) = at.trim().split_once([' ', 'T'])?;
    let mut dp = d.split('-').map(str::parse::<i64>);
    let (y, m, day) = (dp.next()?.ok()?, dp.next()?.ok()?, dp.next()?.ok()?);
    let mut tp = t.trim_end_matches('Z').split(':').map(str::parse::<i64>);
    let (h, mi, s) = (tp.next()?.ok()?, tp.next()?.ok()?, tp.next()?.ok()?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400 + h * 3600 + mi * 60 + s)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A short span: `42s`, `3m 12s`, `2h 5m`, `4d`.
fn span(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {}s", s / 60, s % 60),
        3600..=86_399 => format!("{}h {}m", s / 3600, (s % 3600) / 60),
        _ => format!("{}d", s / 86_400),
    }
}

/// "5m ago", with the exact UTC timestamp as the tooltip.
fn ago(at: &str) -> Markup {
    let text = match epoch_secs(at) {
        Some(t) if now_secs() - t < 10 => "just now".to_string(),
        Some(t) => format!("{} ago", span(now_secs() - t)),
        None => at.to_string(),
    };
    html! { time datetime=(at) title={ (at) " UTC" } { (text) } }
}

/// When a deploy started and how long it ran (or has been running), from the
/// timestamps of its own events — `DeployRow` carries none.
struct Timing {
    started: Option<String>,
    secs: Option<i64>,
}

fn timing(events: &[StoredEvent], live: bool) -> Timing {
    let first = events.first().and_then(|e| epoch_secs(&e.at));
    let end = if live {
        Some(now_secs())
    } else {
        events.last().and_then(|e| epoch_secs(&e.at))
    };
    Timing {
        started: events.first().map(|e| e.at.clone()),
        secs: first.zip(end).map(|(a, b)| b - a),
    }
}

fn deploy_timing(st: &AppState, row: &DeployRow) -> Timing {
    let events = st.store.events_for(row.id).unwrap_or_default();
    timing(&events, row.status == DeployStatus::InProgress)
}

// ----------------------------------------------------------------- shell

#[derive(PartialEq, Eq, Clone, Copy)]
enum Nav {
    Apps,
    Deploys,
    New,
    None,
    /// The sign-in page: no navigation and no sign-out, since nothing is open yet.
    SignIn,
}

/// The squared (`□²`) favicon, inline — matches `docs/assets/favicon.svg`.
const FAVICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16' fill='none'%3E%3Crect x='1' y='1' width='14' height='14' rx='3' fill='%236b16ed'/%3E%3Crect x='3.5' y='6.5' width='6' height='6' rx='1' stroke='%23ffffff' stroke-width='1.5'/%3E%3Crect x='9.5' y='3.5' width='3' height='3' rx='0.6' fill='%23ffffff'/%3E%3C/svg%3E";

/// The shell every page shares: a Coolify-style sidebar and a content column.
fn layout(title: &str, nav: Nav, body: Markup) -> Markup {
    let item = |href: &str, label: &str, me: Nav| {
        html! {
            a class=(if nav == me { "nav-item is-active" } else { "nav-item" }) href=(href)
              aria-current=[(nav == me).then_some("page")] { (label) }
        }
    };
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) " · kuadrat" }
                link rel="icon" href=(FAVICON);
                link rel="stylesheet" href="/assets/kuadrat.css";
                script src="/assets/htmx.min.js" {}
                script src="/assets/sse.min.js" {}
            }
            body {
                a class="skip-link" href="#content" { "Skip to content" }
                div class="shell" {
                    aside class="sidebar" {
                        a class="home" href="/" { span class="mark" {} "kuadrat" }
                        @if nav != Nav::SignIn {
                            nav class="nav" aria-label="Main" {
                                (item("/", "Dashboard", Nav::Apps))
                                (item("/deploys", "Deployments", Nav::Deploys))
                                (item("/new", "New app", Nav::New))
                            }
                        }
                        div class="sidebar-foot" {
                            @if nav != Nav::SignIn {
                                form id="signout" method="post" action="/logout" {
                                    button type="submit" class="button button-ghost" { "Sign out" }
                                }
                            }
                            span { "v" (env!("CARGO_PKG_VERSION")) }
                            span { "loopback · single host" }
                        }
                    }
                    main id="content" { (body) }
                }
            }
        }
    }
}

/// `Apps / web / Deploy #12` — every page but the dashboard says where it is.
fn crumbs(parts: &[(&str, Option<String>)]) -> Markup {
    html! {
        nav class="crumbs" aria-label="Breadcrumb" {
            @for (i, (label, href)) in parts.iter().enumerate() {
                @if i > 0 { span class="crumb-sep" aria-hidden="true" { "/" } }
                @if let Some(href) = href {
                    a href=(href) { (label) }
                } @else {
                    span aria-current="page" { (label) }
                }
            }
        }
    }
}

// ------------------------------------------------------------- dashboard

/// The dashboard at `GET /`: a stat strip and one card per app.
///
/// A store read that fails renders an empty list rather than a 500: this page
/// is where an operator goes when something is wrong, and failing closed here
/// — a blank page instead of the list they came to see — is worse than
/// rendering thin with what little is known.
pub async fn index(State(st): State<AppState>) -> Markup {
    let configs = st.store.list_app_configs().unwrap_or_default();
    let busy = st.store.in_progress_deploys().unwrap_or_default();

    let mut cards = Vec::with_capacity(configs.len());
    for config in configs {
        let last = st
            .store
            .recent_deploys(&config.name, 1)
            .ok()
            .and_then(|mut v| v.pop());
        let last_at = last.as_ref().and_then(|d| deploy_timing(&st, d).started);
        cards.push((summarise(&st, config).await, last, last_at));
    }
    let count = |label: &str| cards.iter().filter(|(s, ..)| s.status == label).count();
    let (running, failed) = (count("Running"), count("Failed"));

    let body = html! {
        div class="page-bar" {
            div {
                h1 { "Apps" }
                p class="subtle" { "Everything this host runs, straight from systemd." }
            }
            div class="actions" {
                a class="button" href="/new" { "+ New app" }
            }
        }

        @if cards.is_empty() {
            div class="empty" {
                span class="mark" {}
                p class="lede" { "No apps yet" }
                p { "Three steps from a git checkout to a running service:" }
                ol class="steps" {
                    li { "Put a " code { "Containerfile" } " and a " code { "kuadrat.json" }
                         " in a repo that is already on this host." }
                    li { a href="/new" { "Register it" } " — a name, its path, and optionally a domain." }
                    li { "Press " strong { "Deploy" } ". Build, routing and TLS are handled for you." }
                }
                a class="button" href="/new" { "+ New app" }
            }
        } @else {
            div class="stats" {
                div class="stat" { span class="stat-label" { "Apps" } span class="stat-value" { (cards.len()) } }
                div class="stat" { span class="stat-label" { "Running" } span class=(if running > 0 { "stat-value tone-ok" } else { "stat-value" }) { (running) } }
                div class="stat" {
                    span class="stat-label" { "Failed" }
                    span class=(if failed > 0 { "stat-value tone-err" } else { "stat-value" }) { (failed) }
                }
                div class="stat" {
                    span class="stat-label" { "Deploying" }
                    span class=(if busy.is_empty() { "stat-value" } else { "stat-value tone-run" }) { (busy.len()) }
                }
            }
            div id="apps" class="cards" {
                @for (summary, last, last_at) in &cards {
                    article class="card app-card" {
                        div class="card-top" {
                            span class={ "dot" (status_tone(&summary.status)) } aria-hidden="true" {}
                            a class="card-title stretched" href=(app_href(&summary.name)) { (summary.name) }
                            (status_pill(&summary.status))
                        }
                        p class="mono muted ellipsis" title=(summary.repo_path) { (summary.repo_path) }
                        div class="card-foot" {
                            @if let Some(route) = &summary.route {
                                a class="chip lift" href={ "https://" (route.domain) } target="_blank" rel="noopener" { (route.domain) " ↗" }
                            } @else {
                                span class="chip muted" { "no domain" }
                            }
                            @if let Some(d) = last {
                                span class="card-last" {
                                    (deploy_status_pill(d.status.as_str()))
                                    @if let Some(at) = last_at { " " (ago(at)) }
                                }
                            } @else {
                                span class="card-last muted" { "never deployed" }
                            }
                        }
                    }
                }
            }
        }
    };

    layout("Apps", Nav::Apps, body)
}

// --------------------------------------------------------------- sign in

/// What the sign-in form posts.
#[derive(Deserialize)]
pub(crate) struct LoginForm {
    #[serde(default)]
    token: String,
}

/// The sign-in page. The token is pasted, never put in a URL, so it stays
/// out of browser history and `Referer`.
fn signin_page(error: Option<&str>) -> Markup {
    let body = html! {
        div class="page-bar" {
            div {
                h1 { "Sign in" }
                p class="subtle" { "Paste the API token. On the host: " code { "sudo cat /var/lib/kuadrat/api-token" } }
            }
        }
        section class="card" {
            @if let Some(reason) = error {
                div id="signin-error" class="notice notice-err" role="alert" { (reason) }
            }
            form id="signin" method="post" action="/login" class="form" {
                div class="field" {
                    label for="signin-token" { "API token" }
                    input id="signin-token" type="password" name="token" required
                          autocomplete="current-password";
                }
                div class="form-actions" {
                    button type="submit" { "Sign in" }
                }
            }
        }
    };
    layout("Sign in", Nav::SignIn, body)
}

/// `GET /login`.
pub(crate) async fn login_page(headers: HeaderMap) -> Response {
    if !crate::auth::host_allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    signin_page(None).into_response()
}

/// `POST /login`: origin check first (login CSRF), then the token. Success
/// sets the session cookie, which holds the token itself.
pub(crate) async fn login(
    State(st): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    if !crate::auth::host_allowed(&headers) || !crate::auth::same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let token = form.token.trim();
    if !st.api_token.matches(token) {
        return (
            StatusCode::UNAUTHORIZED,
            signin_page(Some("Token not accepted.")),
        )
            .into_response();
    }
    let cookie = format!(
        "{}={token}; HttpOnly; SameSite=Strict; Path=/",
        crate::auth::SESSION_COOKIE
    );
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}

/// `POST /logout`: same origin check, then expire the cookie.
pub(crate) async fn logout(headers: HeaderMap) -> Response {
    if !crate::auth::host_allowed(&headers) || !crate::auth::same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let cookie = format!(
        "{}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0",
        crate::auth::SESSION_COOKIE
    );
    ([(header::SET_COOKIE, cookie)], Redirect::to("/login")).into_response()
}

// --------------------------------------------------------------- new app

/// What the New app form posts — flat fields, because an HTML form cannot
/// nest a `route` object. Every field defaults so a half-filled form comes
/// back with a sentence, not a 422.
#[derive(Deserialize, Default)]
pub(crate) struct RegisterForm {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub repo_path: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub port: String,
}

/// `GET /new`: the New app page.
pub(crate) async fn new_app() -> Markup {
    registration_page(None, &RegisterForm::default())
}

/// The New app page, clean or re-rendered after a rejected submission with
/// the reason on top and what the operator typed still in the fields.
pub(crate) fn registration_page(error: Option<&str>, form: &RegisterForm) -> Markup {
    let body = html! {
        (crumbs(&[("Apps", Some("/".into())), ("New app", None)]))
        div class="page-bar" {
            div {
                h1 { "Register an app" }
                p class="subtle" { "Point kuadrat at a checkout on this host. Nothing is built until you deploy." }
            }
        }
        div class="split" {
            section class="card" {
                @if let Some(reason) = error {
                    div id="register-error" class="notice notice-err" role="alert" { (reason) }
                }
                form method="post" action="/apps" class="form" {
                    div class="field" {
                        label for="register-name" { "Name" }
                        input id="register-name" type="text" name="name" required
                              placeholder="my-api" value=(form.name) autocomplete="off";
                        p class="hint" { "Used for the systemd unit, the image tag and the URL here." }
                    }
                    div class="field" {
                        label for="register-repo-path" { "Repo path" }
                        input id="register-repo-path" type="text" name="repo_path" required
                              placeholder="/srv/my-api" value=(form.repo_path) autocomplete="off";
                        p class="hint" { "Absolute path to the git checkout on this host. kuadrat never clones." }
                    }
                    fieldset class="field-row" {
                        legend { "Domain " span class="muted" { "(optional)" } }
                        div class="field grow" {
                            label for="register-domain" { "Domain" }
                            input id="register-domain" type="text" name="domain"
                                  placeholder="api.example.com" value=(form.domain) autocomplete="off";
                        }
                        div class="field narrow" {
                            label for="register-port" { "Container port" }
                            input id="register-port" type="text" name="port" inputmode="numeric"
                                  placeholder="8080" value=(form.port) autocomplete="off";
                        }
                        p class="hint" { "Caddy routes the domain to this port with automatic TLS. A routed app needs a "
                            code { "health_cmd" } " in its kuadrat.json." }
                    }
                    div class="form-actions" {
                        a class="button button-ghost" href="/" { "Cancel" }
                        button type="submit" { "Register" }
                    }
                }
            }
            aside class="card card-quiet" {
                h3 { "What the repo needs" }
                ul class="checks" {
                    li { code { "Containerfile" } " — how to build the image" }
                    li { code { "kuadrat.json" } " — memory, health check, restart policy, secrets" }
                }
                h3 { "After registering" }
                p { "Deploy from the app page, or push to deploy with a signed GitHub/GitLab webhook." }
            }
        }
    };
    layout("New app", Nav::New, body)
}

// ------------------------------------------------------------ app detail

/// The Follow control's own state, carried in the URL rather than in any
/// client-side behaviour so the operator's choice survives a reload and can
/// be linked to. `follow`'s value is never inspected, only its presence —
/// `?follow=1` and `?follow=` mean the same thing.
#[derive(Deserialize)]
pub(crate) struct FollowQuery {
    #[serde(default)]
    follow: Option<String>,
}

/// An app's detail page at `GET /app/:name`: status, configuration, its
/// `RECENT_DEPLOYS` most recent deploys, a `LOG_LINES`-line log tail and the
/// push-to-deploy hook addresses, under one section nav.
///
/// A registration that genuinely does not exist and one this handler failed
/// to read are kept apart on purpose: they send the operator in different
/// directions. "No such app" says check the spelling, or re-register it. A
/// store read failure says check the disk, or the database — `index`'s
/// fail-thin bias does not carry over here, because there the two cases both
/// mean "nothing to click into right now" and here they do not.
///
/// Follow is a control the operator presses, not behaviour on load — the
/// page renders no `sse-connect` unless `?follow` is present in the URL.
///
/// Follow mode runs the same `tail` pre-flight the static path runs, and for
/// the same reason: an unreadable journal must render `#log-error`, never an
/// empty body. Without this check the page would open an `EventSource`
/// against a stream that fails after the fact — `EventSource` treats a
/// non-2xx/`text/event-stream` response as a connection error and retries
/// forever, so the operator would see a permanently empty `<ul>` with no
/// error text, the very failure this handler exists to surface.
pub(crate) async fn app_detail(
    State(st): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<FollowQuery>,
) -> Response {
    let config = match st.store.app_config(&name) {
        Ok(Some(c)) => c,
        Ok(None) => return not_found("app"),
        Err(e) => return store_unavailable("the registration", e),
    };

    let status_label = match status(&*st.exec, &*st.fsys, &st.paths, &name).await {
        Ok(s) => s.label(),
        Err(_) => "Unknown",
    };

    // `current_spec` is `None` for an app that has never deployed — that is
    // not an error, just nothing to show yet.
    let image = st
        .store
        .current_spec(&name)
        .ok()
        .flatten()
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
        .and_then(|v| v.get("image")?.as_str().map(str::to_string));

    let deploys = st
        .store
        .recent_deploys(&name, RECENT_DEPLOYS)
        .unwrap_or_default();
    let timings: Vec<Timing> = deploys.iter().map(|d| deploy_timing(&st, d)).collect();
    let busy = deploys
        .iter()
        .find(|d| d.status == DeployStatus::InProgress);

    let following = q.follow.is_some();
    let href = app_href(&config.name);

    let log_section = match tail(&*st.exec, &name, LOG_LINES).await {
        Err(e) => log_read_error(&e),
        Ok(_) if following => html! {
            ul class="log-tail"
                hx-ext="sse"
                sse-connect={ (href) "/logs/stream" }
                sse-swap="message"
                hx-swap="beforeend"
            {}
        },
        Ok(lines) if lines.is_empty() => html! {
            p id="log-empty" { "No output yet." }
        },
        Ok(lines) => html! {
            pre id="log-tail" { (lines.join("\n")) }
        },
    };

    let body = html! {
        (crumbs(&[("Apps", Some("/".into())), (config.name.as_str(), None)]))
        div class="page-bar" {
            div class="title-row" {
                h1 { (config.name) }
                (status_pill(status_label))
            }
            div class="actions" {
                @if let Some(route) = &config.route {
                    a class="button button-ghost" href={ "https://" (route.domain) } target="_blank" rel="noopener" { "Open ↗" }
                }
                @if let Some(d) = busy {
                    a class="button button-ghost" href={ "/deploy/" (d.id) } { "Deploying… view" }
                }
                @let api = format!("/api/apps/{}", path_segment(&config.name));
                @if status_label == "Running" {
                    form id="restart" method="post" action={ (api) "/restart" } {
                        button class="button-ghost" type="submit" disabled[busy.is_some()] { "Restart" }
                    }
                    form id="stop" method="post" action={ (api) "/stop" }
                        onsubmit="return confirm('Stop this app? It stays stopped until you start or redeploy it.')" {
                        button class="button-ghost button-danger" type="submit" disabled[busy.is_some()] { "Stop" }
                    }
                } @else if status_label != "Not installed" {
                    form id="start" method="post" action={ (api) "/start" } {
                        button class="button-ghost" type="submit" disabled[busy.is_some()] { "Start" }
                    }
                }
                form id="redeploy" method="post" action={ "/api/apps/" (path_segment(&config.name)) "/deploy" } {
                    button type="submit" disabled[busy.is_some()] {
                        @if deploys.is_empty() { "Deploy" } @else { "Redeploy" }
                    }
                }
            }
        }

        nav class="tabs" aria-label="Sections" {
            a href="#overview" { "Overview" }
            a href="#deployments" { "Deployments" }
            a href="#logs" { "Logs" }
            a href="#webhooks" { "Webhooks" }
        }

        section id="overview" class="card" {
            h2 { "Configuration" }
            dl id="app-facts" class="facts" {
                dt { "Repo" }
                dd { (config.repo_path) }
                dt { "Route" }
                dd {
                    @if let Some(route) = &config.route {
                        a href={ "https://" (route.domain) } target="_blank" rel="noopener" { (route.domain) }
                        span class="muted" { " → container port " (route.port) }
                    } @else {
                        span class="muted" { "— not exposed (no domain)" }
                    }
                }
                dt { "Image" }
                dd {
                    @if let Some(image) = &image {
                        (image)
                    } @else {
                        span class="muted" { "— built on first deploy" }
                    }
                }
                dt { "Unit" }
                dd { (kuadrat_core::workloads::paths::unit_name(&config.name)) ".service" }
            }
        }

        section id="deployments" class="card" {
            h2 { "Recent deploys" }
            @if deploys.is_empty() {
                p class="muted" { "No deploys yet. Press " strong { "Deploy" } " to run the first one." }
            } @else {
                div class="table-wrap" {
                    table id="deploy-history" {
                        thead {
                            tr {
                                th { "Deploy" }
                                th { "Status" }
                                th { "Stage" }
                                th { "Started" }
                                th { "Duration" }
                                th { "Detail" }
                            }
                        }
                        tbody {
                            @for (d, t) in deploys.iter().zip(&timings) {
                                tr {
                                    td { a class="mono" href={ "/deploy/" (d.id) } { "#" (d.id) } }
                                    td { (deploy_status_pill(d.status.as_str())) }
                                    td class="mono" { (d.stage.as_str()) }
                                    td class="nowrap" { @if let Some(at) = &t.started { (ago(at)) } @else { span class="muted" { "—" } } }
                                    td class="mono nowrap" { @if let Some(s) = t.secs { (span(s)) } @else { span class="muted" { "—" } } }
                                    td class="detail-cell" {
                                        @if let Some(detail) = &d.detail {
                                            span class="muted" title=(detail) { (detail) }
                                        } @else {
                                            span class="muted" { "—" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        section id="logs" {
            h2 { "Logs" }
            div class="console" {
                div class="console-top" {
                    @if following {
                        span class="pill pill-run" { "live" }
                        span { "journal — following" }
                        a class="log-follow" href={ (href) "#logs" } { "Stop following" }
                    } @else {
                        span { "journal — last " (LOG_LINES) " lines" }
                        a class="log-follow" href={ (href) "?follow=1#logs" } { "Follow" }
                    }
                }
                div class="console-body" { (log_section) }
            }
        }

        section id="webhooks" class="card" {
            h2 { "Push to deploy" }
            p class="subtle" { "Point a repository webhook at one of these paths (through whatever proxy exposes this daemon). A push resets the checkout to the pushed commit and deploys it." }
            dl class="facts" {
                dt { "GitHub" }
                dd { "/hooks/github/" (path_segment(&config.name)) }
                dt { "GitLab" }
                dd { "/hooks/gitlab/" (path_segment(&config.name)) }
                dt { "Secret" }
                dd {
                    @if st.hook_secret.is_some() {
                        span class="pill pill-ok" { "configured" }
                    } @else {
                        span class="pill pill-warn" { "not set" }
                        span class="muted" { " — set " code { "KUADRAT_HOOK_SECRET" } " (or " code { "_FILE" } ") and restart the daemon" }
                    }
                }
            }
        }
    };

    layout(&config.name, Nav::Apps, body).into_response()
}

/// The one `#log-error` rendering, shared by both the static tail and the
/// follow pre-flight, so an unreadable journal reads the same way regardless
/// of which mode found it.
fn log_read_error(e: &anyhow::Error) -> Markup {
    html! {
        p id="log-error" { "Could not read the journal: " (format!("{e:#}")) }
    }
}

/// One line of a followed journal, as the page's own log tail renders it. The
/// least trusted string in the system — an app's own stdout/stderr — reaches
/// here, so this leans on maud's default escaping rather than opting out of
/// it anywhere: `(line)` is text content, never `PreEscaped`.
fn log_line(line: &str) -> Markup {
    html! {
        li class="log-line" { (line) }
    }
}

/// `GET /app/:name/logs/stream`: the same live journal `api::logs_stream`
/// follows, rendered as an htmx SSE fragment (`log_line`) instead of JSON.
pub(crate) async fn app_log_stream(
    State(st): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<Response> {
    // 404 before a stream is opened, the same check and the same error text
    // `api::logs_stream` uses.
    registration(&st, &name)?;

    let stream = follow(&*st.exec, &name, LOG_STREAM_BACKLOG)
        .await
        .map_err(|e| ApiError::internal(format!("reading logs for {name}: {e:#}")))?;

    Ok(lines_sse(
        stream,
        |line| log_line(line).into_string(),
        LOG_STREAM_DEADLINE,
    ))
}

// ----------------------------------------------------------- deployments

/// `GET /deploys`: every app's recent deploys in one list, newest first.
pub(crate) async fn deploys(State(st): State<AppState>) -> Markup {
    let mut rows: Vec<DeployRow> = st
        .store
        .list_app_configs()
        .unwrap_or_default()
        .iter()
        .flat_map(|c| {
            st.store
                .recent_deploys(&c.name, FLEET_DEPLOYS)
                .unwrap_or_default()
        })
        .collect();
    rows.sort_by_key(|d| std::cmp::Reverse(d.id));
    rows.truncate(FLEET_DEPLOYS);

    let body = html! {
        div class="page-bar" {
            div {
                h1 { "Deployments" }
                p class="subtle" { "The last " (FLEET_DEPLOYS) " deploys across every app." }
            }
        }
        @if rows.is_empty() {
            div class="empty" {
                span class="mark" {}
                p class="lede" { "No deploys yet" }
                p { "Deploy an app from its page and it shows up here." }
            }
        } @else {
            div class="card flush table-wrap" {
                table id="fleet-deploys" {
                    thead {
                        tr {
                            th { "Deploy" }
                            th { "App" }
                            th { "Status" }
                            th { "Stage" }
                            th { "Started" }
                            th { "Duration" }
                        }
                    }
                    tbody {
                        @for d in &rows {
                            @let t = deploy_timing(&st, d);
                            tr {
                                td { a class="mono" href={ "/deploy/" (d.id) } { "#" (d.id) } }
                                td { a href=(app_href(&d.app)) { (d.app) } }
                                td { (deploy_status_pill(d.status.as_str())) }
                                td class="mono" { (d.stage.as_str()) }
                                td class="nowrap" { @if let Some(at) = &t.started { (ago(at)) } @else { span class="muted" { "—" } } }
                                td class="mono nowrap" { @if let Some(s) = t.secs { (span(s)) } @else { span class="muted" { "—" } } }
                            }
                        }
                    }
                }
            }
        }
    };
    layout("Deployments", Nav::Deploys, body)
}

/// One row of a deploy's timeline — the single renderer for a row, whether it
/// is drawn from the stored backlog or delivered as a live SSE fragment. A
/// second copy of this markup, built separately for the two call sites, is
/// how a live row and a reloaded row end up looking different, and whoever
/// hits that will blame the stream, not this function.
fn event_row(ev: &StoredEvent) -> Markup {
    let (stage, status) = ev.event.kind.columns();
    // The rail marker's color, from the status the row already spells out in
    // words — never color alone.
    let marker = match status {
        "succeeded" | "done" => "deploy-event ev-ok",
        "failed" => "deploy-event ev-err",
        "rolled_back" => "deploy-event ev-warn",
        _ => "deploy-event",
    };
    html! {
        li class=(marker) {
            span class="event-at" { (ev.at.split_once(' ').map_or(ev.at.as_str(), |(_, t)| t)) }
            " "
            span class="event-stage" { (stage) }
            " "
            span class="event-status" { (status) }
            @if let Some(detail) = &ev.event.detail {
                " " span class="event-detail" { "— " (detail) }
            }
        }
    }
}

/// Where each stage of the loop got to, from the events alone: the last word
/// any event said about it, or — for a stage nothing mentioned — `pending`
/// while the deploy runs and `skipped` once it is over (no secrets, no route).
fn stage_states(events: &[StoredEvent], live: bool) -> Vec<(&'static str, &'static str)> {
    STAGES
        .iter()
        .map(|&stage| {
            let last = events.iter().rev().find_map(|ev| match &ev.event.kind {
                EventKind::Stage { stage: s, status } if s.as_str() == stage => {
                    Some(status.as_str())
                }
                _ => None,
            });
            let state = match (last, live) {
                (Some("succeeded"), _) => "done",
                (Some("failed"), _) => "failed",
                (Some(_), true) => "running",
                (Some(_), false) => "stopped",
                (None, true) => "pending",
                (None, false) => "skipped",
            };
            (stage, state)
        })
        .collect()
}

/// The deploy's status, timing and stage stepper. While the deploy runs it
/// re-fetches itself every two seconds (`/deploy/:id/summary`); a finished
/// render carries no `hx-*` attributes, so the polling stops by itself.
fn deploy_summary(row: &DeployRow, events: &[StoredEvent], live: bool) -> Markup {
    let t = timing(events, live);
    let poll = live.then(|| format!("/deploy/{}/summary", row.id));
    html! {
        div id="deploy-summary"
            hx-get=[poll.as_deref()]
            hx-trigger=[live.then_some("every 2s")]
            hx-swap=[live.then_some("outerHTML")]
        {
            div class="summary-row" {
                (deploy_status_pill(row.status.as_str()))
                @if let Some(at) = &t.started { span class="muted" { "started " (ago(at)) } }
                @if let Some(s) = t.secs {
                    span class="muted" { @if live { "running for " } @else { "took " } span class="mono" { (span(s)) } }
                }
            }
            ol class="stepper" {
                @for (stage, state) in stage_states(events, live) {
                    li class={ "step step-" (state) } {
                        span class="step-mark" aria-hidden="true" {}
                        span class="step-name" { (stage) }
                        span class="step-state" { (state) }
                    }
                }
            }
            @if let Some(detail) = &row.detail {
                div class=(if row.status == DeployStatus::Done { "notice notice-ok" } else { "notice notice-err" }) { (detail) }
            }
        }
    }
}

/// `GET /deploy/:id`'s body, for both an in-progress and a finished deploy.
/// One function serves both because the events are durable either way — a
/// terminal deploy has its whole story already in `events`, and an
/// in-progress one has what has happened so far plus a stream for the rest.
///
/// `live` gates every htmx attribute through maud's optional-attribute
/// syntax, so a terminal deploy emits none of them at all rather than an
/// empty `sse-connect=""`. A finished deploy that still opened a stream would
/// be a connection that can only close — the reconnect loop the 204 rule in
/// `events_sse` exists to prevent, reintroduced here instead.
///
/// The connect URL carries `?resume=` at the id of the last row this render
/// already put on the page, so `events_sse` does not replay the backlog on
/// top of the rows already rendered server-side; a genuine `Last-Event-ID`
/// still wins inside `events_sse`.
fn deploy_page(row: &DeployRow, events: &[StoredEvent], live: bool) -> Markup {
    let last_id = events.last().map_or(0, |ev| ev.id);
    let connect = live.then(|| format!("/deploy/{}/stream?resume={last_id}", row.id));
    let here = format!("Deploy #{}", row.id);
    html! {
        (crumbs(&[
            ("Apps", Some("/".into())),
            (row.app.as_str(), Some(app_href(&row.app))),
            (here.as_str(), None),
        ]))
        div class="page-bar" {
            div class="title-row" {
                h1 { "Deploy " (row.id) " — " (row.app) }
                @if live {
                    span class="pill pill-run" { "live" }
                }
            }
            div class="actions" {
                a class="button button-ghost" href=(app_href(&row.app)) { "View app" }
                @if !live {
                    form method="post" action={ "/api/apps/" (path_segment(&row.app)) "/deploy" } {
                        button type="submit" { "Redeploy" }
                    }
                }
            }
        }
        section class="card" { (deploy_summary(row, events, live)) }
        h2 { "Deployment log" }
        div class="console" {
            div class="console-top" { span { "events — UTC" } }
            div class="console-body" {
                ul #timeline
                    aria-live=[live.then_some("polite")]
                    hx-ext=[live.then_some("sse")]
                    sse-connect=[connect.as_deref()]
                    sse-swap=[live.then_some("message")]
                    hx-swap=[live.then_some("beforeend")]
                {
                    @for ev in events { (event_row(ev)) }
                }
            }
        }
    }
}

/// `GET /deploy/:id`: a deploy's page, live or finished.
pub async fn deploy_detail(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let (row, events) = match load_deploy(&st, id) {
        Ok(v) => v,
        Err(res) => return res,
    };
    let live = row.status == DeployStatus::InProgress;
    let title = format!("Deploy {}", row.id);
    layout(&title, Nav::Apps, deploy_page(&row, &events, live)).into_response()
}

/// `GET /deploy/:id/summary`: the polled status + stepper fragment.
pub(crate) async fn deploy_summary_fragment(
    State(st): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    match load_deploy(&st, id) {
        Ok((row, events)) => {
            let live = row.status == DeployStatus::InProgress;
            deploy_summary(&row, &events, live).into_response()
        }
        Err(res) => res,
    }
}

#[allow(clippy::result_large_err)]
fn load_deploy(st: &AppState, id: i64) -> Result<(DeployRow, Vec<StoredEvent>), Response> {
    let row = match st.store.deploy(id) {
        Ok(Some(r)) => r,
        Ok(None) => return Err(not_found("deploy")),
        Err(e) => return Err(store_unavailable("the deploy", e)),
    };
    match st.store.events_for(id) {
        Ok(evs) => Ok((row, evs)),
        Err(e) => Err(store_unavailable("the deploy's events", e)),
    }
}

/// The page's own resume hint — see `deploy_page`'s doc comment for why it
/// exists. `resume` is optional so a stream visited directly, with no page
/// render behind it, still defaults to the whole backlog.
#[derive(Deserialize)]
pub struct ResumeQuery {
    #[serde(default)]
    resume: Option<i64>,
}

/// `GET /deploy/:id/stream`: the same `event_row` the page renders, sent as
/// an htmx SSE fragment instead of a full page.
pub async fn deploy_stream(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<ResumeQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    events_sse(&st, id, &headers, q.resume, |ev| {
        event_row(ev).into_string()
    })
}

// ----------------------------------------------------------------- edges

/// A plain HTML 404, for page routes — kept apart from the JSON API's error
/// shape so a browser navigating to a missing page gets a page back, not a
/// JSON blob.
pub fn not_found(what: &str) -> Response {
    let body = html! {
        div class="empty" {
            span class="mark" {}
            h1 { "Not found" }
            p { "No such " (what) "." }
            a class="button button-ghost" href="/" { "Back to apps" }
        }
    };
    (StatusCode::NOT_FOUND, layout("Not found", Nav::None, body)).into_response()
}

/// A browser's action that was refused (a deploy while one is running, an
/// invalid spec, stopping an app that is not installed, …): the reason in a
/// sentence on a page, not a JSON blob.
pub(crate) fn action_refused(name: &str, what: &str, code: StatusCode, reason: &str) -> Response {
    let body = html! {
        (crumbs(&[("Apps", Some("/".into())), (name, Some(app_href(name))), (what, None)]))
        h1 { "Could not " (what) }
        div id="action-error" class="notice notice-err" role="alert" { (reason) }
        p { a class="button button-ghost" href=(app_href(name)) { "Back to " (name) } }
    };
    (code, layout("Refused", Nav::Apps, body)).into_response()
}

/// A store read that failed outright, distinct from `not_found`: this is not
/// "no such app", it is "could not find out". Named after what could not be
/// read so the operator knows what to go check.
fn store_unavailable(what: &str, e: anyhow::Error) -> Response {
    let body = html! {
        h1 { "Could not read " (what) }
        p id="store-error" class="notice notice-err" { "The store could not be read: " (format!("{e:#}")) }
    };
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        layout("Error", Nav::None, body),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use crate::api::tests::{
        authed, body_text, get, harness_parts, harness_with_failing_logs, harness_with_journal,
        post_form, register, sse_raw_data, stage_event,
    };
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use kuadrat_core::deploy::{DeployStatus, Stage};
    use kuadrat_core::events::{Event, EventSink, EventStatus};
    use tower::ServiceExt;

    /// A reconnect carrying `Last-Event-ID`, the header `EventSource` sets
    /// itself — distinct from a plain `get`, which carries neither the header
    /// nor a `?resume=`.
    fn get_resuming(path: &str, last: &str) -> Request<Body> {
        authed(
            Request::builder()
                .uri(path)
                .header("last-event-id", last)
                .body(Body::empty())
                .expect("request"),
        )
    }

    /// A terminal deploy renders its whole timeline and attaches no stream —
    /// there is nothing to wait for, and an SSE connection that can only close
    /// is a reconnect loop waiting to happen.
    #[tokio::test]
    async fn a_finished_deploy_renders_its_timeline_without_a_stream() {
        let (app, store, _hub, _d) = harness_parts();
        let id = store.create_deploy("web").expect("create");
        stage_event(&store, id, Stage::Build, EventStatus::Started);
        store
            .append_event(&Event::finished(id, DeployStatus::Done, None))
            .expect("append");
        store
            .finish_deploy(id, DeployStatus::Done, None)
            .expect("finish");

        let body = body_text(
            app.oneshot(get(&format!("/deploy/{id}")))
                .await
                .expect("send"),
        )
        .await;
        assert!(
            body.contains("build"),
            "the stored timeline is missing: {body}"
        );
        assert!(
            !body.contains("sse-connect"),
            "a finished deploy must not open a stream"
        );
    }

    #[tokio::test]
    async fn an_in_progress_deploy_attaches_to_its_stream() {
        let (app, store, _hub, _d) = harness_parts();
        let id = store.create_deploy("web").expect("create");
        stage_event(&store, id, Stage::Detect, EventStatus::Started);

        let body = body_text(
            app.oneshot(get(&format!("/deploy/{id}")))
                .await
                .expect("send"),
        )
        .await;
        assert!(
            body.contains(&format!("sse-connect=\"/deploy/{id}/stream?resume=1\"")),
            "no stream attached, or missing the page's resume hint: {body}"
        );
        assert!(
            body.contains("hx-swap=\"beforeend\""),
            "rows must append, not replace"
        );
    }

    /// The stream sends the same fragment the page renders. If these diverge, a
    /// row that arrived live looks different from the same row after a reload.
    ///
    /// The live event's detail carries a `\r` — a `podman build` stderr line
    /// routinely does, and `sse::Event::data` panics on one
    /// (`axum-0.7.9/src/response/sse.rs`'s `field()` asserts no value contains
    /// a carriage return). A detail-less event never traverses the branch that
    /// interpolates it, which is exactly the gap that let the panic through
    /// the original review: this pins that the stream survives it and the row
    /// still matches the page's.
    #[tokio::test]
    async fn the_stream_sends_the_same_row_markup_the_page_renders() {
        let (app, store, hub, _d) = harness_parts();
        let id = store.create_deploy("web").expect("create");

        let res = app
            .clone()
            .oneshot(get(&format!("/deploy/{id}/stream")))
            .await
            .expect("send");

        let live = store
            .append_event(&Event::for_stage(
                id,
                Stage::Build,
                EventStatus::Started,
                Some("podman build failed: line one\rline two".to_string()),
            ))
            .expect("append");
        hub.emit(&live);
        let end = store
            .append_event(&Event::finished(id, DeployStatus::Done, None))
            .expect("append");
        hub.emit(&end);

        let streamed = sse_raw_data(res).await;
        assert!(streamed[0].contains("build"), "fragment: {}", streamed[0]);
        assert!(
            streamed[0].starts_with("<li"),
            "fragment must be a row: {}",
            streamed[0]
        );
        assert!(
            !streamed[0].contains('\r'),
            "a raw CR must not reach the wire: {}",
            streamed[0]
        );

        let page = body_text(
            app.oneshot(get(&format!("/deploy/{id}")))
                .await
                .expect("send"),
        )
        .await;
        // The page renders the detail's raw `\r` as-is — nothing about a
        // static server-side render needs `sse::Event::data`'s validity rules
        // — so the comparison normalises both sides the same way the SSE
        // engine normalises the wire payload, rather than expecting a
        // byte-for-byte match the sanitisation deliberately breaks.
        let page_normalized = page.replace(['\r', '\n'], " ");
        assert!(
            page_normalized.contains(streamed[0].trim()),
            "the page and the stream disagree about a row's markup"
        );
    }

    /// A live page's own connect URL, `?resume=` at the id of the last row it
    /// already rendered, with no `Last-Event-ID` — the shape of a browser's
    /// *first* `EventSource` connection to a deploy with a backlog. Without
    /// the query parameter reaching `events_sse`, this would replay the whole
    /// backlog on top of what the page already rendered server-side and htmx
    /// would append every row twice.
    #[tokio::test]
    async fn the_stream_does_not_repeat_what_the_page_already_rendered() {
        let (app, store, hub, _d) = harness_parts();
        let id = store.create_deploy("web").expect("create");
        let backlog = store
            .append_event(&Event::for_stage(
                id,
                Stage::Detect,
                EventStatus::Started,
                None,
            ))
            .expect("append");

        let res = app
            .clone()
            .oneshot(get(&format!("/deploy/{id}/stream?resume={}", backlog.id)))
            .await
            .expect("send");

        let live = store
            .append_event(&Event::for_stage(
                id,
                Stage::Build,
                EventStatus::Started,
                None,
            ))
            .expect("append");
        hub.emit(&live);
        let end = store
            .append_event(&Event::finished(id, DeployStatus::Done, None))
            .expect("append");
        hub.emit(&end);

        let streamed = sse_raw_data(res).await;
        assert_eq!(
            streamed.len(),
            2,
            "the backlogged detect row must not repeat: {streamed:?}"
        );
        assert!(streamed[0].contains("build"), "fragment: {}", streamed[0]);
        assert!(
            !streamed.iter().any(|f| f.contains("detect")),
            "the row the page already rendered came down the stream again: {streamed:?}"
        );
    }

    /// `Last-Event-ID` must win over a stale `?resume=` in the URL: it says
    /// what the client actually received, while the query parameter only
    /// describes what one page render happened to contain. A reconnect that
    /// trusted the URL over the header would replay events the client already
    /// has whenever they diverge.
    #[tokio::test]
    async fn last_event_id_beats_the_query_parameter_when_both_are_present() {
        let (app, store, hub, _d) = harness_parts();
        let id = store.create_deploy("web").expect("create");
        let first = store
            .append_event(&Event::for_stage(
                id,
                Stage::Detect,
                EventStatus::Started,
                None,
            ))
            .expect("append");
        let second = store
            .append_event(&Event::for_stage(
                id,
                Stage::Build,
                EventStatus::Started,
                None,
            ))
            .expect("append");

        // The query parameter claims the page only got as far as `first`, but
        // `Last-Event-ID` says the client already has `second` too — the
        // header must be believed.
        let res = app
            .clone()
            .oneshot(get_resuming(
                &format!("/deploy/{id}/stream?resume={}", first.id),
                &second.id.to_string(),
            ))
            .await
            .expect("send");

        let end = store
            .append_event(&Event::finished(id, DeployStatus::Done, None))
            .expect("append");
        hub.emit(&end);

        let streamed = sse_raw_data(res).await;
        assert_eq!(
            streamed.len(),
            1,
            "the header must win: only the finish event is unseen: {streamed:?}"
        );
        assert!(streamed[0].contains("deploy"), "fragment: {}", streamed[0]);
    }

    #[tokio::test]
    async fn an_unknown_deploy_page_is_an_html_404() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app.oneshot(get("/deploy/999")).await.expect("send");
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_registration_form_registers_and_redirects() {
        let (app, store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(post_form("/apps", "name=web&repo_path=/srv/web"))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers().get("location").and_then(|v| v.to_str().ok()),
            Some("/app/web")
        );
        assert!(store.app_config("web").expect("read").is_some());
    }

    /// A rejected registration must explain itself on the page the operator is
    /// looking at, not as a bare status code.
    #[tokio::test]
    async fn a_rejected_registration_re_renders_the_form_with_the_reason() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(post_form("/apps", "name=web&repo_path=relative/path"))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body = body_text(res).await;
        assert!(body.contains("<form"), "the form must come back: {body}");
        assert!(
            body.to_lowercase().contains("absolute"),
            "the reason must be on the page: {body}"
        );
    }

    /// `axum::response::Redirect::to` panics if the `Location` it is given
    /// isn't a valid header value — which any byte outside visible ASCII is
    /// not. `register_app` only requires the derived slug to be non-empty, so
    /// a name like this registers successfully; the redirect must not then
    /// take the connection down on an action that actually worked.
    #[tokio::test]
    async fn a_non_ascii_name_registers_and_redirects_without_panicking() {
        let (app, store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(post_form("/apps", "name=caf%C3%A9&repo_path=/srv/web"))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let location = res
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(
            location, "/app/caf%C3%A9",
            "the location must carry the percent-encoded name, not the raw one"
        );
        assert!(store.app_config("café").expect("read").is_some());
    }

    /// The encoding and the route it feeds must agree: `GET /app/:name`
    /// percent-decodes the segment it matches, so the encoded `Location`
    /// handed back by registration must resolve to the same app, not a 404. A
    /// hand-rolled encoder is exactly the kind of thing that would get this
    /// half right.
    #[tokio::test]
    async fn the_redirect_location_round_trips_back_to_the_same_app() {
        let (app, _store, _hub, _d) = harness_parts();
        let register_res = app
            .clone()
            .oneshot(post_form("/apps", "name=caf%C3%A9&repo_path=/srv/web"))
            .await
            .expect("send");
        let location = register_res
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .expect("location")
            .to_string();

        let page_res = app.oneshot(get(&location)).await.expect("send");
        assert_eq!(page_res.status(), StatusCode::OK);
        let body = body_text(page_res).await;
        assert!(
            body.contains("/srv/web"),
            "the encoded location must land on the app's own page: {body}"
        );
    }

    /// Follow is a control the operator presses, not behaviour on load — the
    /// same judgement H6 made about the app list not refreshing itself.
    /// Content that moves under a reader is worse than content that is stale,
    /// unless the reader asked for it.
    #[tokio::test]
    async fn the_app_page_offers_follow_without_attaching_a_stream() {
        let (app, store, _hub, _d) = harness_parts();
        register(&store, "web");

        let body = body_text(app.oneshot(get("/app/web")).await.expect("send")).await;
        assert!(body.to_lowercase().contains("follow"), "no control: {body}");
        assert!(
            !body.contains("sse-connect"),
            "the page must not attach on load"
        );
    }

    #[tokio::test]
    async fn the_log_fragment_stream_sends_rows_not_json() {
        let (app, store, _hub, _d) = harness_with_journal(vec!["hello".into()]);
        register(&store, "web");

        let res = app
            .oneshot(get("/app/web/logs/stream"))
            .await
            .expect("send");
        let data = sse_raw_data(res).await;
        assert!(data[0].starts_with("<li"), "fragment: {}", data[0]);
        assert!(data[0].contains("hello"));
    }

    /// The least trusted string in the system, arriving live.
    #[tokio::test]
    async fn a_streamed_log_line_containing_markup_is_escaped() {
        let (app, store, _hub, _d) = harness_with_journal(vec!["<script>alert(1)</script>".into()]);
        register(&store, "web");

        let res = app
            .oneshot(get("/app/web/logs/stream"))
            .await
            .expect("send");
        let data = sse_raw_data(res).await;
        assert!(
            !data[0].contains("<script>alert(1)</script>"),
            "raw markup: {}",
            data[0]
        );
        assert!(data[0].contains("&lt;script&gt;"));
    }

    /// The positive half of the Follow pair: `?follow=1` must actually attach
    /// the stream, not merely fail to attach it — a `FollowQuery` that stopped
    /// deserializing `follow` would leave
    /// `the_app_page_offers_follow_without_attaching_a_stream` passing while
    /// this branch was dead code.
    #[tokio::test]
    async fn the_app_page_attaches_to_its_stream_when_following() {
        let (app, store, _hub, _d) = harness_with_journal(vec![]);
        register(&store, "web");

        let body = body_text(app.oneshot(get("/app/web?follow=1")).await.expect("send")).await;
        assert!(
            body.contains(r#"sse-connect="/app/web/logs/stream""#),
            "no stream attached: {body}"
        );
        assert!(body.contains(r#"hx-ext="sse""#), "no sse extension: {body}");
        assert!(
            !body.contains(">Follow<"),
            "the Follow link must not remain once already following: {body}"
        );
        assert!(
            body.contains("Stop following"),
            "following mode must offer a way back to the static tail: {body}"
        );
    }

    /// The symmetric half of the pair above: the static page (not following)
    /// must offer Follow and never the escape hatch back out of it.
    #[tokio::test]
    async fn the_app_page_offers_follow_but_not_stop_following_when_static() {
        let (app, store, _hub, _d) = harness_parts();
        register(&store, "web");

        let body = body_text(app.oneshot(get("/app/web")).await.expect("send")).await;
        assert!(body.contains(">Follow<"), "no Follow link: {body}");
        assert!(
            !body.contains("Stop following"),
            "the static page must not offer to stop a follow it never started: {body}"
        );
    }

    /// Follow mode must not trade the static page's "never a blank body"
    /// invariant away: an unreadable journal has to fail before the
    /// `EventSource` connects, because once it has connected the browser only
    /// retries — silently, with no error text ever reaching the operator.
    #[tokio::test]
    async fn a_failing_journal_in_follow_mode_shows_the_error_not_a_stream() {
        let (app, store, _hub, _d) = harness_with_failing_logs();
        register(&store, "web");

        let body = body_text(app.oneshot(get("/app/web?follow=1")).await.expect("send")).await;
        assert!(
            body.contains("Could not read the journal"),
            "no error surfaced: {body}"
        );
        assert!(
            !body.contains("sse-connect"),
            "a stream must not be attached over an unreadable journal: {body}"
        );
    }

    /// The empty dashboard points at the New app page instead of a bare table.
    #[tokio::test]
    async fn the_empty_dashboard_points_at_the_new_app_page() {
        let (app, _store, _hub, _d) = harness_parts();
        let body = body_text(app.oneshot(get("/")).await.expect("send")).await;
        assert!(body.contains(r#"href="/new""#), "{body}");
        assert!(!body.contains(r#"id="apps""#), "{body}");
    }

    #[tokio::test]
    async fn the_new_app_page_renders_the_form() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app.oneshot(get("/new")).await.expect("send");
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_text(res).await;
        for id in [
            "register-name",
            "register-repo-path",
            "register-domain",
            "register-port",
        ] {
            assert!(body.contains(id), "missing {id}: {body}");
        }
    }

    /// A domain with its port registers the route the deploy will serve.
    #[tokio::test]
    async fn the_form_registers_a_domain_and_port_as_the_route() {
        let (app, store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(post_form(
                "/apps",
                "name=web&repo_path=/srv/web&domain=web.example.com&port=8080",
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let route = store
            .app_config("web")
            .expect("read")
            .expect("app")
            .route
            .expect("route");
        assert_eq!(
            (route.domain.as_str(), route.port),
            ("web.example.com", 8080)
        );
    }

    /// Half a route is refused with a sentence, and what was typed survives.
    #[tokio::test]
    async fn a_domain_without_a_port_comes_back_with_the_fields_kept() {
        let (app, store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(post_form(
                "/apps",
                "name=web&repo_path=/srv/web&domain=web.example.com",
            ))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body = body_text(res).await;
        assert!(body.contains("register-error"), "{body}");
        assert!(
            body.contains(r#"value="/srv/web""#),
            "the repo path was lost: {body}"
        );
        assert!(store.app_config("web").expect("read").is_none());
    }

    /// A browser's refused deploy gets a page with the reason, not JSON.
    #[tokio::test]
    async fn a_refused_deploy_from_a_browser_renders_a_page() {
        let (app, store, _hub, _d) = harness_parts();
        register(&store, "web");
        let req = Request::builder()
            .method("POST")
            .uri("/api/apps/web/deploy")
            .header("accept", "text/html")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(authed(req)).await.expect("send");
        assert!(res.status().is_client_error(), "{}", res.status());
        let body = body_text(res).await;
        assert!(body.contains(r#"id="action-error""#), "{body}");
        assert!(body.contains("<html"), "{body}");
    }

    /// The power buttons follow the unit's state: none before the first
    /// deploy, Start when stopped, Restart + Stop when running.
    #[tokio::test]
    async fn the_power_buttons_follow_the_units_state() {
        let (app, store, _hub, _d) = harness_parts();
        register(&store, "web");
        let body = body_text(app.oneshot(get("/app/web")).await.expect("send")).await;
        for id in [r#"id="start""#, r#"id="stop""#, r#"id="restart""#] {
            assert!(!body.contains(id), "{id} on a not-installed app: {body}");
        }

        let (app, store, _d) = harness_with_installed_unit("active");
        register(&store, "web");
        let body = body_text(app.oneshot(get("/app/web")).await.expect("send")).await;
        assert!(
            body.contains(r#"id="stop""#) && body.contains(r#"id="restart""#),
            "{body}"
        );
        assert!(!body.contains(r#"id="start""#), "{body}");

        let (app, store, _d) = harness_with_installed_unit("inactive");
        register(&store, "web");
        let body = body_text(app.oneshot(get("/app/web")).await.expect("send")).await;
        assert!(body.contains(r#"id="start""#), "{body}");
        assert!(!body.contains(r#"id="stop""#), "{body}");
    }

    #[tokio::test]
    async fn stop_from_a_browser_redirects_back_to_the_app() {
        let (app, store, _d) = harness_with_installed_unit("active");
        register(&store, "web");
        let req = Request::builder()
            .method("POST")
            .uri("/api/apps/web/stop")
            .header("accept", "text/html")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(authed(req)).await.expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers().get("location").and_then(|v| v.to_str().ok()),
            Some("/app/web")
        );
    }

    #[tokio::test]
    async fn power_on_a_not_installed_app_is_a_conflict() {
        let (app, store, _hub, _d) = harness_parts();
        register(&store, "web");
        let req = Request::builder()
            .method("POST")
            .uri("/api/apps/web/restart")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(authed(req)).await.expect("send");
        assert_eq!(res.status(), StatusCode::CONFLICT);
        assert!(body_text(res).await.contains("not installed"));
    }

    #[tokio::test]
    async fn power_is_refused_while_the_app_is_deploying() {
        let (app, store, _d) = harness_with_installed_unit("active");
        register(&store, "web");
        store.create_deploy("web").expect("create");
        let req = Request::builder()
            .method("POST")
            .uri("/api/apps/web/stop")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(authed(req)).await.expect("send");
        assert_eq!(res.status(), StatusCode::CONFLICT);
    }

    /// A daemon whose `web` unit file exists (kuadrat-owned) and whose
    /// `systemctl is-active` answers `state`.
    fn harness_with_installed_unit(
        state: &str,
    ) -> (
        axum::Router,
        std::sync::Arc<kuadrat_core::store::Store>,
        tempfile::TempDir,
    ) {
        use kuadrat_core::exec::fake::FakeExecutor;
        use kuadrat_core::exec::CommandOutput;
        use kuadrat_core::fs::fake::FakeFileSystem;
        use kuadrat_core::store::Store;
        use kuadrat_core::workloads::paths::{unit_path, Paths};
        use kuadrat_core::workloads::render::MANAGED_MARKER;
        use std::sync::Arc;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Store::open(&dir.path().join("k.db")).expect("store"));
        let paths = Paths::rooted(dir.path());
        let fsys = FakeFileSystem::new();
        fsys.insert(unit_path(&paths, "web"), &format!("{MANAGED_MARKER}\n"));
        let exec = FakeExecutor::new();
        let out = |stdout: &str| CommandOutput {
            status: 0,
            stdout: format!("{stdout}\n"),
            stderr: String::new(),
        };
        exec.expect_call("systemctl", &["is-active", "kuadrat-web"], out(state));
        exec.expect("systemctl", out(""));
        exec.expect("journalctl", out(""));
        let state = crate::state::AppState::new(
            Arc::new(exec),
            Arc::new(fsys),
            store.clone(),
            paths,
            crate::api::tests::test_token(),
        );
        (crate::api::router(state), store, dir)
    }

    #[tokio::test]
    async fn the_deployments_page_lists_deploys_across_apps() {
        let (app, store, _hub, _d) = harness_parts();
        register(&store, "web");
        let id = store.create_deploy("web").expect("create");
        let body = body_text(app.oneshot(get("/deploys")).await.expect("send")).await;
        assert!(body.contains(&format!("/deploy/{id}")), "{body}");
    }

    /// The summary polls only while the deploy runs; a finished one stops.
    #[tokio::test]
    async fn the_deploy_summary_polls_only_while_live() {
        let (app, store, _hub, _d) = harness_parts();
        let live = store.create_deploy("web").expect("create");
        let body = body_text(
            app.clone()
                .oneshot(get(&format!("/deploy/{live}/summary")))
                .await
                .expect("send"),
        )
        .await;
        assert!(body.contains("hx-trigger"), "{body}");

        store
            .finish_deploy(live, DeployStatus::Done, None)
            .expect("finish");
        let body = body_text(
            app.oneshot(get(&format!("/deploy/{live}/summary")))
                .await
                .expect("send"),
        )
        .await;
        assert!(!body.contains("hx-trigger"), "{body}");
    }

    #[test]
    fn epoch_secs_reads_the_store_timestamp() {
        assert_eq!(super::epoch_secs("1970-01-01 00:00:00"), Some(0));
        assert_eq!(super::epoch_secs("2000-03-01 00:00:00"), Some(951_868_800));
        assert_eq!(
            super::epoch_secs("2026-12-08 01:02:03"),
            Some(1_796_691_723)
        );
        assert_eq!(super::epoch_secs("nonsense"), None);
    }

    /// Every log state renders inside the console card — an empty console is
    /// still a console.
    #[tokio::test]
    async fn the_log_section_lives_inside_the_console_card() {
        let (app, store, _hub, _d) = harness_with_journal(vec![]);
        register(&store, "web");
        let body = body_text(app.oneshot(get("/app/web")).await.expect("send")).await;
        let console = body
            .split(r#"class="console""#)
            .nth(1)
            .expect("console card");
        assert!(console.contains(r#"id="log-empty""#), "{body}");
    }

    /// The timeline is a polite live region only while the deploy is live —
    /// a finished timeline must not announce itself.
    #[tokio::test]
    async fn the_timeline_is_a_live_region_only_while_live() {
        let (app, store, _hub, _d) = harness_parts();
        let live_id = store.create_deploy("web").expect("create");
        let body = body_text(
            app.clone()
                .oneshot(get(&format!("/deploy/{live_id}")))
                .await
                .expect("send"),
        )
        .await;
        assert!(body.contains("aria-live"), "{body}");

        let done_id = store.create_deploy("web").expect("create");
        store
            .finish_deploy(done_id, DeployStatus::Done, None)
            .expect("finish");
        let body = body_text(
            app.oneshot(get(&format!("/deploy/{done_id}")))
                .await
                .expect("send"),
        )
        .await;
        assert!(!body.contains("aria-live"), "{body}");
    }
}

/// Sign-in and sign-out through the real router.
#[cfg(test)]
mod signin_tests {
    use crate::api::tests::{body_text, harness_parts, TEST_TOKEN};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::response::Response;
    use tower::ServiceExt;

    fn login_post(token: &str, site: &str) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri("/login")
            .header("host", "127.0.0.1:7457")
            .header("sec-fetch-site", site)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!("token={token}")))
            .expect("request")
    }

    fn set_cookie(res: &Response) -> Option<String> {
        res.headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    #[tokio::test]
    async fn a_good_token_sets_a_strict_http_only_cookie() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(login_post(TEST_TOKEN, "same-origin"))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers().get("location").and_then(|v| v.to_str().ok()),
            Some("/")
        );
        let cookie = set_cookie(&res).expect("cookie set");
        assert!(cookie.starts_with(&format!("kuadrat_session={TEST_TOKEN};")));
        assert!(cookie.contains("HttpOnly"), "{cookie}");
        assert!(cookie.contains("SameSite=Strict"), "{cookie}");
        assert!(cookie.contains("Path=/"), "{cookie}");
    }

    #[tokio::test]
    async fn a_wrong_token_sets_no_cookie_and_says_nothing_specific() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(login_post("not-the-token", "same-origin"))
            .await
            .expect("send");
        assert!(set_cookie(&res).is_none());
        let body = body_text(res).await;
        assert!(body.contains("Token not accepted."), "{body}");
        assert!(!body.contains("not-the-token"), "{body}");
    }

    #[tokio::test]
    async fn a_cross_site_login_is_refused() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(login_post(TEST_TOKEN, "cross-site"))
            .await
            .expect("send");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(set_cookie(&res).is_none());
    }

    #[tokio::test]
    async fn logout_expires_the_cookie() {
        let (app, _store, _hub, _d) = harness_parts();
        let req = Request::builder()
            .method("POST")
            .uri("/logout")
            .header("host", "127.0.0.1:7457")
            .header("origin", "http://127.0.0.1:7457")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(req).await.expect("send");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers().get("location").and_then(|v| v.to_str().ok()),
            Some("/login")
        );
        let cookie = set_cookie(&res).expect("cookie cleared");
        assert!(cookie.starts_with("kuadrat_session=;"), "{cookie}");
        assert!(cookie.contains("Max-Age=0"), "{cookie}");
    }

    /// Adblock cosmetic filters hide elements whose id or class contains
    /// these words — in the operator's browser, where no test would see it.
    #[tokio::test]
    async fn the_sign_in_page_has_a_password_field_and_no_adblock_bait() {
        let (app, _store, _hub, _d) = harness_parts();
        let req = Request::builder()
            .uri("/login")
            .header("host", "127.0.0.1:7457")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(req).await.expect("send");
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_text(res).await;
        assert!(body.contains(r#"form id="signin""#), "{body}");
        assert!(body.contains(r#"type="password""#), "{body}");
        assert!(
            body.contains(r#"autocomplete="current-password""#),
            "{body}"
        );
        assert!(!body.contains("signout"), "no sign-out before sign-in");
        for attr in body.split(['<', '>']).flat_map(|tag| {
            tag.split_whitespace()
                .filter(|a| a.starts_with("id=") || a.starts_with("class="))
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        }) {
            for bait in ["cookie", "consent", "banner", "popup"] {
                assert!(!attr.contains(bait), "{attr} contains {bait}");
            }
        }
    }

    #[tokio::test]
    async fn the_shell_offers_sign_out_once_signed_in() {
        let (app, _store, _hub, _d) = harness_parts();
        let res = app
            .oneshot(crate::api::tests::get("/"))
            .await
            .expect("send");
        let body = body_text(res).await;
        assert!(
            body.contains(r#"form id="signout" method="post" action="/logout""#),
            "{body}"
        );
    }
}
