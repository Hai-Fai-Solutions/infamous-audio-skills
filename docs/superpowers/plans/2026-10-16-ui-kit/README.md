# ui-kit (Sub-project 3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time.

**Goal:** A reusable Vizia component library, `crates/ui-kit`, that the desktop app and the CLAP
plugin editors share: free-running and stepped radial dials, labelled sliders with margin labels and
a live status value, meters, toggles, selectors and layout helpers, driven through one
`ParamBinding` trait with begin/set/end gesture semantics, and styled by CSS themes (dark and light,
user overrides, reload at runtime). Linux and macOS.

**Architecture:** One crate with two layers. The **headless core** (value mapping, steps, text
formatting, the binding trait, input state machines for dial and slider, meter ballistics, toggle and
selector models, theme data) has no Vizia dependency and is tested without a window. Behind the
default `gui` feature, thin Vizia **views** translate window events into model input, run the
resulting `Effect`s through a `Controller` against the binding, and draw from the model. A pull-based
30 Hz `SyncTick` keeps widgets in step with their bindings and meters. Themes are class-scoped CSS
token sets (`.ui-theme-dark`, `.ui-theme-light`) plus one widget stylesheet that may use colours only
through tokens. `apps/gallery` shows every widget.

**Tech Stack:** Rust 1.99 (edition 2024), `vizia_core =0.4.0` (MIT, signal-based API, Skia renderer),
`vizia =0.4.0` with the winit backend in the gallery only, `thiserror`, GitHub Actions on Ubuntu and
macOS (Xvfb for the Linux smoke test).

**Spec:** [`../../specs/2026-10-16-ui-kit-design.md`](../../specs/2026-10-16-ui-kit-design.md)
(decisions U1-U17, the list of "Decisions needing the user" is at its top). Constraints, verified
Vizia facts and the review focus: [`shared-constraints.md`](shared-constraints.md).

## Provenance — read before starting

The spec was written first. Then every Rust source in Tasks 4-23 was compiled, linted
(`clippy -D warnings`) and tested in a scratch crate outside the repository (95 unit tests and 4
contract tests green; the headless build proved free of Vizia; the gallery compiled), and the Vizia
behaviours the plan leans on were checked by experiment against the 0.4.0 registry source (theme
scoping by root class, headless event delivery, the root-entity `toggle_class` pitfall). The code in
the task files is therefore not speculative, but:

- it has **never run inside this workspace** (rustc 1.99, the real lint table, `cargo deny`, the
  pre-commit hooks), so the first `mise run rs-check` of a task may find small differences; fix them
  and keep the plan file in step;
- nobody has **seen** a rendered widget: CSS values, arc direction and layout are checked visually in
  Task 23 and in CI screenshots (Task 24);
- macOS and Wayland were not available.

Where the plan and reality differ, **the plan is wrong**: fix the plan file in the same commit as
the code.

## Progress record — the checkboxes were never ticked

The `- [ ]` boxes in the task files of this plan were **not** ticked: all 154 of them are still
empty, and they will stay that way. The record of what was actually done is

- this plan's [`LEDGER.md`](LEDGER.md) (one row per task, with the commit hash), and
- the follow-up ledger
  ([`../2026-10-19-ui-kit-followups/LEDGER.md`](../2026-10-19-ui-kit-followups/LEDGER.md)),
  which records the review of this plan's output and the fixes that followed it
  ([`../2026-10-19-ui-kit-followups/`](../2026-10-19-ui-kit-followups/)).

The follow-up plan
([`../2026-10-19-ui-kit-followups/`](../2026-10-19-ui-kit-followups/)) closed the code review of
2026-10-19; its closure table, in
[`../../reviews/2026-10-19-subproject-3-ui-kit-widget-code-review.md`](../../reviews/2026-10-19-subproject-3-ui-kit-widget-code-review.md),
names the commit behind every finding.

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| A — Skeleton | 0-3 | Verified Vizia API and repo state, pinned layer rules, the dependency-policy decision (`BSL-1.0`, five unmaintained crates), the crate with its headless guard |
| B — Value core | 4-6 | `Normalized`, `ValueRange` (linear, log, power), `Steps`, `ValueFormat` |
| C — Binding and input logic | 7-14 | `ParamBinding`/`ParamMeta`/`MemoryBinding`, effects, gesture tracker, controller, the dial model (free and stepped), the slider model, meter ballistics, toggle and selector models |
| D — Theme | 15-16 | Tokens, `ThemeId`, CSS contract tests; sync timer, test harness, `install` and `ThemeManager` |
| E — Widgets | 17-22 | Dial, slider (track and labelled), meter, toggle/bypass, selector, layout helpers and `param_panel` |
| F — Gallery, CI, fonts, editors | 23-26 | `apps/gallery`, CI on Linux and macOS, bundled fonts (optional), the plugin-editor spike and usage guide |

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Verify the repo; pin and check the Vizia API; licence probe | [task-00-repo-and-api-inventory.md](task-00-repo-and-api-inventory.md) |
| 1 | Pin the `ui-kit` layer rules in `xtask arch-check` | [task-01-arch-check-rules.md](task-01-arch-check-rules.md) |
| 2 | Dependency policy: allow `BSL-1.0`, acknowledge five unmaintained crates; pin `vizia_core` | [task-02-licence-policy.md](task-02-licence-policy.md) |
| 3 | The `ui-kit` crate skeleton and the headless guard | [task-03-crate-skeleton.md](task-03-crate-skeleton.md) |
| 4 | `Normalized` and `ValueRange` | [task-04-normalized-and-range.md](task-04-normalized-and-range.md) |
| 5 | `Steps` | [task-05-steps.md](task-05-steps.md) |
| 6 | `ValueFormat` | [task-06-value-format.md](task-06-value-format.md) |
| 7 | `ParamBinding`, `ParamMeta`, `MemoryBinding` | [task-07-param-binding.md](task-07-param-binding.md) |
| 8 | `Effect`, `GestureTracker`, `Controller` | [task-08-effects-gesture-controller.md](task-08-effects-gesture-controller.md) |
| 9 | Shared drag, scroll and key constants | [task-09-shared-input-constants.md](task-09-shared-input-constants.md) |
| 10 | The dial model: free-running | [task-10-dial-model-continuous.md](task-10-dial-model-continuous.md) |
| 11 | The dial model: stepped | [task-11-dial-model-stepped.md](task-11-dial-model-stepped.md) |
| 12 | The slider model | [task-12-slider-model.md](task-12-slider-model.md) |
| 13 | Meter ballistics | [task-13-meter-model.md](task-13-meter-model.md) |
| 14 | Toggle and selector models | [task-14-toggle-and-selector-models.md](task-14-toggle-and-selector-models.md) |
| 15 | Theme tokens, `ThemeId`, CSS contract tests | [task-15-theme-assets-and-contract.md](task-15-theme-assets-and-contract.md) |
| 16 | GUI foundation: sync, harness, theme installation | [task-16-gui-foundation-and-theme-install.md](task-16-gui-foundation-and-theme-install.md) |
| 17 | The dial view | [task-17-dial-view.md](task-17-dial-view.md) |
| 18 | The slider track and the labelled slider | [task-18-slider-views.md](task-18-slider-views.md) |
| 19 | The meter view | [task-19-meter-view.md](task-19-meter-view.md) |
| 20 | The toggle and bypass view | [task-20-toggle-view.md](task-20-toggle-view.md) |
| 21 | The selector view | [task-21-selector-view.md](task-21-selector-view.md) |
| 22 | Layout helpers and the generated parameter panel | [task-22-layout-and-param-panel.md](task-22-layout-and-param-panel.md) |
| 23 | The widget gallery app | [task-23-gallery-app.md](task-23-gallery-app.md) |
| 24 | CI: Linux packages, headless guard, Xvfb smoke test | [task-24-ci-and-mise.md](task-24-ci-and-mise.md) |
| 25 | Bundled fonts (optional, decision U3) | [task-25-bundled-fonts.md](task-25-bundled-fonts.md) |
| 26 | Plugin-editor embedding spike and the usage guide | [task-26-editor-embedding-spike.md](task-26-editor-embedding-spike.md) |

Each task file carries its own Files/Interfaces and the full test-first steps, so a worker reads
exactly two files per task: `shared-constraints.md` and that task file.

## Order and dependencies

Tasks are numbered in the order they must run. Almost every task edits a `mod.rs` or `lib.rs` that
the previous one touched, so run them one at a time. The real dependencies:

- **A** is strictly ordered; 2 needs the human's answer to U1; 3 needs 2 (a green `cargo deny`).
- **B**: 4 first; 5 needs 4; 6 is independent but goes last so `value/mod.rs` is finished.
- **C**: 7 needs 4-6; 8 needs 7; 9 needs 4; 10 needs 8 and 9; 11 needs 10; 12 needs 8 and 9; 13 needs
  nothing but its place in the `model` module; 14 needs 8 and 13.
- **D**: 15 needs 3; 16 needs 15 (and builds Vizia for the first time: expect a long compile).
- **E**: 17 needs 10, 11, 16; 18 needs 12, 17; 19 needs 13; 20 and 21 need 14 and 17; 22 needs 17-21.
- **F**: 23 needs 22; 24 needs 23 and a human to run CI; 25 needs 16 and 23 and U3; 26 needs everything
  and ends with a question to the human (U2).

If a task turns out to be wrong, fix the plan file in the same commit as the code, so the next
worker does not inherit the defect.

## Review Focus

See the "Review Focus" section of [`shared-constraints.md`](shared-constraints.md). The short
version: every gesture that begins ends (also when the widget is disabled or dropped, or the binding
fails); nothing that changes nothing creates an undo step; a stepped dial rests on a step and sends
the host-normalised value; the host never fights the user and the toolkit never echoes; the headless
core stays free of Vizia; colours only come from tokens.

## Starting the work

### Orchestrating agent

Copy-paste this prompt. It is harness-agnostic: it does not use Claude-specific subagents or
features, and it names no model, so it works with whatever harness and model the orchestrator
itself is running on.

```text
You are implementing docs/superpowers/plans/2026-10-16-ui-kit/ (sub-project 3, ui-kit) of the Rust
rewrite in /home/chris/develop/hai-fa-solutions/infamous-audio-skills, starting from branch
design/rust-rewrite.

Rules:
- Work one task at a time. Each task runs in a FRESH sub-agent or sub-session of the SAME model and
  harness you are running on. Do not use a different model, and do not reuse a context between
  tasks.
- Hand each fresh worker exactly three things and nothing else:
    1. docs/superpowers/plans/2026-10-16-ui-kit/shared-constraints.md
    2. the single task file for its task
    3. the path of the progress ledger
  A worker that asks for more context is asking for the wrong thing: tell it to use only what it
  was given, and if that is genuinely insufficient, to STOP and report that instead of guessing.
- Maintain docs/superpowers/plans/2026-10-16-ui-kit/LEDGER.md: one row per task with the task
  number, its status (pending / in-progress / done / blocked), the commit hash, and a one-line
  note. Append, never rewrite history. The ledger is what survives context loss: after any crash,
  interruption or restart, read the ledger and resume from the first task that is not `done`.
- Every task is test-first: write the failing test, run it, watch it fail for the reason the task
  file states, implement, run it green. A task that is green without a red step is not done
  (Task 1's guard tests and Task 3's guard are the documented exceptions: they say how to prove they
  bite instead).
- `mise run rs-check` must be green before every commit. Commit once per task, with the commit
  message the task file gives. Never use --no-verify. Never commit to main or design/rust-rewrite;
  Task 0 creates feat/ui-kit and all work happens there. Never push.
- After each phase completes (A: tasks 0-3, B: 4-6, C: 7-14, D: 15-16, E: 17-22, F: 23-26), start
  another fresh reviewer that reads ONLY that phase's git diff, plus
  docs/superpowers/specs/2026-10-16-ui-kit-design.md and shared-constraints.md, and reports defects
  against the "Review Focus" list. Fix what it finds (as an extra commit on the same branch) before
  starting the next phase. Do not let a worker review its own task.
- STOP AND ASK THE HUMAN when: an action is irreversible or destructive; a change is
  security-sensitive (for example a RustSec advisory on a Vizia dependency); you would have to push,
  merge or rebase; a task file is contradicted by the real code or by Vizia and the fix is not
  obvious; the same task has failed twice; or a task says so. The planned human decisions are:
  U1 before Task 2 (allow BSL-1.0 and acknowledge five unmaintained-crate advisories — the original two plus the three Task 0 found, human-approved 2026-10-18), U3 before Task 25 (bundle Inter), the first CI run after Task
  24, and U2 at the end of Task 26 (how plugin editors embed). Report state from the ledger when you
  stop.

Begin with Task 0.
```

### Manual variant

To work on a single task yourself: read `shared-constraints.md`, then the task file, then do the
steps exactly as written. Update the ledger row before you commit. Do not read ahead into later
tasks — the plan is deliberately sliced so that each task is understandable on its own. The first
time you build with the `gui` feature, expect several minutes and a few GB of disk (Skia).
