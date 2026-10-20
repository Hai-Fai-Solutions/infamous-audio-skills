# App Shell (Sub-project 4) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** The first thing a user can hear: a desktop app that opens or creates a project, imports audio
without waiting, plays it through a mixer with live meters, hosts the first-party compressor live,
undoes and redoes, saves and recovers, imports old Python projects and exposes read-only diagnostics to
AI tools over MCP. Linux and macOS.

**Architecture:** `Project` (new, in `domain`) is the single source of truth and the engine's
`GraphSpec` is derived from it. `EngineHandler` becomes `SessionHandler`, which owns the project, an
undo history of project snapshots, and the ports for storage, jobs, import and export. New adapters:
`storage` (`.infamous` folders), `settings` (TOML), `jobs` (worker pool), `legacy-import`, `mcp`; the
engine gains peak telemetry. `apps/desktop` is the composition root: a headless, fully tested layer
(model, pump, bindings, flows) under thin Vizia views built from `ui-kit`.

**Tech Stack:** Rust 1.99 (edition 2024), `vizia =0.4.0` and `ui-kit` (sub-project 3), `rfd` (file
dialogs), `rmcp` + `tokio` (MCP server), `toml`, `serde_json`, `clap`; the existing `clack-host` engine, `cpal`, `symphonia`, `rubato`.

**Spec:** [`../../specs/2026-10-18-app-shell-design.md`](../../specs/2026-10-18-app-shell-design.md)
(decisions S1–S20 and "Decisions needing the user"). Constraints, review focus and file structure:
[`shared-constraints.md`](shared-constraints.md).

## Provenance — read before starting

This plan was written **without running any of its code**. It was derived from reading the merged
sub-projects 0–2 (`8025568`) and the *plan* of sub-project 3, which was not executed at the time. Every
snippet follows the signatures found in the repository, but none has been compiled. Consequences:

- Task 0 verifies the signatures and records the real ui-kit and Vizia API in `api-inventory.md`;
  later tasks refer to that file. **Where the plan and the code differ, the plan is wrong**: fix the
  task file in the same commit as the code and note it in the ledger.
- Every task is test-first: the failing test is written, run and watched fail for the reason the task
  states before the implementation. Transcribing the given implementation is no excuse to skip red.
- UI tasks (28–35) have a tested headless layer and thin views whose only automatic check is the smoke
  test; their acceptance includes a short manual walkthrough written into the task.
- **Sub-project 3 (`ui-kit`) must be merged before Task 0 starts** (Task 0 stops otherwise).
- **Sub-project 2 prerequisites** (from its
  [conformance review](../../reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md); closed by the
  [plugin SDK follow-ups](../2026-10-18-plugin-sdk-followups/README.md), merged on
  `fix/plugin-sdk-followups`):
  - **I1** — **done** by follow-ups Task 1 (`f99b776`): device recovery now rebuilds from each plugin's
    current state, so edits survive an unplugged device. Remaining residual: a parameter edit made within
    the last audio block before the loss. Still true: the caller's own spec is stale (see the
    `same_effects` doc), so the app must write `PluginRestarted`/`PluginStateChanged` results back into
    the project.
  - **I2** — **done** by follow-ups Tasks 2-3 (`1f3eb98`, `9d2318f`): the crash ledger is owned by a locked
    lease per process, so a CLI `plugin` command beside the running app no longer turns its plugin into a
    crash suspect. The lease needs `flock` support. The desktop app and the CLI must open the catalog
    through the same `FolderCatalog` API; the read-only views (`open_read_only`,
    `open_read_only_scanning`) never touch the ledger.
  - The main-thread rule is now in `ARCHITECTURE.md`: the desktop app must own `NativeEngine` on the
    process main thread (Tasks 25-27).
  - **New shapes the tasks below must use** (the plan text predates them; where it says otherwise, follow
    this list):
    - `EngineEvent` (engine crate) gained `PluginRestartFailed { slot, reason }` (follow-ups Task 4; the
      running chain is kept and the request is not retried) next to `PluginRestarted`,
      `PluginStateChanged` and `PluginProcessFailures { slot, count }`. Match it in Tasks 13 and 15.
    - `EngineHealth` gained `plugin_failures: u64` (Task 5; total since the stream started, as fresh as
      the last `poll`); the `audio.plugin_failures` gauge exists. Use it in Tasks 15 and 26.
    - `PluginInfo` gained `update_available: Option<String>` (Task 13; the newer bundled version of an
      installed first-party plugin). Use it in Task 32.
    - `PluginDirs::for_os` returns `Result<PluginDirs, UnsupportedPlatform>` (Task 10); only `"linux"`
      and `"macos"` are defined.
    - The CLI side: `--scan-helper`, `--bundled-plugins`, `plugin enable --yes` for a crash suspect,
      `cargo xtask dist` and the layout `<exe_dir>/infamous-plugin-scan` plus `<exe_dir>/plugins/`
      (Tasks 11-12); the desktop app (Task 25) uses the same contract.
    - `CLAP_KIND_PREFIX` (`"clap:"`) is a `pub const` in `infamous_domain` (Task 21): use it instead of
      the literal when spelling or parsing a plugin `EffectKind`.
    - `EffectControl` has `check_param(id, value)` (Task 9), and `SlotControls::set_param` applies a
      multi-copy edit to every copy or to none. Slot parameters are bound by group path plus name
      (`EffectParam::slot_key`).
    - `PluginLocator::locate` can fail with `LocateError::Unusable` when a third-party claim cannot be
      recorded or a bundle no longer matches its manifest (fails closed).
- **Sub-project 3 (`ui-kit`) prerequisites** (from its
    [code review](../../reviews/2026-10-19-subproject-3-ui-kit-widget-code-review.md); closed by the
    [ui-kit follow-ups](../2026-10-19-ui-kit-followups/), on branch `feat/ui-kit-followups` — the
    merge into `design/rust-rewrite` is still an open item, so Task 0 must check which side it sees):
  - The review's findings **I1, I2, I5, I6, I7 are closed** before the app or a plugin editor builds
    on the widgets; the closure table in the review names the commit behind every finding.
  - **New shapes the tasks below must use** (this plan predates them; where it says otherwise, follow
    this list):
    - `ParamMeta` has **private fields** and is read through `id()`, `name()`, `kind()`, `range()`,
      `default_plain()` and `format()`; the constructors `ParamMeta::{continuous, stepped, toggle,
      choice}` return `Result<ParamMeta, MetaError>` (Task 2, `abca8e2`).
    - The error handler is `ErrorHandler = Rc<dyn Fn(&BindingFailure)>` and receives a
      `BindingFailure { param_id, widget, phase, error }`; `Controller::widget(name)` sets the widget
      name the report carries (Task 5, `9dd3cd7`).
    - `ParamBinding` is **read-your-writes**: `normalized()` must return the value last passed to
      `set_normalized` (or the host's own value, if the host moved it since) without waiting for a
      round trip — a binding backed by the app's command queue keeps an optimistic local copy.
      `ui_kit::binding::conformance::check` verifies the contract; run it in the binding's own tests
      (Task 6, `f3e76a4`).
    - `gui::start_sync` is idempotent, and **all periodic work goes through `gui::Ticker`**
      (`Ticker::every`, `Ticker::after`, `Ticker::cancel`) — a window may run at most one started
      Vizia timer, because a second one busy-loops the window (Task 7, `a2aa453`).
    - `gui::install(cx, theme, user_css)` returns `Result<(), ThemeError>`; it also puts the
      `ui-surface` class on the window root, so the composition root does not have to (Task 18,
      `dbe00c1`).
    - The Cargo feature `test-support` exports `gui::testing::Harness`, so the app and the plugin
      editors can test their own panels (Task 19, `21565ec`).

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| A — Preparation | 0–1 | Verified repo and APIs, workspace dependencies |
| B — Domain | 2–5 | `ProjectName`, `Project`, effect chain editing, `AppSettings` |
| C — Application | 6–14 | `SessionHandler`, undo, effects, project lifecycle, settings, jobs/import, export, telemetry port and engine notices, legacy port |
| D — Engine | 15–16 | Peak telemetry and notices on the real engine; plugin-aware graph diffing |
| E — Adapters | 17–24 | Project storage, settings file, job pool, stem importer, legacy scanner, MCP tools and server |
| F — Desktop | 25–36 | Composition root, model, pump, window, transport, mixer, rack, plugin manager, project flows, legacy screen, settings, CI |
| G — Finish | 37 | Documentation and the independent review |

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Verify the repo; record the engine, ui-kit and Vizia APIs | [task-00](task-00-repo-and-api-inventory.md) |
| 1 | Workspace dependencies (`toml`, `rfd`) and licence check | [task-01](task-01-dependencies-and-skeletons.md) |
| 2 | `ProjectName` | [task-02](task-02-project-name.md) |
| 3 | `Project` model | [task-03](task-03-project-model.md) |
| 4 | Effect chain editing | [task-04](task-04-chain-editing.md) |
| 5 | `AppSettings` | [task-05](task-05-app-settings.md) |
| 6 | `EngineHandler` → `SessionHandler` (refactor) | [task-06](task-06-session-handler.md) |
| 7 | Undo history and gestures | [task-07](task-07-undo-history.md) |
| 8 | Effect commands | [task-08](task-08-effect-commands.md) |
| 9 | Project lifecycle: new, open, save, autosave, close, dirty | [task-09](task-09-project-lifecycle.md) |
| 10 | Settings port, handler and recent projects | [task-10](task-10-settings-port-and-handler.md) |
| 11 | Jobs port and the import flow | [task-11](task-11-jobs-and-import.md) |
| 12 | Export as a job | [task-12](task-12-export-job.md) |
| 13 | Telemetry port and engine notices | [task-13](task-13-telemetry-port.md) |
| 14 | Legacy import: port, report, command | [task-14](task-14-legacy-port-and-command.md) |
| 15 | Engine: peak telemetry, handle, notices | [task-15](task-15-engine-peak-telemetry.md) |
| 16 | Engine: plugin values survive a graph load | [task-16](task-16-engine-plugin-diff.md) |
| 17 | `storage`: `project.json` format | [task-17](task-17-storage-format.md) |
| 18 | `storage`: folder repository | [task-18](task-18-storage-repository.md) |
| 19 | `settings` adapter | [task-19](task-19-settings-adapter.md) |
| 20 | `jobs` adapter | [task-20](task-20-jobs-adapter.md) |
| 21 | `audio-files`: stem importer | [task-21](task-21-stem-importer.md) |
| 22 | `legacy-import` scanner | [task-22](task-22-legacy-scanner.md) |
| 23 | `mcp`: tools and status snapshot | [task-23](task-23-mcp-tools-and-status.md) |
| 24 | `mcp`: rmcp server and `infamous-audio mcp` | [task-24](task-24-mcp-server-and-cli.md) |
| 25 | `apps/desktop`: composition root, headless walking skeleton | [task-25](task-25-desktop-bootstrap.md) |
| 26 | `AppModel` | [task-26](task-26-app-model.md) |
| 27 | The 30 Hz pump | [task-27](task-27-pump.md) |
| 28 | Window shell, shortcuts, dialogs | [task-28](task-28-window-shell.md) |
| 29 | Transport bar | [task-29](task-29-transport.md) |
| 30 | Mixer | [task-30](task-30-mixer.md) |
| 31 | Effect rack and parameter panel | [task-31](task-31-effect-rack.md) |
| 32 | Plugin manager | [task-32](task-32-plugin-manager.md) |
| 33 | Project flows (new, open, recovery, import, export, unsaved) | [task-33](task-33-project-flows.md) |
| 34 | Legacy import screen | [task-34](task-34-legacy-import-screen.md) |
| 35 | Settings screen | [task-35](task-35-settings-screen.md) |
| 36 | Smoke tests (X11, Wayland), mise, CI | [task-36](task-36-smoke-tests-and-ci.md) |
| 37 | Documentation and the sub-project 4 review | [task-37](task-37-docs-and-final-review.md) |

Each task file carries its own Files/Interfaces and full test-first steps and starts with a
`Depends on` line; a worker reads exactly two files: `shared-constraints.md` and its task file.

## Parallel execution

Sequentially this is 38 tasks. The dependency graph allows **21 rounds** with at most four workers at
once (a "round" = tasks started together, merged before the next round).

### Dependency graph

`A → B` means B needs A merged first. Columns: *Needs* = direct prerequisites; *Crates touched* decides
whether two tasks can overlap.

| Task | Needs | Crates touched | Conflict-prone shared files |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | root | `Cargo.toml` |
| 2 | 0 | domain | `domain/src/lib.rs` |
| 3 | 2 | domain | `domain/src/lib.rs` |
| 4 | 3 | domain | `domain/src/{lib,project}.rs` |
| 5 | 0 | domain | `domain/src/lib.rs` |
| 6 | 3 | domain (one fn), application | `application/src/{lib,command,error,router}.rs`, `domain/src/project.rs` |
| 7 | 6 | application | **A** |
| 8 | 4, 7 | application, domain (one fn) | **A** |
| 9 | 8 | application | **A** |
| 10 | 5, 6 | application, `apps/cli` | **A**, `router.rs`, `apps/cli/src/main.rs` |
| 11 | 9 | application | **A** |
| 12 | 11 | application | **A** |
| 13 | 6 | application | **A** |
| 14 | 11 | application | **A** |
| 15 | 13 | engine | `engine.rs` |
| 16 | 0 | engine | `engine.rs` |
| 17 | 9 | storage (new) | `Cargo.toml` |
| 18 | 17 | storage, spec doc | – |
| 19 | 10 | settings (new) | `Cargo.toml` |
| 20 | 11 | jobs (new) | `Cargo.toml` |
| 21 | 11 | audio-files | – |
| 22 | 14 | legacy-import (new) | `Cargo.toml` |
| 23 | 1 | mcp (new) | `Cargo.toml` |
| 24 | 10, 23 | mcp, `apps/cli` | `apps/cli/src/main.rs` |
| 25 | 10, 12, 13, 14, 15, 16, 18, 19, 20, 21, 22 | desktop (new) | `Cargo.toml` |
| 26 | 25 | desktop | `lib.rs` |
| 27 | 23, 26 | desktop | `lib.rs`, `bootstrap.rs` |
| 28 | 27 | desktop (+ gui deps) | **D** |
| 29, 30, 32, 35 | 28 | desktop | **D** |
| 31 | 28 | desktop | **D**, `pump.rs` |
| 33 | 28 | desktop | **D**, `pump.rs` |
| 34 | 33 | desktop | **D** |
| 36 | 28 | CI, mise, scripts | `.github/workflows/ci.yml`, `mise.toml` |
| 37 | all | docs | – |

**A** (application hot spots) = `command.rs`, `event.rs`, `error.rs`, `lib.rs`, `fakes.rs`,
`session/mod.rs`. Tasks 6–14 all append to them.
**D** (desktop hot spots) = `lib.rs`, `ui/mod.rs`, `ui/state.rs`, `ui/toolbar.rs`, `shortcuts.rs`,
`assets/shell.css`. UI tasks append a module line, a toolbar button, a CSS block.

A task is **parallel-safe with** another when neither needs the other (transitively) *and* they touch
different crates; overlaps only in **A**/**D**/`Cargo.toml` are *append conflicts* (see the merge
protocol) and are listed as "⚠" below.

### The safe schedule (disjoint crates; recommended)

Run the tasks of one row together, merge them all, then start the next row.

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | stops if ui-kit is not merged |
| 2 | 1 ∥ 2 ∥ 16 | root deps / domain / engine |
| 3 | 3 ∥ 5 ∥ 23 | domain / domain / mcp — ⚠ `domain/src/lib.rs` (one line each) |
| 4 | 4 ∥ 6 | domain / application — ⚠ `domain/src/project.rs` (different functions) |
| 5 | 7 | application chain starts |
| 6 | 8 | |
| 7 | 9 | |
| 8 | 10 ∥ 17 | application / storage |
| 9 | 11 ∥ 18 ∥ 19 ∥ 24 | application / storage / settings / mcp+cli |
| 10 | 12 ∥ 20 ∥ 21 | application / jobs / audio-files |
| 11 | 13 | |
| 12 | 14 ∥ 15 | application / engine |
| 13 | 22 | legacy scanner |
| 14 | 25 | composition root: everything above must be merged |
| 15 | 26 | |
| 16 | 27 | |
| 17 | 28 | first window; builds Skia (slow) |
| 18 | 29 ∥ 30 ∥ 32 ∥ 35 | ⚠ **D** appends |
| 19 | 31 ∥ 33 ∥ 36 | ⚠ **D**; 31 and 33 both touch `pump.rs` (different functions) |
| 20 | 34 | needs 33 |
| 21 | 37 | |

**Aggressive option (saves two rounds):** 10 and 13 depend only on 6 (and 5). If the orchestrator is
willing to resolve append conflicts in **A**, run `7 ∥ 10 ∥ 13` in round 5 and `8` alone in round 6 …
Do this only with a worker who reads conflict markers well; the safe schedule has none of this risk.

The application chain 6→7→8→9→11→12→13→14 is the critical path (8 rounds); everything else hangs off it,
so **never delay a chain task to make room for a side task**.

### Protocol for parallel rounds

The orchestrator (a person or an agent; the prompt below is harness-agnostic) does the following. Workers
never push, never merge, never touch `LEDGER.md`.

1. **Integration branch.** `feat/app-shell` is created from `design/rust-rewrite` once. It is the only
   branch merged into; it always passes `mise run rs-check`.
2. **One worktree and branch per task**, created from the *current* head of `feat/app-shell` after the
   task's prerequisites are merged:

   ```sh
   git worktree add ../infamous-audio-skills-wt/task-NN -b feat/app-shell-task-NN feat/app-shell
   ```

   Disk: every worktree has its own `target/`. Headless tasks (everything except 28–36) never build Skia
   and use a few hundred MB; the GUI build is about 3.5 GB — run GUI tasks (28–36) with at most two
   worktrees at a time or share one target directory via `CARGO_TARGET_DIR` (cargo serialises builds on
   it; tests still run correctly).
3. **Pre-flight overlap check** before starting a round: list each task's `Files:` block (the "Create"
   and "Modify" lines) and make sure no *source* file appears twice except the hot spots named above.
   `for t in NN MM; sed -n '/^\*\*Files:\*\*/,/^\*\*Interfaces/p' task-$t-*.md; end` (fish) prints them.
4. **Worker** gets exactly: `shared-constraints.md`, its task file, its worktree path and the integration
   branch name. It works test-first in its worktree, runs `mise run rs-check` there, makes **one commit**
   with the message the task gives, **rebases onto the latest `feat/app-shell`** (so the conflict work is
   the worker's, done while it still has the task in context), re-runs the gate, and reports: commit
   hash, one-line note, and any plan defects it fixed.
5. **Merge** (orchestrator), in task-number order within the round:
   `git merge --no-ff feat/app-shell-task-NN`, then `mise run rs-check`. A red gate after merging means
   the *later* task's branch is fixed (back to its worker), never the earlier one.
6. **Append conflicts** in A/D files and in `Cargo.toml`: keep both sides' additions (they add different
   enum variants, module lines, workspace members, CSS blocks). `Cargo.lock` is never hand-merged: take
   the integration branch's version and run `cargo metadata` to regenerate it. After resolving, the
   gate decides.
7. **Ledger.** After each merge the orchestrator appends the row in [`LEDGER.md`](LEDGER.md) (append
   only). Workers' one-line notes become the row's note.
8. **Reviewer per round** (fresh context, same model): reads only that round's merged diff plus
   `shared-constraints.md` and reports defects; fix them before the next round. After rounds 13, 17 and
   20 add a second look at the cross-task seams (the engine ports, the pump, the ui/mod.rs wiring).
9. **Cleanup.** `git worktree remove ../infamous-audio-skills-wt/task-NN` and delete the task branch
   after its merge.

Why this is safe: tasks in one round have no dependency on each other, so each branch is correct against
the round's starting head; the rebase-then-gate step moves integration risk to the worker; the
orchestrator's gate after every merge catches what slips through; and the hot-spot list tells everybody
where textual conflicts are expected and harmless.

## Order and dependencies (sequential reading)

Tasks are numbered in a valid sequential order: a single worker can simply go 0 → 37. Every task file
begins with its `Depends on` line; if a number in that line is not `done` in the ledger, do not start.

## Review Focus

See [`shared-constraints.md`](shared-constraints.md) (ten items). Task 37 turns them into the final
review. The short version: no data loss on crash/close/failed save, hostile project folders cannot
escape, one undo step per gesture and the engine always matches the project, the pump never blocks, and
the MCP server can only read.

## Starting the work

### Orchestrating agent

```text
You are orchestrating sub-project 4 (app shell) of /home/chris/develop/hai-fa-solutions/infamous-audio-skills.
Plan: docs/superpowers/plans/2026-10-18-app-shell/ (README.md is the index and holds the parallel schedule).

Rules:
- Work through the rounds of the "safe schedule" in README.md. Start the tasks of one round together,
  each in its OWN git worktree and branch (see "Protocol for parallel rounds"), each in a FRESH
  sub-agent or sub-session of the SAME model and harness you are running on. Never reuse a worker's
  context for another task.
- Hand each worker exactly four things and nothing else: shared-constraints.md, its single task file,
  its worktree path, and the name of the integration branch (feat/app-shell). A worker that asks for more
  context is asking for the wrong thing: tell it to use only what it was given, and if that is genuinely
  insufficient, to STOP and report that instead of guessing.
- You alone merge into feat/app-shell and write LEDGER.md (append only: one row per task: number, status
  pending/in-progress/done/blocked, commit hash, one-line note). After any crash or restart, read the
  ledger and resume from the first round with a task that is not done.
- Before each round run the overlap check from README.md. After each merge run `mise run rs-check`;
  if it is red, send the LATER task back to its worker, do not patch the merge yourself.
- Every task is test-first: a task that is green without a red step is not done.
- After each round start a fresh reviewer that reads ONLY that round's merged diff plus
  shared-constraints.md and reports defects; fix them before the next round.
- Never use --no-verify. Never commit to main or design/rust-rewrite. Never push.
- STOP AND ASK THE HUMAN when: an action is irreversible or destructive; a change is security-sensitive;
  you would have to push, merge into main or rebase shared history; a task file is contradicted by the
  real code and the fix is not obvious; the same task has failed twice; sub-project 3 (ui-kit) is not
  merged (Task 0 checks). Report the ledger state when you stop.

Begin with round 1 (Task 0).
```

### Worker prompt (one per task)

```text
You are implementing ONE task of sub-project 4. Read, in this order, and nothing else:
1. docs/superpowers/plans/2026-10-18-app-shell/shared-constraints.md
2. docs/superpowers/plans/2026-10-18-app-shell/task-NN-<name>.md
Your worktree: <path> on branch feat/app-shell-task-NN (based on feat/app-shell). Work only there.
Do every step exactly as written, test first: write the failing test, run it, see it fail for the stated
reason, implement, see it pass. Run `mise run rs-check` before you commit (the task says when a red
gate is expected). Make ONE commit with the message in the task. Then `git rebase feat/app-shell`,
re-run the gate, and report: commit hash, a one-line note, and every place where the plan disagreed with
the code (fix the task file in the same commit). Do not push, merge, or edit LEDGER.md. If the task
cannot be done with what you were given, STOP and say what is missing.
```

### Manual variant

To work on one task yourself: read `shared-constraints.md`, then the task file, then do the steps
exactly as written, in a branch off `feat/app-shell`. Do not read ahead into later tasks — each is
sliced to be understood on its own.
