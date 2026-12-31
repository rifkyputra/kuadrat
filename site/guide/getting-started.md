---
title: Install and deploy with Podman Quadlet
description: Install Kuadrat on Linux and deploy a Python app with Podman Quadlet and systemd. Follow the first deployment, health check and console sign-in.
---

# Getting started

Kuadrat takes a **local Git checkout** to a running systemd service. Start with the
included Python example, then replace it with your own app.

::: warning Alpha software
Kuadrat v0.4.0 targets a single Linux host. Review the [scope and limitations](../reference/architecture.md#scope)
before using it for an important workload. Deployment commands run as root and modify the host.
:::

## Prepare the host

You need:

- Linux on **x86_64 or aarch64**, with systemd and **cgroups v2**.
- **Podman 4.4+** with Quadlet support; Git, curl, tar and SHA256 utilities.
- Root access. Kuadrat currently writes system-level units, not rootless user units.
- Caddy only when you want [domain routing with TLS](./deployments.md#route-a-domain).

The existing runtime validation uses Ubuntu 24.04 and Podman 4.9.3. macOS and
Windows can access the console over SSH, but are not Kuadrat runtime hosts.

## Install

Inspect the [installer](https://github.com/rifkyputra/kuadrat/blob/main/scripts/get.sh), then run it on the Linux host:

```bash
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/get.sh | sudo bash
```

It downloads the architecture-specific static binary, verifies it against the
release's `SHA256SUMS`, installs `/usr/local/bin/kuadrat`, and starts the
`kuadrat.service` daemon. The script requires Podman and the other host dependencies
to be installed separately. A checksum detects corruption; it is not a signed
release-attestation check.

To pin the documented version:

```bash
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/get.sh | sudo KUADRAT_VERSION=v0.4.0 bash
```

Check the installation:

```bash
kuadrat --version
sudo systemctl status kuadrat
```

## Deploy the example

Clone the repository onto the **Linux host**, then deploy its example directory:

```bash
sudo git clone https://github.com/rifkyputra/kuadrat.git /srv/kuadrat
sudo kuadrat deploy hello /srv/kuadrat/examples/hello-py
curl http://127.0.0.1:7654/healthz
```

The example includes `app.py`, a `Containerfile` using Python 3.12 Alpine, and
`kuadrat.json`. The deploy should finish with **`Done`**, exit successfully, and
serve `/healthz` on port 7654. A failed deploy exits non-zero; inspect its outcome
before retrying.

::: warning Published port
The example publishes `7654:7654`, which can be reachable on the host's network
interfaces. Use a test host and appropriate firewall rules. For a loopback-only
port, change the example's `ports` to `["127.0.0.1:7654:7654"]` before deployment.
:::

The example has no route and no health command. Its deployment health check is
that the service stays up for 10 seconds without restarting, not application readiness. [Add a health command before routing it](./deployments.md#route-a-domain).

## Open the console

On your own computer, forward the daemon's loopback port through SSH. Replace
`user@your-server` with your SSH destination:

```bash
ssh -N -L 7457:127.0.0.1:7457 user@your-server
```

Open **http://127.0.0.1:7457** in your browser. Read the API token privately on the
server with `sudo cat /var/lib/kuadrat/api-token` and paste it into the sign-in form.
Never send the token to chat, a screenshot or a repository. See [console access](./console.md).

The console shows apps, deploy history, live deployment stages and logs. The public
website you are reading is documentation only; it cannot operate your host.

## Bring your own app

Put a Git checkout with a `Containerfile` (or `Dockerfile`) and `kuadrat.json` on
the host. Kuadrat does **not** clone repositories for you.

Start with the [complete workload configuration](../reference/configuration.md),
then run:

```bash
sudo kuadrat deploy myapp /srv/myapp
```

The app argument sets the name. Kuadrat builds and tags the image, manages the
`kuadrat-myapp` systemd unit, and records deployment progress. Next, configure
[routing and health checks](./deployments.md), or learn [day-to-day operations](./operations.md).
