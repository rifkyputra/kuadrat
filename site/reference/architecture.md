---
title: Podman Quadlet and systemd architecture
description: Understand how Kuadrat connects Podman Quadlet, systemd and Caddy. Review CLI, console and MCP boundaries and the limits of single-host deployment.
---

# Architecture and scope

Kuadrat is a deployment daemon for **one Linux host**. It turns an application
checkout into a managed service while leaving workload supervision to systemd.

## Runtime responsibilities

| Component | Owns |
| --- | --- |
| Kuadrat | Deployment stages, specs, history, compensation and app-level locking. |
| Podman | Image builds, containers and named secrets. |
| Quadlet | Container definitions translated into systemd services. |
| systemd | Workload supervision, resource limits, restart policies and timers. |
| journald | Workload logs. |
| Caddy | Domain reverse proxying and automatic TLS. |
| SQLite | Kuadrat's local deployment state. |

Kuadrat does not add a container engine daemon. It has its own small HTTP daemon
for the console/API; claiming that there is no daemon of any kind would be wrong.

## One engine, several surfaces

`kuadrat-core` is host-local and transport-agnostic. It does not open sockets or
accept a host parameter. Process execution, unit-file operations and events go
through explicit interfaces.

The CLI can call the core directly; `deploy` first tries the daemon so an active
console can track its deployment. The web console, HTTP API and signed push hooks
live in the daemon. MCP talks to that daemon rather than running a second deploy
path. The managed workload remains a normal `kuadrat-<slug>` systemd service.

A spec is the desired configuration; unit files are derived artifacts. Rollback
re-applies an earlier spec rather than comparing edited unit files.

## Scope

**Available in the alpha:** deployment with health checks and compensation,
Podman secrets, Caddy routing, an authenticated loopback console/API, journal
logs, crash reconciliation, signed GitHub/GitLab push hooks, systemd-timer tasks,
and six daemon-backed MCP tools.

**Not provided:** multi-host orchestration, multi-user roles, zero-downtime or
blue/green deployment, preview environments, metrics, application backups,
notification-provider integrations or autonomous approval of agent actions.
Current installation manages rootful system units; do not infer rootless product
support from Podman's own rootless capabilities.

Choose a mature deployment platform when its operational guarantees or ecosystem
matter more than Kuadrat's single-host model. Alpha status is a tradeoff, not a
production-readiness guarantee.

## Performance claims

The repository contains a [matched example benchmark](https://github.com/rifkyputra/kuadrat/tree/main/examples)
comparing supervisor memory with Docker. Those results are host-specific RSS
measurements, not an application-memory budget or a promise for every VPS. The
README records the method and limitations; this site does not add new benchmark claims.

## Design history

These repository documents explain decisions and historical implementation work.
They are not a substitute for the current user guide:

- [Podman Quadlet as runtime substrate](https://github.com/rifkyputra/kuadrat/blob/main/docs/adr/0001-podman-quadlet-as-runtime-substrate.md)
- [Transport-agnostic core](https://github.com/rifkyputra/kuadrat/blob/main/docs/adr/0002-transport-agnostic-core.md)
- [Design documents](https://github.com/rifkyputra/kuadrat/tree/main/docs/design)
- [Known gaps](https://github.com/rifkyputra/kuadrat/blob/main/docs/known-gaps.md)
- [Releases](https://github.com/rifkyputra/kuadrat/releases)

Kuadrat is open source under [Apache-2.0](https://github.com/rifkyputra/kuadrat/blob/main/LICENSE).
