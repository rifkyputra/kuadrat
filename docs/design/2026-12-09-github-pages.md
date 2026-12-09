# GitHub Pages: landing page and public documentation

Revision D1. Task: PERS-22. Baseline: `5522bd9` (v0.4.0).

## Intent

Give developers operating one Linux host a public starting point for Kuadrat:
understand the product, install it, deploy a real app, and find operating references.
Publish at `https://rifkyputra.github.io/kuadrat/`.

## Decisions and alternatives

Rifky selected VitePress and authorized `feat/github-pages` from current `main`.

- **VitePress, selected:** Markdown docs, built-in sidebar, local search, code-copy
  controls, light/dark themes, and static HTML. One small Vue landing component and
  a stylesheet customize the existing theme; no separate marketing application.
- **Handwritten HTML:** fewer dependencies, but manual navigation and no built-in
  search. Rejected in favor of documentation maintainability.
- **Separate landing application plus docs framework:** duplicates build and visual
  systems for one site. Not needed.

Builder choices: English follows the existing public README. npm is isolated to
`site/` with a lockfile; the Cargo workspace remains unchanged. Use the existing
purple Kuadrat identity and real console screenshots, not invented product UI.

## Current state

The repository has a detailed README, public SVG/PNG assets, developer designs,
ADRs, and Rust CI/release workflows. No existing public site or Pages workflow was
found; the GitHub Pages API returned 404. v0.4.0 requires daemon authentication.
Older workspace cards still describe unauthenticated access and must not seed docs.
The original local README edits were preserved outside the repo and in a targeted
stash before an authorized fast-forward; do not reapply or discard them here.

## Scope

### Landing

A left-aligned product introduction: "Your app. One host. systemd." Explain the
Podman Quadlet deploy loop and link directly to first deploy and GitHub. A real
console screenshot is the main visual; the existing deploy-loop graphic explains
Detect → Build → Secrets → Apply → Route → Healthcheck. Follow with concise
capability sections, explicit alpha/single-host limits, and an install/docs CTA.
Avoid unqualified benchmark claims, stock photography and decorative animation.

Visual direction: an operator's workbench, aligned with the existing console.
Use the platform sans-serif stack for prose and system monospace for commands.
Base palette: light `#f7f7fa`, light surface `#ffffff`, ink `#202027`, muted
`#595966`, dark `#17171c`, accent `#6b16ed` (lighter purple in dark mode).
Use a 4/8/12/16/24/32/48/64 spacing scale, 6px controls and 12px image framing.
Reuse VitePress navigation/search/theme controls rather than rebuilding them.

### Documentation

Public pages under `site/guide/` and `site/reference/`:

- Getting started: Linux prerequisites, install, a complete runnable example,
  first deploy, sign-in via SSH tunnel, expected outcomes.
- Deployments and routing: local checkout/spec precedence, Caddy import and DNS,
  health checks, deploy outcomes, rollback and reconciliation.
- Console and security: token handling, loopback-only binding, SSH access,
  authenticated API/CLI/MCP clients, token rotation; no multi-user auth claims.
- Operations: status/start/stop/restart, journal logs, secrets, scheduled tasks,
  upgrades and uninstall cautions.
- Automation: signed push hooks, destructive checkout warning, outbound events,
  MCP tools and their deliberately limited scope.
- Reference: workload schema, CLI commands, paths and environment variables.
- Architecture: runtime ownership and links to repository ADRs, designs and gaps.

Only curated user docs enter the site/search index. Historical plans remain on
GitHub. Keep examples consistent with the current source and existing example app;
no customer data, secrets or device-specific paths.

### Delivery

Add `site/package.json`, lockfile, VitePress config/theme, Markdown pages, and one
`.github/workflows/pages.yml`. Reuse `docs/assets/` as the public asset source
without copying maintained originals. Configure the `/kuadrat/` base, metadata,
favicon, social image, 404, and sitemap. Build PRs without deployment permission;
deploy only from `main` using official Pages artifact/deploy actions.

README gains a public-site entry and local docs-development commands. Workspace
navigation records the new site, subject to its independent freshness check.

## Non-goals

No Rust/runtime changes, production host deployments, auth changes, analytics,
forms, backend, custom domain, translations, multi-version docs or new benchmarks.
Do not expose the operator console through GitHub Pages.

## Risks and rollback

Wrong base URLs break deep links/assets on project Pages: test the production build
under `/kuadrat/`, not only `/`. Security guidance can drift: read auth/hook routes
and CLI/spec definitions while authoring. An absent Pages configuration requires
GitHub settings permission. If unavailable, record the exact refusal; do not claim
publication. Revert the site/workflow commit or redeploy the previous Pages artifact
to roll back, without changing Kuadrat itself.

## Acceptance and verification

- Static build succeeds with dead-link detection; every curated page renders.
- Landing and docs render at 375px and 1280px in light and dark without horizontal
  page overflow. Mobile navigation, local search, code copy and keyboard paths work.
- Local links, fragments and assets resolve under `/kuadrat/`, including direct
  visits and refreshes to nested documentation pages and the not-found page.
- Commands/spec examples match source; examples with routes include a health command.
- No secrets in the public artifact; developer plans are not copied into the site.
- Pages workflow succeeds, then the actual public landing and a nested docs URL
  return correct HTML/assets and work in a browser.

## Implementation order

Configure the static docs build and shared assets; author and cross-link the guides;
build the landing/theme; add Pages CI and README entry; run one focused build and
browser/link check; fix observed failures; publish only with Rifky's permission,
then verify the deployed surface. Linux host operations are documented, not executed
on this macOS machine.

## Approval

Rifky approved D1 at commit `66164018dacd7ca4f9727681f15322954e95f402`:
implementation, commit/push of `feat/github-pages`, PR and merge into `main` after
passing checks, Pages enablement and public verification. Approval and execution
evidence are recorded in BB task PERS-22. Rifky explicitly exempted the Obsidian
review note because that vault is behind upstream and has unrelated local changes.
