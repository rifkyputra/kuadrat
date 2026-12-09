# GitHub Pages Implementation Plan

> **For agentic workers:** Use `executing-plans` inline. Progress and evidence live in BB task PERS-22.

**Goal:** Publish a usable Kuadrat landing page and v0.4.0 docs on GitHub Pages.

**Architecture:** One isolated VitePress site, reusing the default docs theme and
existing `docs/assets/`. A small Vue component owns the landing; Markdown owns guides.

**Tech Stack:** VitePress 1.6.4, Vue, npm lockfile, GitHub Actions Pages.

**Spec:** `docs/design/2026-12-09-github-pages.md`, approved D1 commit `66164018`.

## Global constraints

- `/kuadrat/` base; English; Linux-only runtime; alpha; authenticated daemon.
- Preserve Rust code, existing assets and the backed-up README edits.
- Stay on authorized `feat/github-pages`; PR/merge to main and Pages publication approved.
- Do not touch the behind/dirty Obsidian vault; Rifky approved this exception.
- Follow workspace verification policy: one focused production build and browser/link
  scenario, no redundant Rust suite for static docs, no permanent wiring-only tests.

## Review focus

- Project-base URLs and direct deep links resolve assets after reload.
- Small screens retain navigation and avoid page overflow in both themes.
- Search finds auth guidance; copy copies actual code; keyboard controls remain usable.
- Routing examples include health checks; hooks do not suggest exposing the console.
- PR jobs cannot deploy; production artifact contains curated docs, not historical plans.

## Work

### 1. Public documentation

Files: `site/package.json`, `site/package-lock.json`, `site/.vitepress/config.mts`,
`site/guide/{getting-started,deployments,console,operations,automation}.md`,
`site/reference/{configuration,cli,architecture}.md`, `.gitignore`.

- [ ] Read existing example/spec/CLI/auth contracts; author complete linked user guides.
- [ ] Configure local search, nav/sidebar, `/kuadrat/`, assets, metadata and sitemap.
- [ ] Keep dependencies and build output isolated to site; ignore generated files.

### 2. Landing

Files: `site/index.md`, `site/.vitepress/theme/{index.ts,Home.vue,style.css}`.
Consumes docs paths and existing logo, console PNGs and deploy-loop SVGs.

- [ ] Build a left-aligned hero, actual console visual, deploy-loop explanation,
  capability sections and clear docs CTA using the approved identity.
- [ ] Include alpha/single-host limits, native links, visible focus and reduced motion.

### 3. Delivery and proof

Files: `.github/workflows/pages.yml`, `README.md`, workspace index/card if fresh.

- [ ] Add locked npm build on PR/main and official Pages artifact/deploy jobs on main only.
- [ ] Link website/docs and document local development/build/preview in README.
- [ ] Run `npm --prefix site run build`; expect exit 0 with no dead links.
- [ ] Serve the production build under `/kuadrat/`; inspect landing/docs at 375/1280
  light/dark; exercise search, code copy, mobile nav, keyboard and direct reload.
- [ ] Check built local links/fragments/assets and absence of historical plans/secrets.
- [ ] Commit only this work via the selective commit tool after freshness check.
- [ ] Push feat/github-pages, create PR, wait for checks, merge remotely without
  switching/deleting the local branch; enable Pages and inspect the deployed URL.
- [ ] Record actual commands/results and remaining limits in PERS-22; no host deployment
  is run on macOS, and no Obsidian note is created under the approved exception.
