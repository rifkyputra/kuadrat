---
title: CLI commands and Linux host paths
description: Find Kuadrat deployment, workload, secret, daemon and MCP commands, environment variables and managed file locations on a Linux host.
---

# CLI and host paths

Run `kuadrat --help` or `kuadrat <command> --help` for the installed version.
The references here describe v0.4.0. Commands that modify units, routes, secrets
or stored deployment state normally need root.

## Commands

| Command | Purpose |
| --- | --- |
| `deploy <app> <path> [--route domain:port] [--listen addr]` | Build a local checkout and run the complete deploy loop. |
| `build <path>` | Build an image only; print its reference. |
| `apply <file.json>` | Apply a workload spec directly; no build or Caddy routing. |
| `list` | List Kuadrat-managed workloads. |
| `status <name>` | Inspect a workload's current state. |
| `start <name>` | Start an installed workload without rebuilding. |
| `stop <name>` | Stop a workload until started or redeployed. |
| `restart <name>` | Restart an installed workload without rebuilding. |
| `remove <name>` | Remove a managed workload; use with care. |
| `secret set <name>` | Create or replace a Podman secret from stdin. |
| `secret ls` | List secret names. |
| `secret rm <name>` | Remove a Podman secret. |
| `reconcile` | Roll back abandoned in-progress deploys and release locks. |
| `serve [--listen addr]` | Run the loopback HTTP daemon, API, console and event streams. |
| `mcp [--listen addr]` | Serve MCP over stdio, backed by the running HTTP daemon. |

Power operations (`start`, `stop`, `restart`) are refused while the app has a
deploy in progress. `build` derives its tag from the directory name; `deploy`
uses the explicit app name, so their image tags can differ.

`serve`, `deploy` and `mcp` default to **127.0.0.1:7457** for the daemon address.
When changing it, pass the same `--listen` to the daemon and its clients. MCP's
`--listen` names the HTTP daemon it connects to; MCP itself remains stdio.

## Host paths

| Path | Contents |
| --- | --- |
| `/usr/local/bin/kuadrat` | Installed binary. |
| `/etc/systemd/system/kuadrat.service` | The daemon service installed by the installer. |
| `/etc/containers/systemd/kuadrat-<slug>.container` | Managed Quadlet workload definitions. |
| `/var/lib/kuadrat/kuadrat.db` | Specs, deployment history, stage state, locks and events. |
| `/var/lib/kuadrat/api-token` | Daemon credential, mode 0600. |
| `/etc/caddy/kuadrat.d/<slug>.caddy` | Generated Caddy route fragment. |

`kuadrat --root <directory> <command>` reroots generated units, database, route
fragments and token paths. It is useful for controlled testing, but is **not a
sandbox or dry-run flag**: commands can still invoke host processes. Do not run
real deployment commands on a host you are not prepared to modify.

Kuadrat refuses to overwrite foreign unit files. Managed units have a
`# kuadrat-managed: true` marker as well as the `kuadrat-` naming prefix.

## Environment variables

| Variable | Used by | Meaning |
| --- | --- | --- |
| `KUADRAT_VERSION` | Download installer | Release tag to install; defaults to latest. |
| `KUADRAT_TOKEN_FILE` | CLI / MCP clients | Path to a readable API-token file. |
| `KUADRAT_HOOK_SECRET_FILE` | Daemon | File containing the inbound GitHub/GitLab hook secret. |
| `KUADRAT_HOOK_SECRET` | Daemon | Inbound hook secret directly; prefer the file form. |
| `KUADRAT_WEBHOOK_URL_FILE` | Daemon | File containing an outbound event-webhook URL. |
| `KUADRAT_WEBHOOK_URL` | Daemon | Outbound webhook URL directly; prefer the file form. |

The file form takes precedence for hook configuration. Keep files private and
restart the daemon after changing its startup environment. `KUADRAT_TOKEN_FILE`
is a client override; it does not relocate the daemon's own token file.

See [console security](../guide/console.md) for credentials and
[automation](../guide/automation.md) for hook setup.
