# Phase 8 · A friendlier console, Coolify-style

Rifky's brief (2026-12-08): "improve kuadrat web supaya lebih user friendly. usahakan mendekati
coolify" — make the web UI more user friendly, as close to Coolify as possible.

## What does not change

Everything phase 7 fixed still holds: server-rendered maud + htmx + SSE + one plain CSS file,
zero new dependencies, no `maud::PreEscaped`, the load-bearing ids/classes (`#apps`,
`#app-facts`, `#deploy-history`, `#redeploy`, `#register-*`, `#log-*`, `#store-error`,
`#timeline`, `.log-line`, `.log-follow`, `.deploy-event`, …), no store schema change, loopback
only, the adblock-bait naming rule (`card-top`, not `card-head` — "head" contains "ad").

## What changes

- **Shell.** A left sidebar (Dashboard · Deployments · New app, version in the foot) replaces
  the top bar; it becomes a top bar under 760px. Breadcrumbs on every page below the dashboard.
- **Look.** Coolify's palette: neutral near-black surfaces (#101010 / #181818 / #202020), 1px
  borders, 8px cards, one purple accent (#6b16ed). Light theme is a remap.
- **Dashboard (`/`).** Stat strip (apps / running / failed / deploying) and one card per app:
  status dot + pill, repo path, domain link, last deploy status and "N ago". The whole card is
  the link. The empty state is a three-step quickstart.
- **New app (`/new`).** Registration moves off the dashboard to its own page with hints, and
  gains the optional **domain + container port** (the JSON API already accepted a route; the
  form could not). Half a route is refused with a sentence; a rejected form keeps what was typed.
- **App page.** Header actions (Open ↗ when routed, Deploy/Redeploy, disabled while a deploy
  runs), an anchor section nav (Overview · Deployments · Logs · Webhooks), deploy history with
  **started / duration** (derived from the events' own timestamps — `DeployRow` still has none),
  and a Push-to-deploy card showing the hook paths and whether a secret is configured.
- **Deployments (`/deploys`).** The last 50 deploys across all apps.
- **Deploy page.** A stage stepper (detect → healthcheck: done / failed / running / pending /
  skipped) with status and timing; while live it re-renders from `GET /deploy/:id/summary` every
  2s and stops polling by itself once finished. The timeline becomes a console "deployment log"
  with per-event times.
- **Refused deploys.** A browser pressing Deploy on a busy app or an invalid spec gets a page
  with the reason (`#deploy-error`), not a JSON blob. API clients are unchanged.

## Verification

Workspace tests, clippy `-D warnings`, fmt. Screenshot loop against a `--root` daemon seeded
with three apps and failed deploys, at 1280 and 390, dark and light.
