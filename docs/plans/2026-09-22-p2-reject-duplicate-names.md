# kuadrat P2 · Reject Duplicate App Names Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Two distinct app names that slug to the same identifier (`"My App"`, `"my_app"`,
`"my-app"` → `my-app`) can never reach the same unit file, container, image tag, or Caddy
fragment, whichever command path they come in through.

**Architecture:** `core`-only. There are two changes:
- every per-app file kuadrat writes records **which app** owns it, and the existing ownership
  guard refuses to overwrite or remove another app's file;
- `register_app`'s collision check becomes atomic across processes.

No new dependency, and no schema migration.

**Tech Stack:** Rust 2021, rusqlite transactions.

**Source:** [`docs/known-gaps.md`](../known-gaps.md) → *Smaller items → Slug collisions*.

## Where it stands

The known-gaps entry ("deferred to a phase-2 registry") is out of date. The registry landed, and
most of the protection is already in place:

| Guard | Where | Covers |
|---|---|---|
| `apps.slug TEXT NOT NULL UNIQUE` | `store/mod.rs` schema | `put_spec`, which runs **after** Apply, so it's only a backstop |
| Slug collision check over `app_config ∪ apps` | `Store::register_app` | Every deploy entry point: CLI `deploy` (`resolve::backfill_registration`), daemon `POST /apps` and `/api/apps/:name/deploy` (reads `app_config`), push hooks, MCP (via the daemon) |

Two holes remain:

1. **`kuadrat apply <file>`, `remove <name>`, and `status <name>` never touch the store.** Running
   `kuadrat apply` on a spec named `"My App"` overwrites the unit of a deployed `my-app`.
   `ensure_owned` passes because the file *is* kuadrat-managed; it just belongs to a different app.
   `kuadrat remove my_app` deletes it the same way.
2. **`register_app` checks, then inserts, outside a transaction.** Within one `Store`, the
   connection mutex serialises it. But the CLI and the daemon each open their own connection to
   the same SQLite file, so a CLI `deploy "My App"` racing a daemon `POST /apps` for `my-app`
   can both pass the check.

## Decisions

1. **Stamp an owner line in every per-app file.** Line 2 of every rendered unit (`.container`,
   task `.container`, `.timer`) and of every Caddy fragment becomes `# kuadrat-app: <name>`, with
   the exact name, no escaping needed (`validate()` already rejects line breaks). The file then
   says who owns it, so `apply`/`remove` can check without a store. This works on a host running
   only the phase-1 commands.
2. **Extend the guard, don't add a second one.** `managed::ensure_owned` gains an
   `owner: Option<&str>` argument. When it's `Some(name)` and the file has an owner line naming
   someone else, it bails:
   `refusing to <action> <path>: it belongs to app "<other>", and "<name>" slugs to the same
   identifier; rename one of them`.
   known-gaps (*Before phase 2 starts*) asked for exactly this: build on the existing ownership
   check rather than adding another.
3. **A file with no owner line is adopted, not refused.** Units written before this change have
   no owner line. Refusing them would break every existing deploy on upgrade. Overwriting stamps
   them, so the ambiguity lasts one deploy per app. `remove` with no owner line proceeds, as
   today.
4. **Collisions are rejected, not merged.** `"My App"` and `"my-app"` stay two different names,
   and the second one is refused. Treating them as the same app would mean picking a canonical
   spelling and silently renaming; a clear refusal is simpler and matches what `register_app`
   already does.
5. **Make `register_app` atomic with `BEGIN IMMEDIATE`.** Run the collision check and the upsert
   in one `TransactionBehavior::Immediate` transaction, so the write lock is taken **before** the
   check and a second process blocks until the first commits. There's no `slug` column on
   `app_config` (that would need a migration), and a UNIQUE index can't cover the `app_config ∪
   apps` union anyway.

## Global Constraints

- **`core` stays socketless.** File access goes through the `FileSystem` seam (ADR-0002).
- **Error messages may name apps**, since names aren't secret. They never echo spec values.
- **`make check` must pass.** Prefix cargo with `PATH=$HOME/.cargo/bin:$PATH`.
- **Baselines, measured 2026-09-22 at `2d921d4`:** cli **30**, core **217**, daemon **109**,
  mcp **22**.
- Commit after every task with a Conventional Commit subject.

## File Structure

| File | Responsibility |
|---|---|
| `crates/core/src/managed.rs` | *Modify.* `OWNER_PREFIX`, `owner_line(name)`, `ensure_owned(…, owner)` |
| `crates/core/src/workloads/render.rs` | *Modify.* Owner line in `render`, `render_task`, `render_timer`; goldens |
| `crates/core/src/gateway/mod.rs` | *Modify.* Owner line in the Caddy fragment; pass `owner` |
| `crates/core/src/workloads/apply.rs` | *Modify.* Pass `Some(&spec.name)` / `Some(name)` on write and remove |
| `crates/core/src/store/mod.rs` | *Modify.* `register_app` in an immediate transaction |
| `scripts/acceptance.sh` | *Modify.* A real-host collision check |
| `docs/known-gaps.md` | *Modify.* Close *Slug collisions* |

---

## Task 1 — Owner-aware `ensure_owned`

- [ ] `managed.rs`: add `pub const OWNER_PREFIX: &str = "# kuadrat-app: "` and
  `pub fn owner_line(name: &str) -> String`. Add a private
  `fn file_owner(text: &str) -> Option<&str>`, which reads only the first 5 lines so a comment in
  the body can't claim ownership.
- [ ] `ensure_owned(fsys, path, marker, owner: Option<&str>, action)`: after the marker check, if
  `owner` is `Some(want)` and `file_owner` is `Some(have)` with `have != want`, bail with
  decision 2's message.
- [ ] Update every existing caller to pass `None` for now, so this task changes no behaviour.
- [ ] Tests:
  - the same owner passes;
  - a different owner is refused on both `overwrite` and `remove`, and the message names both
    apps;
  - no owner line passes (decision 3);
  - `owner = None` ignores the line;
  - an owner line past line 5 is ignored.
- [ ] Commit: `feat(core): ownership guard can check which app owns a file`.

## Task 2 — Stamp the owner line

- [ ] `render`, `render_task`, `render_timer`: emit `owner_line(&spec.name)` right after
  `MANAGED_MARKER`. The marker stays on line 1, since `ensure_owned` uses `starts_with`.
- [ ] Gateway: the same for the Caddy fragment, using its own marker constant.
- [ ] Update the goldens (`renders_minimal_spec`, `renders_full_spec`,
  `renders_a_task_container_and_timer`, and the gateway golden). Each diff should be **exactly
  one added line**. Anything more means stop and look.
- [ ] Test: every rendered file's second line is `# kuadrat-app: <name>` for a name with spaces
  and capitals (`"My App"`).
- [ ] Commit: `feat(core): record the owning app in every rendered file`.

## Task 3 — Enforce it on apply and remove

- [ ] `workloads/apply.rs`: the three `overwrite` checks pass `Some(&spec.name)`. The `remove`
  paths (unit and task-file sweep) pass `Some(name)`.
- [ ] `gateway`: the same for write and remove.
- [ ] Tests (`FakeFileSystem`):
  - `apply` of `"My App"` over an existing `kuadrat-my-app.container` owned by `my-app` fails
    **before any write**: assert the file content is unchanged and that `systemctl` was never
    called;
  - `remove("my_app")` over a unit owned by `my-app` fails and the file still exists;
  - `apply` of `my-app` over its own file succeeds;
  - `apply` over a pre-change unit (no owner line) succeeds and the new file carries the owner
    line.
- [ ] Deploy path: add one `deploy::run` test where a stored `my-app` unit exists and a deploy of
  `"My App"` is driven straight into `run_reserved`, skipping `register_app` on purpose. The Apply
  stage fails, the deploy rolls back, and `my-app`'s file is untouched. This proves decision 2
  holds even if a future caller forgets to register.
- [ ] Commit: `fix(core): refuse to overwrite or remove another app's files`.

## Task 4 — Atomic `register_app`

- [ ] Wrap the collision query and the upsert in
  `conn.transaction_with_behavior(TransactionBehavior::Immediate)`. `Store` holds its `Connection`
  behind a `Mutex`, so use the locked guard's `&mut`. If `transaction_with_behavior` needs
  `&mut Connection` and the guard only gives `&`, use `execute_batch("BEGIN IMMEDIATE")` /
  `COMMIT` with a rollback on every error path.
- [ ] Set a busy timeout on open (`conn.busy_timeout(Duration::from_secs(5))`), unless one is
  already set, so the blocked process waits instead of failing with `SQLITE_BUSY`.
- [ ] Test: two `Store::open` handles on the same tempfile DB, and two threads calling
  `register_app` with `"My App"` and `"my-app"` at the same time behind a `Barrier`. Exactly one
  `Ok` and one collision error, and `app_config` has one row. Loop it 50 times to make the race
  show up in CI.
- [ ] Commit: `fix(core): make register_app's collision check atomic across processes`.

## Task 5 — Real-host check and docs

- [ ] `scripts/acceptance.sh`:
  1. `kuadrat apply` a spec named `my-app`.
  2. `kuadrat apply` a spec named `My App`: it must fail with "belongs to app".
  3. `kuadrat remove my_app` must fail too.
  4. The `my-app` unit is still active.

  Run it as root: `sudo bash scripts/acceptance.sh`.
- [ ] Before shipping, run this against the live store to confirm no existing registrations
  already collide:
  `sqlite3 /var/lib/kuadrat/kuadrat.db "SELECT name FROM app_config UNION SELECT name FROM apps"`,
  then eyeball the slugs. Record the result in the commit message.
- [ ] `docs/known-gaps.md`: rewrite *Slug collisions* as **Closed 2026-09-22**. Cover the
  registry check (already there), the owner line, and the atomic registration, plus the adoption
  rule for pre-change units.
- [ ] Commit: `docs: close the slug-collision gap`.

## Done when

- `make check` is green, with core ≥ 217 + the new tests.
- `sudo bash scripts/acceptance.sh` passes on a real host, including the collision check.
- No code path writes or removes a per-app file without naming the owner it expects.
