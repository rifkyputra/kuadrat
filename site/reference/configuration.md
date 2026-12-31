---
title: kuadrat.json workload configuration
description: "Configure Kuadrat workloads: containers, environment variables, secrets, published ports, health checks, Caddy routes and systemd timers."
---

# Workload configuration

Put `kuadrat.json` beside the app's `Containerfile` or `Dockerfile`. Use ordinary
JSON: comments and trailing commas are not supported.

## Complete example

This is a non-routed worker spec. It needs a build file in the same Git checkout:

```json
{
  "name": "worker",
  "image": "",
  "command": null,
  "env": [["LOG_LEVEL", "info"]],
  "ports": [],
  "volumes": [],
  "secrets": [],
  "memory_max": "256M",
  "health_cmd": null,
  "restart_policy": "Always",
  "route": null,
  "tasks": []
}
```

```bash
sudo kuadrat deploy worker /srv/worker
```

Keep the required collection and scalar fields even when empty. `tasks` may be
omitted for compatibility with older specs. Nullable fields accept `null`.

## Fields

| Field | Type | Behavior |
| --- | --- | --- |
| `name` | string | Workload name. The `deploy` app argument overrides it. |
| `image` | string | Set by the build during deploy. Supply a real image for `apply`. |
| `command` | string array or null | Container command as argv, one argument per element. |
| `env` | array of string pairs | Non-secret environment variables: `[["KEY", "value"]]`. |
| `ports` | string array | Podman publish mappings, e.g. `"127.0.0.1:3000:3000"`. |
| `volumes` | string array | Host/container mounts, e.g. `"/srv/data:/data"`. |
| `secrets` | string array | Names of existing Podman secrets, never their values. |
| `memory_max` | string or null | systemd memory limit: `"256M"`, `"1.5G"` or `"50%"` of physical memory. Suffixes are uppercase; `"256m"` is rejected. |
| `health_cmd` | string or null | In-container health command; required when a route exists. |
| `restart_policy` | string | Exactly `"Always"`, `"OnFailure"` or `"No"`. |
| `route` | object or null | `{ "domain": "app.example.com", "port": 3000 }`; requires Caddy. |
| `tasks` | object array | Optional scheduled commands, described below. |

The spec is the source of truth. Generated unit files are derived artifacts, not
a second configuration surface; manual changes may be replaced by deployment.

## Names and validation

Names become lower-case filesystem/systemd-safe slugs. Every managed unit uses
the `kuadrat-` prefix. Prefer simple unique names such as `api` or `worker` rather
than relying on punctuation normalization.

Validation rejects names that produce empty slugs, line breaks in rendered fields,
routes without a health command, duplicate task slugs, blank schedules and empty
task commands. `%` is escaped when rendered to avoid systemd specifier expansion.
These checks do not make arbitrary app commands safe: a workload spec is trusted
operator input.

## Scheduled tasks

Add tasks to the same spec and deploy it:

```json
{
  "tasks": [
    {
      "name": "cleanup",
      "schedule": "daily",
      "command": ["python", "/app/cleanup.py"]
    }
  ]
}
```

This is a partial example: add it to a full workload spec. The command must exist
inside the app image. Schedules use **systemd `OnCalendar`**, not five-field cron.
For example, `"*-*-* 03:00:00"` uses the host's timezone unless the expression
specifies one. Inspect it with `systemd-analyze calendar` on the host.

Each run is a fresh container from the app image with its environment and named
secrets. It does not execute inside the app's running container. See
[operating timers](../guide/operations.md#scheduled-tasks).

## Related references

- [Routing and readiness](../guide/deployments.md#route-a-domain)
- [Managing secrets](../guide/operations.md#secrets)
- [Source schema](https://github.com/rifkyputra/kuadrat/blob/main/crates/core/src/spec.rs)
