# ui-kit Follow-ups (Sub-project 3 widget code review) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** Close every finding of the sub-project 3 ui-kit review (I1–I8, M1–M15 and the polish items that fall
out of touched code) so that the widgets behave correctly under real input (fast clicks, HiDPI, lost
releases, disabled controls, assistive technology), so that the binding contract is settled *before* the first
real binding (plugin editor, app shell) is written, and so that the build gates actually gate.

**Architecture:** No new subsystem. Four kinds of change: (1) a test seam — the headless harness learns to route
events through Vizia's real event manager, which is what lets every later fix carry a regression test;
(2) one breaking window for the binding API (`ParamMeta` private fields with a validated builder, a
context-carrying `BindingFailure`, a documented read-your-writes rule with a settle window); (3) per-widget
lanes (dial, slider, toggle, selector, meter) that fix the pointer path first and accessibility second;
(4) gates, tooling and documents. Design decisions are in "Decisions" below.

**Tech Stack:** Rust 1.99 (edition 2024), `vizia_core` / `vizia` `=0.4.0`, `thiserror`. No new crate.

**Spec:** [`../../specs/2026-10-16-ui-kit-design.md`](../../specs/2026-10-16-ui-kit-design.md) (U1–U17).
**Review being closed:** [`../../reviews/2026-10-19-subproject-3-ui-kit-widget-code-review.md`](../../reviews/2026-10-19-subproject-3-ui-kit-widget-code-review.md).
**Original plan:** [`../2026-10-16-ui-kit/`](../2026-10-16-ui-kit/README.md). Constraints, review focus, file
ownership and verified facts: [`shared-constraints.md`](shared-constraints.md).

## Decisions (taken with the user on 2026-10-19)

| # | Review ref | Decision |
|---|---|---|
| D1 | I8 | Implement the bipolar arc, `Dial::show_value(false)`, `spacer` and a configurable meter range. **Defer the vertical meter** to sub-project 5; amend spec §5 (Task 21). Delete dead API that nothing will use. |
| D2 | I5 | Read-your-writes is owned by **both**: the trait documents the requirement and ships a conformance helper (`binding::conformance`); the models additionally ignore host values for 250 ms after `End` unless they equal the last value the widget wrote (Task 6). |
| D3 | I7 | **Guard + tick scheduler + upstream report.** `start_sync` becomes idempotent; the kit offers a tick-based scheduler so no consumer needs a second timer; an upstream issue is *drafted* (not filed — Task 7 stops and asks). No vendored patch. |
| D4 | M14 | Keep `gui` as a default feature (U7). Add `default-members` without the gallery; cache the Skia download in CI. Mirroring the archive needs a hosting decision from the user: Task 3 prepares it and stops short. |
| D5 | I3 | Full accessibility for v1: ranges, `ActionRequest` handling mapped onto the existing input enums, orientation, radio roles, named arrows (Tasks 14–16). |
| D6 | M3 | `BindingFailure { param_id, widget, phase, error }` replaces the bare `BindingError` at the handler boundary — breaking, now (Task 5). |
| D7 | M4 | `ParamMeta` fields private, validated constructors, `MetaError` — breaking, now (Task 2). |
| D8 | I4 | Export the harness behind a `test-support` feature once it is extended (Tasks 1, 19). |
| D9 | I1 | The toggle activates on Vizia's `Press` event, like the selector (Task 11). |
| D10 | I3 vs M13 | `ui-kit` may depend on `accesskit` (gui-gated, same version `vizia_core` pins). Task 4's rule had grouped `accesskit*` with the rendering toolkits and forbidden it in `Layer::UiKit`, which made Task 14–16's `ActionRequest` handling unnameable and untestable: `vizia_core` re-exports only `Action`/`Live`/`Role`. AccessKit is the accessibility data model `vizia_core` itself depends on, not a rendering toolkit. `xtask` allows it for `Layer::UiKit` only, and the `ui-kit-headless` guard rejects it alongside Vizia/Skia. |
| D11 | I8 (arc) | **Vizia is consumed from our fork** (`Hai-Fai-Solutions/vizia`), branch `fix/arc-track-rendering` — the commit the crates.io `0.4.0` release was cut from plus the `ArcTrack` rendering fixes (the centred-arc sweep, and the background track's `useCenter` wedge). Upstream `main` was rejected: it pulls `skia-bindings 0.99.0`, whose feature set has no prebuilt release, so Skia would be compiled from source and CI's 45 minute budget would not survive. `Cargo.lock` pins the exact commit; the manifest names the branch so the patch flows. The fork carries **only** the `ArcTrack` patches — D3's "no vendored patch" still holds for the `modify_timer` defect. |
| – | scope | All important and minor findings; polish P1, P2, P3, P6, P7, P8 where the touched code is already open. P4, P5, P9, P10 are accepted and recorded (Task 21). |
| – | branch | Integration branch `feat/ui-kit-followups` from `design/rust-rewrite`; merged back at the end. CI `continue-on-error` on the gallery smoke steps **stays** until a real runner has passed once (recorded as a dated item, Task 3). |

## Not in this plan

Visual/interactive verification on a real window (no display), macOS/Wayland/fractional-scaling checks, a real
nice-plug or app `ParamBinding`, assistive-technology runs, plugin-editor threading under a DAW, the upstream
fix itself. They are listed in the review under "Not verified" and carried into sub-project 4/5 prerequisites
by Task 21.

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| 0 — Preparation | 0 | Branch, baseline, re-probe of the source-read claims |
| A — Foundations | 1–4 | Real-routing harness (I4b); `ParamMeta` + range validation (M4, M1); CI/build gates (M11, M14); UI boundary rules in `arch-check` (M13) |
| B — Binding and shared services | 5–8 | `BindingFailure` + controller latch (M3, M5); read-your-writes (I5); idempotent sync + scheduler (I7); theme contract + contrast (M6, M7) |
| C — Widget input paths | 9–13 | Dial, slider, toggle, selector, meter: the pointer/keyboard path, regression tests, lost-release recovery, event consumption, numeric guards |
| D — Accessibility and spec gaps | 14–17 | Dial (a11y, bipolar arc, `show_value`), slider, toggle + selector a11y, `spacer` |
| E — Surface | 18–20 | Gallery hardening + `install`; exported harness; API surface and de-duplication |
| F — Closure | 21 | Spec amendments, doc drift, review closure table |

22 tasks (0–21).

## Task index

| Task | Finding | Content | File |
|---|---|---|---|
| 0 | – | Branch, baseline, re-probe Vizia claims | [task-00](task-00-baseline-and-probes.md) |
| 1 | I4 (b, c) | Harness routes events through the real `EventManager` | [task-01](task-01-harness-real-routing.md) |
| 2 | M4, M1 (range) | `ParamMeta` private fields, `MetaError`, `ValueRange` validation | [task-02](task-02-param-meta-and-range-validation.md) |
| 3 | M11, M14 | CI and `rs-check` gates, `default-members`, Skia cache | [task-03](task-03-ci-and-build-gates.md) |
| 4 | M13 | `arch-check` guards the UI toolkit boundary | [task-04](task-04-arch-check-ui-boundary.md) |
| 5 | M3, M5, I5b | `BindingFailure`, per-gesture fault latch, controller tests | [task-05](task-05-binding-failure-and-controller.md) |
| 6 | I5a/c/d | Read-your-writes: trait rule, conformance helper, settle window | [task-06](task-06-read-your-writes.md) |
| 7 | I7 | Idempotent `start_sync`, tick scheduler, upstream draft | [task-07](task-07-sync-guard-and-scheduler.md) |
| 8 | M6, M7 | Theme contract allow-list, class cross-check, contrast tokens | [task-08](task-08-theme-contract-and-contrast.md) |
| 9 | I2, I6, M2, M8, I4 | Dial input path | [task-09](task-09-dial-input-path.md) |
| 10 | I6, M2, M8, I4 | Slider input path | [task-10](task-10-slider-input-path.md) |
| 11 | I1, M8, P7 | Toggle on `Press` | [task-11](task-11-toggle-on-press.md) |
| 12 | M8, M9 | Selector input path | [task-12](task-12-selector-input-path.md) |
| 13 | M1, M10, I8 | Meter: validated ballistics, configurable range, hot/a11y fixes | [task-13](task-13-meter.md) |
| 14 | I3, I8 | Dial a11y, bipolar arc, `show_value` | [task-14](task-14-dial-a11y-and-arc.md) |
| 15 | I3 | Slider a11y | [task-15](task-15-slider-a11y.md) |
| 16 | I3 | Toggle and selector a11y | [task-16](task-16-toggle-and-selector-a11y.md) |
| 17 | I8 | `spacer` | [task-17](task-17-spacer.md) |
| 18 | M12, M6, P2, P3, P6 | Gallery hardening, `install` returns `Result`, root class | [task-18](task-18-gallery-and-install.md) |
| 19 | D8, M15 | Export the harness (`test-support`) | [task-19](task-19-export-harness.md) |
| 20 | P1, P8 | Shared pointer-gesture core, API surface | [task-20](task-20-pointer-core-and-api-surface.md) |
| 21 | M15, closure | Spec amendments, doc drift, closure table | [task-21](task-21-docs-and-closure.md) |

Each task file carries its own Files/Interfaces and test-first steps and starts with a `Depends on` line; a
worker reads exactly two files: `shared-constraints.md` and its task file.

## Sub-project 4 / 5 gates

Nothing here blocks sub-project 4's *start*, but the review advised fixing **I1, I2, I5, I6, I7 before the app
or a plugin editor builds on the widgets**, and the D2/D6/D7 breaking changes are cheap only while the gallery
is the sole consumer. So: **Tasks 2, 5, 6, 7 gate any code that implements `ParamBinding` or builds a
`Controller`; Tasks 9–11 gate shipping the widgets in the app.** Types that change shape (the app-shell plan
must use the new ones):

| Task | Changes | Who must see it |
|---|---|---|
| 2 | `ParamMeta` fields private (`id()`, `name()`, …); `ParamMeta::{continuous,stepped,toggle,choice}` return `Result<_, MetaError>` | any `ParamBinding` implementer, `param_panel` callers |
| 5 | `ErrorHandler = Rc<dyn Fn(&BindingFailure)>`; `Controller::widget(&'static str)` | the composition root's logger |
| 6 | `ParamBinding` docs require optimistic read-your-writes; `binding::conformance::check` | every binding implementer (run it in their tests) |
| 7 | `start_sync` idempotent; `gui::Ticker` scheduler | app shell periodic work (autosave, polling): use the ticker, never `add_timer` |
| 18 | `install(..) -> Result<(), ThemeError>` | app shell bootstrap |
| 19 | feature `test-support` exports `gui::testing::Harness` | app shell and plugin editor tests |

## Parallel execution

Sequentially this is 22 tasks. The dependency graph allows **8 rounds** with at most four workers at once.

### Dependency graph

*Needs* = direct prerequisites (code or a file-ordering rule marked ◦). *Files* decides overlap; the hot-spot
letters are explained below the table.

| Task | Needs | Crates / files touched | Hot spots |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | `gui/testing.rs` | – |
| 2 | 0 | `binding/{meta,mod,memory}.rs`, `value/range.rs`, every reader of `meta.*` fields: `input/{dial,slider}`, `model/selector.rs`, `gui/{dial,slider,selector,panel,toggle}.rs`, `apps/gallery/src/main.rs` | **G**, **B** |
| 3 | 0 | `.github/workflows/ci.yml`, `mise.toml`, root `Cargo.toml` | – |
| 4 | 0 | `xtask/src/arch.rs` | – |
| 5 | 2 | `binding/{error,mod}.rs`, `input/controller.rs`, `gui/panel.rs`, `apps/gallery/src/main.rs` | **G**, **B** |
| 6 | 2 | `binding/{traits,memory,conformance,mod}.rs`, `input/{dial/mod,slider}.rs`, `model/{toggle,selector}.rs` | **B**, **M** |
| 7 | 0 | `gui/sync.rs`, `gui/mod.rs`, `docs/upstream/` | **R** |
| 8 | 0 | `tests/theme_contract.rs`, `theme/mod.rs`, `assets/themes/*.css` | **C** |
| 9 | 1, 5, 6 | `gui/dial.rs`, `input/dial/*`, `input/continuous.rs`, `value/normalized.rs` | **M** |
| 10 | 1, 5, 6 | `gui/slider.rs`, `input/slider.rs` | **M** |
| 11 | 1, 5 | `gui/toggle.rs`, `model/toggle.rs` | – |
| 12 | 1, 5 | `gui/selector.rs`, `model/selector.rs`, `gui/panel.rs`, gallery call line if any | **G** |
| 13 | 1, 8 | `model/meter.rs`, `gui/meter.rs`, `assets/themes/widgets.css` | **C** |
| 14 | 9 | `gui/dial.rs`, `input/dial/mod.rs` | **M** |
| 15 | 10 | `gui/slider.rs` | – |
| 16 | 11, 12 | `gui/toggle.rs`, `gui/selector.rs` | – |
| 17 | 0 | `gui/layout.rs`, `gui/mod.rs` | **R** |
| 18 | 7, 13, 14, 17, 19 | `apps/gallery/**`, `gui/{theme,fonts}.rs`, `assets/fonts/` | **G** |
| 19 | 1, 9–12 | `Cargo.toml` (ui-kit), `lib.rs`, `gui/{mod,testing}.rs`, `mise.toml` | **R** |
| 20 | 14, 15 | `input/{dial/*,slider,continuous,mod}.rs` | **M** |
| 21 | all | docs, spec, review, `ARCHITECTURE.md`, old plan | – |

**G** = `apps/gallery/src/main.rs`: edited only by Tasks 2 (accessor ripple), 5 (handler type), 12 (the `Selector::new` call line, if it
exists) and 18 (owner) — strictly in that order and never in the same round; no other task changes the gallery, which is why every widget lane keeps its public
signatures stable. **B** = `binding/mod.rs`: one `pub use` line per task (benign). **M** = `input/dial/mod.rs`
and `input/slider.rs` (models): Tasks 6 → 9/10 → 14 → 20 in that order, never two at once. **R** =
`gui/mod.rs` (re-export lines, benign). **C** = `assets/themes/widgets.css` and the theme contract test: 8 → 13
→ (14 only if unavoidable); the cross-check added by Task 8 fails the build when a later task renames a class
without its selector, so the order is enforced by the compiler of the process, not by memory.

### The safe schedule (disjoint files; recommended)

Run the tasks of one row together, merge them all, run the gate, then start the next row.

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | creates `feat/ui-kit-followups`, re-probes the source-read claims |
| 2 | 1 ∥ 2 ∥ 3 ∥ 4 | harness / meta + gallery ripple / CI / xtask — disjoint |
| 3 | 5 ∥ 6 ∥ 7 ∥ 8 | handler + gallery / models + conformance / sync / theme — ⚠ **B** one line each |
| 4 | 9 ∥ 10 ∥ 11 ∥ 12 | dial / slider / toggle / selector input paths — disjoint (`panel.rs` only in 12) |
| 5 | 13 ∥ 14 ∥ 15 ∥ 16 | meter / dial a11y + arc / slider a11y / toggle + selector a11y — **C**: 13 owns the css |
| 6 | 17 ∥ 19 ∥ 20 | spacer / harness export / pointer core + API surface — ⚠ **R** one line each |
| 7 | 18 | gallery shows everything; needs 7, 13, 14, 17 and the exported harness of 19 |
| 8 | 21 | |

Critical path: 0 → 1 → 9 → 14 → 18 → 21 (Task 18 needs 7, 13, 14, 17 and 19; Task 20 is off the path). The tasks sub-project 4
cares about (2, 5, 6, 7) are done after round 3.

### Protocol for parallel rounds

Integration branch `feat/ui-kit-followups` (created by Task 0 from `design/rust-rewrite`; never `main`, never
`design/rust-rewrite` directly), task branches `feat/ui-kit-followups-task-NN`, worktrees
`../infamous-audio-skills-wt/task-NN`. **That directory is shared with other agents' plans** (the app-shell
plan names the same location): create and remove only your own `task-NN` directories and use only the
`target/` subdirectory as the shared `CARGO_TARGET_DIR`; never delete anything else there.

1. **Pre-flight overlap check.** Before dispatching a round, the orchestrator compares the tasks' `Files:`
   blocks with each other and with the hot-spot list. Two tasks that name the same file in one round do not
   run together — move one to the next round and note it in the ledger.
2. **One worktree per task** from the current head of the integration branch:
   `git worktree add ../infamous-audio-skills-wt/task-NN -b feat/ui-kit-followups-task-NN feat/ui-kit-followups`.
3. **Workers see exactly three things:** `shared-constraints.md`, their task file, the ledger path. They do
   not write the ledger; they report a one-line note and the commit hash.
4. **Every call sets the shared target and the directory** (a fresh shell per call):
   `cd <worktree> && export CARGO_TARGET_DIR=<abs>/infamous-audio-skills-wt/target && …`. A `target/` inside a
   worktree is a defect.
5. **Gate per task, not per round:** `cargo fmt --all --check`, `cargo clippy -p infamous-ui-kit
   --all-targets -- -D warnings`, `cargo test -p infamous-ui-kit` (and `--no-default-features` when the task
   touches headless code), plus the crates the task names. The full `mise run rs-check` runs once per round
   on the merged result with **no worker running**, because the workspace gate compiles Skia and times out
   under load.
6. **Merge order inside a round** is ascending task number, `git merge --no-ff`; on a conflict outside the
   hot-spot list stop and ask. After the merges: gate, then append the Log line to `LEDGER.md`, then
   `git worktree remove` the round's worktrees and delete their branches.
7. **Timing tests** (`SCROLL_IDLE` sleeps, `Instant` deadlines) can flake under shared-target load. Rerun
   once; if it still fails, it is real. Never raise a timeout to hide it.
8. **Reviewers.** After each phase a fresh reviewer reads only that phase's diff plus `shared-constraints.md`
   and reports defects; fix before the next phase. A worker never reviews its own task. (Phase boundaries
   coincide with rounds 3, 5, 7.)
9. **Stop and ask the human** when: an action is irreversible or outward-facing (filing an upstream issue,
   hosting a Skia mirror, pushing, merging into `design/rust-rewrite`); a task is contradicted by the code
   and the fix is not obvious; the same task failed twice; a hot-spot conflict is not mechanical.

### Orchestrating agent

Copy-paste this prompt. It is harness-agnostic and names no model.

```text
You are implementing docs/superpowers/plans/2026-10-19-ui-kit-followups/ (closing the sub-project 3
ui-kit review) in /home/chris/develop/hai-fa-solutions/infamous-audio-skills.

Rules:
- Read README.md ("Parallel execution") and LEDGER.md first; resume from the first round whose tasks are not
  all `done`.
- Each task runs in a FRESH worker of the same harness you run on, in its own worktree, with exactly three
  inputs: shared-constraints.md, the task file, the ledger path. A worker that needs more must STOP and say
  so rather than guess.
- Only you write LEDGER.md (append a Log line per merged round; never rewrite rows).
- Every behavioural task is test-first: the failing test is written, run and seen to fail for the reason the
  task states. Characterization tasks use the mutation check the task gives; mutations are applied to a
  backup-copied file and restored from the copy, never with `git checkout` of a file with other edits.
- Never commit to main or design/rust-rewrite. Never push. Never use --no-verify.
- Run rounds as the README schedules them; run the full gate once per merged round with no worker running.
- Stop and ask the human on the conditions in "Protocol for parallel rounds", item 9.

Begin with Task 0.
```
