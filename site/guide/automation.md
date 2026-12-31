---
title: GitHub webhooks, GitLab hooks and MCP
description: Automate Kuadrat deployments with signed GitHub or GitLab webhooks. Configure deployment events and connect agents through the MCP interface.
---

# Automation and MCP

Automation uses the same deployment engine as a manual deploy. It does not change
Kuadrat's single-host scope or remove the need for operator approval.

## Push to deploy

Deploy or register an app whose local repository has the intended branch checked
out and a working `origin` remote. The daemon must be able to fetch that remote
non-interactively; keep Git credentials in the host's approved credential store.

::: danger Deployment checkouts are disposable
An accepted push fetches and **resets the host checkout to the pushed commit**.
Uncommitted work can be lost. Use a dedicated deployment checkout, never a development
workspace. If multiple apps share one Git checkout, a reset affects that entire checkout.
:::

### Configure the hook secret

Create a strong shared secret in a private file on the host. Do not put its value
in the service unit or command arguments. Configure the daemon through a systemd
override (`sudo systemctl edit kuadrat`), pointing at that file:

```ini
[Service]
Environment=KUADRAT_HOOK_SECRET_FILE=/etc/kuadrat/hook-secret
```

The example path must exist, be readable by the daemon and not by other users.
Then reload systemd and restart the daemon when no deploy is active:

```bash
sudo systemctl daemon-reload
sudo systemctl restart kuadrat
```

`KUADRAT_HOOK_SECRET` can supply the value directly, and wins if both are set. Prefer
the file: `systemctl show` reveals an `Environment=` value to any local user. Without a configured secret the hook routes return 404.

### Expose only the hooks

Keep the daemon loopback-only. If using Caddy, publish just the two hook paths on
a domain you control, not the API or console:

```text
hooks.example.com {
    @push path /hooks/github/* /hooks/gitlab/*
    handle @push {
        reverse_proxy 127.0.0.1:7457
    }
    handle {
        respond 404
    }
}
```

For app `myapp`, configure push events on your forge:

| Forge | URL | Authentication |
| --- | --- | --- |
| GitHub | `https://hooks.example.com/hooks/github/myapp` | Webhook Secret field, `application/json`; HMAC-SHA256 body signature. |
| GitLab | `https://hooks.example.com/hooks/gitlab/myapp` | Secret token field; shared token sent over HTTPS. |

Use the same secret on the host and forge. Only a push to the host checkout's
current branch deploys. Tags, deletions, other branches and deliveries during an
in-flight deploy are ignored with a reason. Fetch/reset failures are recorded in
the app's deployment timeline. An HTTP success does not necessarily mean a deploy
started; inspect the response and timeline.

## Outbound deployment events

The daemon can POST JSON to a webhook for terminal deployment outcomes (`Done`,
`RolledBack`, `Failed`) and failed stages. Set `KUADRAT_WEBHOOK_URL_FILE` to a private
file containing the destination URL, then restart the daemon.

Prefer a file because webhook URLs often contain credentials. The file form takes
precedence over `KUADRAT_WEBHOOK_URL`. Kuadrat emits events; provider-specific
notification formatting, delivery policy and deduplication belong to the receiver.

## MCP tools

`kuadrat mcp` speaks MCP over **stdio** and calls the authenticated loopback daemon.
It refuses to start when the daemon is unavailable or its credential cannot be used.
First arrange a private token file readable by the MCP process; see
[client credentials](./console.md#cli-and-mcp-clients).

Register a local server with Claude Code:

```bash
claude mcp add kuadrat -- kuadrat mcp
```

Configure `KUADRAT_TOKEN_FILE` in the MCP process's environment if it cannot read
the default root-only token file. Run the MCP process on the Kuadrat host, or
provide an explicitly configured tunnel and credential; registering the command
on a different computer does not automatically connect it to the server.

| Tool | Purpose |
| --- | --- |
| `list_apps` | List registered apps. |
| `get_app` | Read an app's details. |
| `deploy` | Start a deploy and return its `deploy_id`. |
| `get_deploy` | Inspect progress and terminal outcome for a deploy. |
| `tail_logs` | Read a bounded snapshot of app logs. |
| `reconcile` | Recover abandoned in-flight deployments. |

The client polls `get_deploy` after starting a deploy. Tool results are not proof
of application correctness; inspect health and the actual service.

There is deliberately no `remove`, secret-value management or indefinite live-log
stream in the MCP surface. Configure approval in your agent client for mutating
tools. Kuadrat does not impose a separate human-approval prompt inside those tools.
