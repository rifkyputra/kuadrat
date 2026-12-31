<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="kuadrat — Podman Quadlet deployment daemon for a single host" src="docs/assets/banner-dark.svg" width="100%" />
</picture>

# kuadrat

[![release](https://img.shields.io/github/v/release/rifkyputra/kuadrat)](https://github.com/rifkyputra/kuadrat/releases/latest)
[![CI](https://github.com/rifkyputra/kuadrat/actions/workflows/ci.yml/badge.svg)](https://github.com/rifkyputra/kuadrat/actions/workflows/ci.yml)
[![license](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

**Git repo to a running service with TLS, on one Linux host, without a container daemon.**

kuadrat is a deploy loop for [Podman Quadlet](https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html):
it builds your app, turns it into a native systemd unit, routes it through Caddy with automatic
TLS, health-checks it, and rolls back if anything fails. systemd stays the only supervisor.
Think Dokku or Coolify, minus Docker.

```bash
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/get.sh | sudo bash
sudo kuadrat deploy myapp /srv/myapp --route myapp.example.com:3000
# /srv/myapp: a repo with a Containerfile + kuadrat.json. Done → https://myapp.example.com
```

![Deploying an app from the kuadrat console: the deploy timeline goes from detect to healthcheck live, then the dashboard shows three apps running](docs/assets/demo.gif)

Static binaries for x86_64 and aarch64. Needs Podman 4.4+, systemd (cgroups v2), and Caddy for routing.
[Website](https://rifkyputra.github.io/kuadrat/) ·
[Your first deploy →](https://rifkyputra.github.io/kuadrat/guide/getting-started.html) ·
[Documentation](https://rifkyputra.github.io/kuadrat/guide/getting-started.html)

> **Status: alpha.** The deploy loop, rollback, secrets, routing, crash recovery, web console,
> push-to-deploy, scheduled tasks and the MCP surface all work and are covered by ~420 tests.
> The daemon binds loopback only and every non-hook route needs its API token
> ([Signing in](#signing-in)). Reach it over an SSH tunnel or a VPN.

## Why

Deploying an app to one server usually means a Kubernetes-shaped stack that costs more RAM than
the app, or a Docker-based PaaS that runs a daemon and a second supervisor next to systemd.
Podman Quadlet removes the daemon (containers become systemd units), but nothing wraps it in a
deploy loop. kuadrat is that layer.

| Supervisor memory, same app | Docker | kuadrat |
|---|---|---|
| **Before any container** | **140.3 MB** (`dockerd` + `containerd`) | **0** (systemd is already running) |
| **Per container** | **19.3 MB** | **2.5 MB** (`conmon`) |
| **Ten containers** | **334 MB** | **25 MB** |

On a 1 GB VPS, Docker's fixed cost alone is 14% of the machine. Throughput: no difference, and
that is the honest result.

<details>
<summary>How this was measured, and the caveats</summary>

[`examples/`](examples/) ships the same app twice, once as a kuadrat deployment and once as a
Docker Compose service, with a **byte-identical** `app.py` and base image, plus
[`examples/bench.py`](examples/bench.py) to measure both. Supervisor processes only, not the app
itself. Ubuntu 24.04, 2 cores, Docker 29.1.3 vs Podman 4.9.3.

Docker runs *two* `docker-proxy` processes per published port (one per address family), while
`conmon` is the only per-container process on the Quadlet side.

One run suggested kuadrat had higher throughput; it did not reproduce, and bypassing `docker-proxy`
by hitting the container IP directly was no faster. Both runtimes start the same process under
the same kernel.

Memory is **RSS, not PSS** (`smaps_rollup` is unreadable for root-owned processes without
`sudo`), which double-counts shared pages and so *inflates* the multi-process side: the direction
is not in doubt, but the ratio would shrink. The host was also running ~16 other Docker
containers, so `dockerd`'s working set is larger than on a clean host; the per-container figures
are matched by container id and port and are unaffected. Full method in
[`examples/hello-py-docker/README.md`](examples/hello-py-docker/README.md).

</details>

### vs. the alternatives

| | kuadrat | Dokku / Coolify / CapRover | Kamal |
|---|---|---|---|
| Runtime | Podman Quadlet, systemd units | Docker daemon | Docker daemon |
| Supervisor | systemd only | Docker + systemd | Docker + systemd |
| Scope | one host | one host (Coolify, CapRover: several) | many hosts over SSH |
| Agent interface | MCP over stdio | none | none |
| Maturity | alpha | mature | mature |

Pick a mature tool if you need multi-user auth, a plugin ecosystem or multi-host today. Pick
kuadrat if you want the smallest moving parts on a single VPS and already trust systemd.

## What it does

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/deploy-loop-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/deploy-loop-light.svg" />
  <img alt="kuadrat deploy state machine: Detect → Build → Secrets → Apply → Route → Healthcheck → Done (or RolledBack on failure)" src="docs/assets/deploy-loop-dark.svg" width="100%" />
</picture>

- **Deploy loop** — detect stack, build, render a `.container` unit, route through Caddy with
  automatic TLS, healthcheck, roll back on failure
- **Secrets** — `podman secret` management; specs carry names, never values
- **Logs** — journald reads scoped to a unit, streamable live as JSON for an API client
- **Web UI** — an operator console: fleet status at a glance, live deploy timelines, a real log
  console with live following, dark and light, keyboard-accessible — one plain stylesheet, no
  build step, no framework
- **Push to deploy** — a `git push` to GitHub or GitLab redeploys the app through a signed
  webhook; a failed hook lands in the deploy timeline, not a void
- **Scheduled tasks** — spec-declared commands on systemd timers, each run a fresh container
  from the app's image; results live in `systemctl list-timers` and the journal
- **MCP surface** — `kuadrat mcp` speaks MCP over stdio: an agent can list apps, deploy, watch a
  deploy's stages, tail a journal, and reconcile after a crash. Deliberately no `remove` and no
  secrets — it proposes, a human approves the irreversible
- **Events** — typed and subscribable; kuadrat emits, subscribers deliver

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/console-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/console-light.png" />
  <img alt="The kuadrat operator console: three apps running, each with its last deploy" src="docs/assets/console-dark.png" width="100%" />
</picture>

## Guide

Everything below works against the current code. Commands that write units, secrets, or Caddy
fragments touch `/etc` and `/var/lib`, so they need **root**.

### Install

Two ways in, one way out — `scripts/install.sh` is the single entry point for
install, upgrade, and uninstall, and it is idempotent by construction
(re-running with a newer binary in place is the upgrade). It places the
binary at `/usr/local/bin`, writes the shipped `packaging/kuadrat.service`, and
enables + starts the daemon.

**One line** (static binary for x86_64 or aarch64, SHA256-verified):

```bash
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/get.sh | sudo bash
# pin a version: … | sudo KUADRAT_VERSION=v0.4.0 bash
```

`get.sh` downloads `kuadrat-<arch>-unknown-linux-musl.tar.gz` from the latest
GitHub release, checks it against `SHA256SUMS`, and runs the bundled
`install.sh`.

**From source:**

```bash
git clone https://github.com/rifkyputra/kuadrat.git && cd kuadrat
sudo make install        # builds the release binary, then installs and starts the service
```

**Upgrade:** re-run the one-line installer, or pull + `sudo make install`
from a checkout — the unit is rewritten and the
service restarts onto the new binary. `kuadrat --version` prints the running
version.

**Uninstall:**

```bash
sudo make uninstall      # or: sudo bash scripts/install.sh --uninstall
# without a checkout:
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/install.sh | sudo bash -s -- --uninstall
```

Needs Podman 4.4+, systemd on cgroups v2, and `git`. Caddy is only required if
you route an app (see [Routing](#routing-an-app)).

### Your first deploy

An app is a **local repo with a Containerfile** (or Dockerfile) plus a `kuadrat.json` describing
how it should run. kuadrat never clones — you or CI put the code on the host.

```jsonc
// ~/apps/worker/kuadrat.json
{
  "name": "worker",              // overwritten by the app argument; keep them the same
  "image": "",                   // ignored on deploy — the build fills it in
  "command": null,
  "env": [["LOG_LEVEL", "info"]],
  "ports": [],
  "volumes": [],
  "secrets": [],
  "memory_max": "256M",
  "health_cmd": null,
  "restart_policy": "Always",
  "route": null
}
```

```bash
sudo kuadrat deploy worker ~/apps/worker
```

That runs Detect → Build → Secrets → Apply → Route → Healthcheck. It prints the outcome and
**exits non-zero on anything but `Done`**, so CI can gate on it. With `route: null` the Route stage
is a no-op and Caddy is never called; with no `health_cmd`, the
service must instead stay up for 10 seconds without restarting.

Then:

```bash
kuadrat list                      # kuadrat-managed workloads
kuadrat status worker             # Running / Stopped / Failed / Not installed / Unknown
journalctl -u kuadrat-worker -f   # logs — it's a normal systemd unit
sudo kuadrat restart worker       # also start / stop — no rebuild, refused mid-deploy
sudo kuadrat remove worker
```

Every artefact carries the `kuadrat-` prefix, so `worker` becomes the unit `kuadrat-worker` and
can never collide with a hand-written `worker.container` or the host's own `worker.service`.

**Where the spec comes from**, in order: `kuadrat.json` in the repo → the spec stored from the app's
last deploy → error. The `app` argument always wins over the spec's `name` field, and `--route`
always wins over the spec's `route`. So a redeploy after an edit is just `kuadrat deploy worker
~/apps/worker` again; the image is rebuilt and tagged
`localhost/kuadrat-worker:<git-sha>-<image-id>`. The app restarts when its image, its spec or the
value of one of its secrets changed, and keeps running untouched when none did. After a successful
deploy, all but the app's three newest images are removed; one in use never is.

### Routing an app

A route is a domain reverse-proxied to a container port, served by Caddy with automatic TLS.

```bash
sudo kuadrat deploy web ~/apps/web --route example.com:3000
```

Two prerequisites, both one-time:

1. **Caddy is installed and running.** kuadrat writes `/etc/caddy/kuadrat.d/<slug>.caddy` and runs
   `systemctl reload caddy`; it does not manage Caddy's lifecycle.
2. **Your Caddyfile imports the fragments** — add `import kuadrat.d/*.caddy`. Without that line the
   fragment lands on disk and serves nothing.

A routed spec **must** set `health_cmd`; `validate()` rejects a route without one. Public traffic
must not reach something with no readiness signal:

```jsonc
"health_cmd": "curl -fsS http://localhost:3000/health",
"route": { "domain": "example.com", "port": 3000 }
```

### Secrets

Specs carry secret **names**; values live in `podman secret` and never appear in a spec, a unit
file, or argv. Values are read from stdin only — argv is world-readable via `ps`.

```bash
printf '%s' "$TOKEN" | sudo kuadrat secret set api-token
kuadrat secret ls
sudo kuadrat secret rm api-token
```

Reference it by name in the spec (`"secrets": ["api-token"]`) and the Secrets stage fails the
deploy up front if a named secret is missing — so a deploy fails safe rather than serving
half-configured.

### When a deploy fails

Failure triggers compensation in reverse from the stage that failed, and the outcome is
`RolledBack`. A failure at Detect, Build, or Secrets touched nothing on the host — the old version
is still serving. A failure at Apply re-applies the previously deployed spec, or removes the unit
if this was the app's first deploy. A failure at Route or Healthcheck unwinds the route first, then
the unit. The outcome is `Failed` only when compensation *itself* fails — that one wants a look.

If the host dies mid-deploy, the app is left locked and `in_progress` in the store. Recover it:

```bash
sudo kuadrat reconcile
```

It rolls back anything still in flight and releases the lock. Idempotent — safe to run on every
boot, and the natural thing to wire into a `kuadrat-reconcile.service` with
`After=network-online.target`.

### Where things live

| Path | What | Override |
|---|---|---|
| `/etc/containers/systemd/kuadrat-<slug>.container` | the generated Quadlet unit | `--root <dir>` |
| `/var/lib/kuadrat/kuadrat.db` | SQLite: specs, deploy history, stage, locks, events | `--root <dir>` |
| `/etc/caddy/kuadrat.d/<slug>.caddy` | the Caddy fragment | `--root <dir>` |
| `/var/lib/kuadrat/api-token` | the daemon's API token (mode 0600, created on first start) | `--root <dir>`, or `KUADRAT_TOKEN_FILE` for clients |

`--root <dir>` relocates all of them under one directory — for dry runs and testing without touching
the real host. kuadrat only ever overwrites files it owns: units carry a `# kuadrat-managed: true`
marker, and a foreign file at a target path is refused, never clobbered.

### Spec reference

| Field | Type | Notes |
|---|---|---|
| `name` | string | overwritten by the `app` argument on deploy |
| `image` | string | ignored on deploy (the build sets it); used by `kuadrat apply` |
| `command` | string[] \| null | argv; each element is one argument |
| `env` | [string, string][] | rendered as `Environment=` |
| `ports` | string[] | `"host:container"` |
| `volumes` | string[] | `"host:container"` |
| `secrets` | string[] | podman secret **names** only |
| `memory_max` | string \| null | a systemd size: `"256M"`, `"1.5G"`, `"50%"` of RAM. Suffixes are uppercase; `"256m"` is rejected |
| `health_cmd` | string \| null | **required** when `route` is set |
| `restart_policy` | `"Always"` \| `"OnFailure"` \| `"No"` | |
| `route` | `{domain, port}` \| null | needs Caddy |
| `tasks` | `{name, schedule, command}[]` | systemd timers; `schedule` is an `OnCalendar` expression (`daily`, `*-*-* 03:00:00`), `command` runs in a fresh container from the app's image with its env and secrets |

Newlines and carriage returns are rejected in every rendered field — a `\n` in an env value would
otherwise inject directives (`Secret=`, `User=`) nobody wrote. `%` is escaped so systemd does not
expand it as a specifier.

### Commands

| Command | What |
|---|---|
| `deploy <app> <path> [--route domain:port]` | the full loop: build from a local repo and run it |
| `build <path>` | build and tag the image only; prints the reference |
| `apply <file.json>` | apply a spec directly — no build, no route |
| `remove <name>` / `status <name>` / `list` | manage applied workloads |
| `secret set\|ls\|rm <name>` | podman secrets; values via stdin |
| `reconcile` | roll back deploys left in flight by a crash |
| `serve [--listen addr]` | run the HTTP daemon: API, web UI, event stream. Loopback only |
| `mcp [--listen addr]` | speak MCP over stdio for an agent; requires a running daemon |

### Signing in

The daemon creates one API token on first start at `/var/lib/kuadrat/api-token` (root-only,
mode 0600). Every route except the push-to-deploy hooks, the static assets and the sign-in page
needs it — including reads, because logs and specs can carry secrets.

- **Browser:** open the console, paste the token into the sign-in page, and it sets an
  `HttpOnly; SameSite=Strict` session cookie. Get the token on the host with
  `sudo cat /var/lib/kuadrat/api-token`. Sign out from the sidebar. Form posts from any other
  origin (including another app on `localhost:<port>`) are refused.
- **CLI and MCP:** `kuadrat deploy` and `kuadrat mcp` read the token file and send it to curl on
  stdin, never on argv. Run them as root, or point a non-root client at a readable copy with
  `KUADRAT_TOKEN_FILE=/path/to/copy`. A missing or stale token is reported as a refusal (the CLI
  never falls back to a local deploy while a daemon answers), and `kuadrat mcp` reports it once
  at startup.
- **Scripts:** `Authorization: Bearer <token>`. Keep it off argv:
  `printf 'Authorization: Bearer %s\n' "$(sudo cat /var/lib/kuadrat/api-token)" | curl -H @- http://127.0.0.1:7457/api/apps`.
- **Rotation:** `sudo rm /var/lib/kuadrat/api-token && sudo systemctl restart kuadrat`. This
  signs out every browser and invalidates every copy.

Requests whose `Host` is not a loopback address or `localhost` (any port, so an SSH tunnel works)
are refused, which stops DNS-rebinding pages from reading or writing through the daemon.

### The MCP surface

`kuadrat mcp` is how an agent operates this host: an MCP client spawns it and gets six tools —
`list_apps`, `get_app`, `deploy`, `get_deploy`, `tail_logs`, `reconcile`. It talks to the daemon
over loopback and refuses to start without one, so an agent can never run a deploy the daemon's
timeline does not contain. `deploy` returns its `deploy_id` immediately; the agent polls
`get_deploy`. Register it with Claude Code:

```bash
claude mcp add kuadrat -- kuadrat mcp
```

Deliberately absent: `remove` (the one irreversible operation — a human runs it), the secret
commands (values are stdin-only by construction, a property a JSON tool call cannot provide), and
live log following (a tool call is request/response; `tail_logs` is the bounded snapshot an agent
can read in one turn). It answers both current MCP clients (per-request versioning,
`server/discover`) and older handshake-based ones (`initialize`).

### Push to deploy

A `git push` can redeploy an app: GitHub and GitLab POST to the daemon, kuadrat verifies the
delivery, resets the host repo to the pushed commit, and runs the same deploy the button runs.

1. **Configure the shared secret** (the routes answer 404 until one exists). Same file-over-env
   reasoning as the outbound webhook:

| Variable | Value |
|---|---|
| `KUADRAT_HOOK_SECRET` | the secret directly |
| `KUADRAT_HOOK_SECRET_FILE` | path to a file containing it |

2. **Expose the hook routes.** The daemon stays loopback-only; the signature is the
   authentication, so exposure is one Caddy block (or an SSH/Cloudflare tunnel):

```caddy
hooks.example.com {
    reverse_proxy 127.0.0.1:7457
}
```

3. **Point the forge at the app's route** with the same secret:
   GitHub → `https://hooks.example.com/hooks/github/<app>` (secret in the webhook's Secret
   field, `application/json` payload); GitLab → `https://hooks.example.com/hooks/gitlab/<app>`
   (Secret token field).

Only a push to the branch the host repo has checked out deploys; anything else — another
branch, a tag, a delivery during an in-flight deploy — is answered `200 {"ignored": <why>}` so
the forge never marks the hook broken. The checkout is `reset --hard` to the pushed commit:
a push-to-deploy working copy is a deployment surface, not a workspace. Failures (bad branch
read, fetch, reset) are recorded in the app's deploy timeline where an operator will look.

### The webhook

`kuadrat serve` can POST a JSON message to a webhook whenever a deploy reaches a terminal outcome
(`Done`, `RolledBack`, `Failed`) or a stage fails — not every event, just the ones worth a line in
chat.

Configure it with one of:

| Variable | Value |
|---|---|
| `KUADRAT_WEBHOOK_URL` | the URL directly |
| `KUADRAT_WEBHOOK_URL_FILE` | path to a file containing the URL |

A webhook URL carries its token in its path, so prefer `KUADRAT_WEBHOOK_URL_FILE`: a systemd
`Environment=` line is readable by anyone who can run `systemctl show`, but a file loaded through
`LoadCredential=`, or via `EnvironmentFile=` as in `packaging/kuadrat.service`, is not. Neither
variable, nor the URL itself, ever reaches argv — see `crates/daemon/src/webhook.rs`.

## Architecture

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/architecture-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/architecture-light.svg" />
  <img alt="kuadrat single-host architecture: CLI, Web Console, Push Hooks, and MCP over kuadrat-core, SQLite, Podman Quadlet, systemd, and Caddy" src="docs/assets/architecture-dark.svg" width="100%" />
</picture>

## Design principles

- **systemd is the orchestrator.** kuadrat renders restart policies and timers, but runs no
  supervisor or scheduler of its own — systemd already does. Adding a second one is the problem,
  not the solution.
- **The spec is the source of truth.** Unit files are derived artifacts kuadrat owns and may
  overwrite. Rollback is re-applying a previous spec, not diffing files.
- **The core never touches the network.** `kuadrat-core` manipulates the local filesystem,
  systemd, and podman, and knows nothing about hosts. Everything network-facing lives in the
  daemon. See [ADR-0002](docs/adr/0002-transport-agnostic-core.md).
- **Emit events, don't deliver them.** No notification providers, no chat integrations.
  Dedupe and delivery belong to the subscriber.

## Scope

**v1:** deploy loop, secrets, logs, web UI, MCP surface, event stream, signed GitHub/GitLab
push-to-deploy hooks, and spec-declared scheduled tasks on systemd timers.

**Not in v1:** multi-host orchestration, blue/green deploys, notification delivery, metrics,
backups, preview deployments, or autonomous agent action.

## Requirements

**Podman 4.4+** (when Quadlet landed), systemd with **cgroups v2**, and Caddy. Validated on
Podman 4.9.3 / Ubuntu 24.04. Podman 6 removed cgroups v1, CNI, `slirp4netns`, and BoltDB — kuadrat
targets the modern stack, so hosts still on cgroups v1 defaults are unsupported.

The daemon binds loopback only (`kuadrat serve --listen 127.0.0.1:7457` by default) — reaching the
UI from elsewhere is the operator's job via SSH tunnel or VPN. Every non-hook route requires the
API token; see [Signing in](#signing-in).

## Documentation

The [public user guide](https://rifkyputra.github.io/kuadrat/guide/getting-started.html)
covers installation, deployments, console security, operations, automation and the
configuration reference. The documents below preserve the design history.

| Document | What |
|---|---|
| [Phase 1 design](docs/design/2026-08-10-design.md) | Architecture, components, data flow, error handling, testing |
| [Phase 2 design](docs/design/2026-08-10-phase-2-deploy-loop.md) | The deploy loop: state machine, gateway, secrets, store, events |
| [Phase 3 design](docs/design/2026-08-11-phase-3-daemon-and-surfaces.md) | The daemon: HTTP API, SSE, htmx UI, logs, webhook |
| [Phase 4 design](docs/design/2026-08-11-phase-4-live-logs.md) | The streaming seam and live log tailing |
| [Phase 5 design](docs/design/2026-08-13-phase-5-mcp-surface.md) | The daemon-backed MCP agent surface |
| [Phase 6 design](docs/design/2026-08-18-phase-6-push-and-timers.md) | Signed push-to-deploy hooks and systemd-native scheduled tasks |
| [Examples](examples/) | A runnable app, its Docker equivalent, and the runtime benchmark |
| [Plans](docs/plans/) | Per-gate implementation plans, task by task |
| [Known gaps](docs/known-gaps.md) | Deferred findings, acceptance records, what to re-read before which phase |
| [ADRs](docs/adr/) | Decisions and their reasoning |

### Develop the documentation site

The VitePress site is isolated in `site/`; Node.js 22+ and npm are needed only for
the website, not for Kuadrat. Existing `docs/assets/` files are its public assets.

```bash
npm ci --prefix site
npm run dev --prefix site
npm test --prefix site
npm run build --prefix site
npm run preview --prefix site
```

Open the URL printed by the command with the `/kuadrat/` base path. Builds fail on
dead documentation links. SEO metadata lives in the VitePress page-data hook so
canonical URLs, social tags and JSON-LD also update during client-side navigation.
`npm test` builds the site and checks the metadata contract and generated noindex 404.
`.github/workflows/pages.yml` tests and builds pull requests, then deploys the static
site to GitHub Pages only from `main`.

## Prior art

[quadit](https://crates.io/crates/quadit) (GitOps for Quadlet),
[quadletman](https://github.com/mikkovihonen/quadletman) (web UI),
[podlet](https://github.com/containers/podlet) (one-shot compose conversion),
Cockpit (Quadlet management in a web console), and the Docker-only PaaS family
(Dokku, Kamal, Coolify, CapRover).

The unoccupied combination is deploy loop + gateway/TLS + agent surface on Quadlet.

## License

Apache-2.0
