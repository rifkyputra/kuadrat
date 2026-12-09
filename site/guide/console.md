---
title: Web console, SSH access and API tokens
description: Access the Kuadrat web console through an SSH tunnel. Manage API tokens and securely use the CLI, MCP and HTTP API on a single Linux host.
---

# Console and security

The daemon binds **127.0.0.1:7457** by default and refuses non-loopback listeners.
Since v0.4.0, its application routes require an API token, including read-only
routes: logs and specs may contain sensitive information.

## Connect over SSH

From your computer:

```bash
ssh -N -L 7457:127.0.0.1:7457 user@your-server
```

Open **http://127.0.0.1:7457**. If local port 7457 is occupied, use
`-L 17457:127.0.0.1:7457` and open **http://127.0.0.1:17457** instead.

The browser connection terminates on local loopback; SSH carries it to the host.
Do not expose the entire daemon with a public reverse proxy. Request `Host` must
be a loopback IP or `localhost`, including when a tunnel changes the port.

## Sign in

The daemon creates `/var/lib/kuadrat/api-token` on first start with mode **0600**.
Read it in a private terminal on the server:

```bash
sudo cat /var/lib/kuadrat/api-token
```

Paste it into the sign-in form. Do not put the value in screenshots, issue reports,
chat, shell command arguments or source control. Sign out from the console sidebar.

The browser session uses an `HttpOnly; SameSite=Strict` cookie. Cookie-authenticated
writes and sign-in posts must be same-origin. Static assets, the sign-in flow and
push-hook routes have different access rules; [push hooks use their own secret](./automation.md#push-to-deploy).

::: warning Single operator credential
This is one shared API token, not accounts, roles or multi-user authorization. It
grants host-management access. Run untrusted web content elsewhere, and do not
share the token with people or tools that should not operate the host.
:::

## CLI and MCP clients

`kuadrat deploy` hands off to a running daemon. It reads the token file and passes
the credential to its HTTP client on stdin, not the process command line. A daemon
that answers with an authentication refusal does **not** trigger a local fallback.

`kuadrat mcp` also requires a running daemon and a readable token. For a non-root
client, arrange a private readable copy and set its path:

```bash
export KUADRAT_TOKEN_FILE=/path/to/private/api-token
kuadrat mcp
```

That path is a credential location, not the credential itself. Restrict the file
to the intended user with mode 0600. A non-root MCP client holding this token still
has the privileges of the root-running daemon for the tools it exposes.

## Scripted access

The API accepts `Authorization: Bearer <token>`. Keep the actual token off argv:

```bash
printf 'Authorization: Bearer %s\n' "$(sudo cat /var/lib/kuadrat/api-token)" |
  curl --fail --silent --show-error -H @- http://127.0.0.1:7457/api/apps
```

Do not run this under shell tracing (`set -x`), and do not log headers. Reading the
API can return sensitive app configuration or logs; redact those before sharing.

## Rotate the token

On the host, remove the old token and restart the daemon:

```bash
sudo rm /var/lib/kuadrat/api-token
sudo systemctl restart kuadrat
```

The daemon creates a replacement. This signs out browsers and invalidates client
copies. Distribute the new credential securely; never commit it.

Restarting the daemon also runs recovery for abandoned deployments. Schedule a
rotation when no deployment is active. Check the [host paths](../reference/cli.md#host-paths)
if you run with a custom `--root`.
