# kuadrat P1 · Close the `%` Specifier Residual Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** No free-form spec value reaches a rendered unit file with a bare `%` that systemd
would expand as a specifier.

**Architecture:** `core`-only, `crates/core/src/workloads/render.rs` plus one validation rule in
`crates/core/src/spec.rs`. No new dependency, no schema change, no daemon change.

**Tech Stack:** Rust 2021, systemd specifier rules.

**Source:** [`docs/known-gaps.md`](../known-gaps.md) → *Injection family (same root as C2)*.

## Where it stands

The known-gaps entry says `%` is not escaped anywhere. That is out of date. `6bb98c4` added
`escape_percent` and `a435715` extended it, so these are already escaped and tested:
`Environment=` (key and value), `Exec=` (every argument, both the app and task units), `Volume=`,
and the timer's `OnCalendar=`.

These are still written raw, and Quadlet copies each one into the generated `ExecStart=` or
`[Unit]`, where systemd expands specifiers:

| Directive | Source field | Renderer(s) | Example that misrenders |
|---|---|---|---|
| `Description=` | `spec.name` | `render`, `render_task`, `render_timer` | `name: "100%h app"` → the host name gets substituted in |
| `Image=` | `spec.image` | `render`, `render_task` | unlikely, but it's free text |
| `PublishPort=` | `spec.ports[i]` | `render` | free text |
| `Secret=` | `spec.secrets[i]` | `render`, `render_task` | free text |
| `HealthCmd=` | `spec.health_cmd` | `render` | `curl -w '%{http_code}' …`, a realistic health command |
| `MemoryMax=` | `spec.memory_max` | `render` | see decision 2 |

`HealthCmd=` is the real bug. `curl -w '%{http_code}'` is a normal health check, and today
systemd rewrites it before podman runs it. `ContainerName=` and the task unit names are slugs
(`[a-z0-9-]`), so they can't contain `%`.

## Decisions

1. **Escape by default, at the point of rendering.** Every free-form value goes through
   `escape_percent` in the renderer. Validation doesn't reject `%`: a literal `%` in a name or a
   health command is legitimate, and the user should get what they wrote.
2. **`MemoryMax=` is the exception: validate it, don't escape it.** systemd accepts
   `MemoryMax=50%` as a percentage of physical memory. Escaping it to `50%%` would change what it
   means. Instead, `WorkloadSpec::validate()` accepts only systemd's documented forms: a number
   with an optional `K`/`M`/`G`/`T` suffix, a number followed by `%`, or `infinity`. Anything
   else is rejected, with the field named and the value left out of the message (as the existing
   rule already does).
3. **One test covers every field, so new fields don't slip through.** It puts a `%` in every
   free-form field, renders all three unit kinds, removes every `%%`, and asserts no `%` is left
   except in the one allowed `MemoryMax=` line. Add a field later without escaping it and this
   test fails.

## Global Constraints

- **`core` stays socketless and filesystem-free** (ADR-0002). Pure renderer and validator work
  only.
- **Error messages name the field, never the value.** Same rule as `single_line`.
- **`make check` must pass.** Prefix cargo with `PATH=$HOME/.cargo/bin:$PATH`.
- **Baselines, measured 2026-09-22 at `2d921d4`:** cli **30**, core **217**, daemon **109**,
  mcp **22**.
- Commit after every task with a Conventional Commit subject.

## File Structure

| File | Responsibility |
|---|---|
| `crates/core/src/workloads/render.rs` | *Modify.* Escape the six remaining directives; add the all-fields test |
| `crates/core/src/spec.rs` | *Modify.* `memory_max` format rule + tests |
| `scripts/acceptance.sh` | *Modify.* One real-host check: a `%` in `health_cmd` reaches podman as written |
| `docs/known-gaps.md` | *Modify.* Mark the injection-family entry closed |

---

## Task 1 — Pin the gap with a failing test

- [ ] In `render.rs` tests, add `no_bare_percent_survives_in_any_rendered_unit`. Build a spec
  with a `%` in `name`, `image`, `ports[0]`, `volumes[0]`, an env key and value, `secrets[0]`,
  `health_cmd`, `command[0]`, plus one task with `%` in its `name`, `schedule`, and `command[0]`.
  Leave `memory_max` unset. Render the `.container`, the task `.container`, and the `.timer`.
  For each one, `unit.replace("%%", "")` must contain no `%`.
- [ ] Run it and confirm it fails. It should fail on `Description=`, `Image=`, `PublishPort=`,
  `Secret=`, and `HealthCmd=`.
- [ ] Commit: `test(core): pin every rendered field against bare % specifiers`.

## Task 2 — Escape the remaining directives

- [ ] `render`: wrap `spec.name` in `Description=`, `spec.image`, each `port`, each `secret`, and
  `health` in `escape_percent`.
- [ ] `render_task`: same for `Description=` (`spec.name`), `Image=`, and `Secret=`.
- [ ] `render_timer`: same for `Description=` (`spec.name`).
- [ ] Add a focused test: `a_percent_in_a_health_cmd_is_escaped`, with
  `curl -fsS -o /dev/null -w '%{http_code}' http://127.0.0.1:8080/` →
  `HealthCmd=… '%%{http_code}' …`.
- [ ] Task 1's test now passes. The existing golden tests (`renders_full_spec`,
  `renders_a_task_container_and_timer`) should be unchanged because their fixtures contain no
  `%`. If one does change, stop and explain why before updating it.
- [ ] Commit: `fix(core): percent-escape Description, Image, PublishPort, Secret and HealthCmd`.

## Task 3 — Validate `memory_max`

- [ ] In `spec.rs`, add `fn memory_max_is_valid(v: &str) -> bool`, which accepts:
  `infinity`; `^\d+[KMGT]?$`; `^\d+(\.\d+)?%$`. Write it by hand, since `regex` isn't a
  dependency and doesn't need to become one. Call it from `validate()` after the `single_line`
  check. The error reads `memory_max is not a systemd size (e.g. 512M, 2G, 50%, infinity)`.
- [ ] Tests: `512M`, `2G`, `1024`, `50%`, `12.5%`, `infinity` are accepted; `50%h`, `%H`, `1X`,
  empty, and `512 M` are rejected. The error never contains the value.
- [ ] Add `memory_max: Some("50%")` to Task 1's fixture. Change the assertion so that line may
  keep its single `%`, and assert that line reads exactly `MemoryMax=50%`.
- [ ] Commit: `fix(core): validate memory_max as a systemd size instead of escaping it`.

## Task 4 — Real-host check and docs

- [ ] `scripts/acceptance.sh`: add one check. Apply a spec whose `health_cmd` is
  `sh -c 'printf 100%%s ok'` and whose name contains `%`. Then assert
  `podman inspect --format '{{.Config.Healthcheck.Test}}'` shows the literal `%`, and
  `systemctl show -p Description` shows the literal name. Run it as root:
  `sudo bash scripts/acceptance.sh`.
- [ ] `docs/known-gaps.md`: rewrite *Injection family* as **Closed 2026-09-22**. List which
  fields are escaped, the `MemoryMax=` exception and why, and the all-fields test that guards
  future ones.
- [ ] Commit: `docs: close the % specifier residual`.

## Done when

- `make check` is green, and core is ≥ 217 + the new tests.
- `sudo bash scripts/acceptance.sh` passes on a real host, including the new check.
- Known-gaps no longer lists `%` as open.
