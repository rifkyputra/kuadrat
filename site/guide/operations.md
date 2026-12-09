---
title: Logs, Podman secrets and systemd timers
description: Start and stop Kuadrat workloads, inspect journald logs, manage Podman secrets, schedule systemd timer tasks and upgrade or uninstall safely.
---

# Day-to-day operations

An installed app is a systemd service named `kuadrat-<slug>`. Keep using the host's
normal tools alongside the console.

## Inspect and control an app

```bash
sudo kuadrat list
sudo kuadrat status hello
sudo kuadrat stop hello
sudo kuadrat start hello
sudo kuadrat restart hello
```

Start/stop/restart do not rebuild the image. They are refused while a deploy holds
the app lock. A stopped workload stays stopped until you start it or deploy it again.

To build a changed checkout and apply its spec, use a deployment instead:

```bash
sudo kuadrat deploy hello /srv/kuadrat/examples/hello-py
```

## Read logs

The console includes live log following. For host-side diagnosis:

```bash
sudo journalctl -u kuadrat-hello -n 100 --no-pager
sudo journalctl -u kuadrat-hello -f
sudo systemctl status kuadrat-hello
```

For daemon problems, use `sudo journalctl -u kuadrat`. Application logs can contain
sensitive values; review and redact them before sending them to an agent or issue.

## Secrets

Put values into Podman secrets through stdin, never argv. For example, if your
private shell already has `TOKEN` set:

```bash
printf '%s' "$TOKEN" | sudo kuadrat secret set api-token
sudo kuadrat secret ls
```

Do not enable shell tracing while handling secrets. Reference only the name in
`kuadrat.json`:

```json
"secrets": ["api-token"]
```

Podman mounts a named secret into the container; your app must be configured to
read it (by default, `/run/secrets/api-token`). It is not automatically an
environment variable. The deploy's Secrets stage refuses a missing named secret.

To remove a secret you no longer need:

```bash
sudo kuadrat secret rm api-token
```

Do not remove secrets still used by a workload. Replacing a secret does not imply
that an already running container has reread it; redeploy and verify the consumer.

## Scheduled tasks

Tasks declared in the [workload spec](../reference/configuration.md#scheduled-tasks)
become systemd timers. Each run starts a fresh container using the app's image,
environment and secrets. Task containers do **not** inherit app volumes, published
ports, routing or health checks; do not use them for work that assumes those mounts.

Inspect the timers:

```bash
sudo systemctl list-timers --all 'kuadrat-*'
```

Use the associated service name shown by systemd to read that task's journal.
Schedule syntax and timezone behavior are systemd's `OnCalendar` rules, not cron.
Validate an expression before deploying it:

```bash
systemd-analyze calendar '*-*-* 03:00:00'
```

## Upgrade

Re-run the installer when no deployment is active:

```bash
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/get.sh | sudo bash
kuadrat --version
sudo systemctl status kuadrat
```

This installs the latest release and restarts the daemon. Review
[release notes](https://github.com/rifkyputra/kuadrat/releases) and back up your data
before upgrading alpha software. You can pin `KUADRAT_VERSION` as described in
[installation](./getting-started.md#install).

## Remove an app or uninstall Kuadrat

Removing a managed workload is a host-changing action:

```bash
sudo kuadrat remove hello
```

Inspect routes, scheduled tasks, stored app records and persistent data separately;
do not treat this command as a complete application-data cleanup or backup policy.

Uninstalling the daemon uses the same installer entry point:

```bash
curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/install.sh | sudo bash -s -- --uninstall
```

The uninstall script stops/disables the **daemon** and removes its binary and service
unit. It does **not** remove deployed workload units, app data, database, API token,
Podman secrets or Caddy fragments. Plan cleanup explicitly if you are retiring a host.
