---
title: Podman deployments, Caddy routing and rollback
description: Run the Kuadrat deploy loop, route domains with Caddy TLS, configure health checks and recover failed Podman Quadlet deployments.
---

# Deployments and routing

A deployment uses a local Git checkout and a workload spec. The same engine powers
the CLI, web console, signed push hooks and MCP.

## What a deploy does

**Detect → Build → Secrets → Apply → Route → Healthcheck**

Kuadrat detects the build file, builds an image, checks named secrets, applies a
Quadlet unit, updates the Caddy route if present, and checks health. systemd
supervises the running workload after deployment.

```bash
sudo kuadrat deploy myapp /srv/myapp
```

The image is tagged `localhost/kuadrat-myapp:<git-sha>-<image-id>`. The spec comes from
`kuadrat.json` in that directory, falling back to the stored spec from the last
deploy. With neither, the deploy fails. The app argument overrides `name`, the build
sets `image`, and `--route` overrides a route in the spec.

A redeploy restarts the app when its image, its spec or the value of one of its
secrets changed. If none did, the running container is left alone.

After a successful deploy, Kuadrat removes all but the three newest images of that
app. It never removes an image that a container uses, or another app's.

Use a committed, intentional checkout. Uncommitted changes are built and deployed
too; the image ID in the tag then differs, but the commit in it does not say so.

## Route a domain

Before routing an app:

1. Point the domain's DNS at the server and allow the traffic Caddy needs for HTTP/HTTPS.
2. Install and run Caddy. Kuadrat does not manage Caddy's lifecycle.
3. Import Kuadrat's generated fragments from your Caddyfile:

```text
import kuadrat.d/*.caddy
```

Kuadrat writes `/etc/caddy/kuadrat.d/<slug>.caddy` and reloads Caddy. Keep the main
Caddyfile under your control; a generated fragment has no effect without the import.

### Add a health command

A routed spec **requires `health_cmd`**. The command must exist and run successfully
inside your container. For the Python example, update these fields in `kuadrat.json`:

```json
{
  "ports": ["127.0.0.1:7654:7654"],
  "health_cmd": "python -c \"import urllib.request; urllib.request.urlopen('http://127.0.0.1:7654/healthz')\"",
  "route": { "domain": "hello.example.com", "port": 7654 }
}
```

This is a **partial spec**: keep all other fields from the example. Replace
`hello.example.com` with a domain you control. The route port is the host-side
loopback port Caddy can reach; keep it consistent with the port mapping.

```bash
sudo kuadrat deploy hello /srv/kuadrat/examples/hello-py
```

Alternatively, after setting the health command and port mapping:

```bash
sudo kuadrat deploy hello /srv/kuadrat/examples/hello-py --route hello.example.com:7654
```

Caddy handles TLS for the configured domain. With `route: null`, Kuadrat skips
routing and does not call Caddy. With `health_cmd: null`, the health stage requires
the service to stay up for 10 seconds without restarting; that catches an app that
crashes on start, but it is not an application-level test.

## Understand outcomes

| Outcome | Meaning | Next action |
| --- | --- | --- |
| `Done` | Every stage completed successfully. | Check the app and continue operating it. |
| `RolledBack` | A stage failed and compensation completed. | Read the failed stage, fix the cause, then redeploy. |
| `Failed` | Compensation itself failed. | Inspect the host, units and route before retrying. |

The CLI exits non-zero for any outcome other than `Done`.

Failure at Detect, Build or Secrets leaves the previous deployment serving. Apply
failure restores the previous spec, or removes the new unit on a first deploy.
Route and Healthcheck failures unwind the route and then the unit.

::: warning Rollback has a boundary
Compensation restores managed deployment state. It does not undo database
migrations, application writes or external side effects. Keep an independent data
backup and migration strategy. Kuadrat does not promise zero-downtime deployment.
:::

## Recover after a crash

A host or daemon crash can leave a deploy marked in progress and its app locked.
After inspecting the situation, recover with:

```bash
sudo kuadrat reconcile
```

Reconciliation rolls back abandoned in-flight deployments and releases their locks.
It is idempotent. Do not use it to interfere with a deployment that is still running.

Use the console's deployment timeline, `systemctl status kuadrat-myapp` and
`journalctl -u kuadrat-myapp` to inspect failures. See [operations](./operations.md).
