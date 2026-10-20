# Waveform Editor (Sub-project 5) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** See every stem as a waveform in an Editor tab, mark named regions, jump to and loop them,
and export a region as a mixdown or as stems, optionally repeated N times.

**Architecture:** `Region` lives in the domain and is edited through undoable commands like every
other project change. Peaks are a persisted multi-resolution file per cache entry, built by a
background job (`PeakStore` port, `FilePeakStore` adapter, `dsp::PeakBuilder`). The region export
reuses the export job with a loop-aware offline render. `ui-kit` gets a headless timeline model and
generic views (`Waveform`, `Ruler`, `RegionBar`, `Playhead`, `TextField`); the desktop app maps the
domain onto them in a headless editor model and a bottom area with Editor and Rack tabs.

**Tech Stack:** Rust 1.99 (edition 2024), Vizia (git fork pinned by sub-project 3) with custom
`View::draw`, `ui-kit`, `serde_json` (storage, legacy import), the existing jobs, engine and
audio-files adapters.

**Spec:** [`../../specs/2026-10-20-waveform-editor-design.md`](../../specs/2026-10-20-waveform-editor-design.md)
(decisions W1–W14). Constraints, review focus and file structure:
[`shared-constraints.md`](shared-constraints.md).

## Provenance — read before starting

This plan was written **without compiling any of its code**, from the code of `feat/app-shell` at
`7068374` (sub-project 4, Tasks 0–34 merged; 35–37 still open at the time). Consequences:

- **Sub-project 4 must be merged into `design/rust-rewrite` before Task 0 starts.** Task 0 stops
  otherwise. If Tasks 35–37 changed a type this plan uses, the task file is wrong: fix it in the same
  commit as the code.
- Task 0 records the real Vizia API (custom drawing, scroll events, `Textbox`) and the facts of the
  old v0.11.0 files in `api-inventory.md`; Tasks 13–21 rely on it.
- Every task is test-first. Transcribing the given implementation is no excuse to skip red.
- UI tasks (19–21) have a tested headless layer and thin views; their acceptance includes a short
  manual walkthrough written into the task.

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| A — Preparation | 0 | Verified repo, API inventory, old-format facts |
| B — Domain and DSP | 1–4 | `Region`, project regions, peak pyramid, unity finalise, loop-aware offline render |
| C — Application | 5–10 | region commands, `CancelGesture`, peaks job, export paths, region export, legacy regions |
| D — Adapters | 11–13 | `project.json` v2, `FilePeakStore`, old `regions.json` reader |
| E — ui-kit | 14–17 | timeline model, `Waveform`, `Ruler`/`RegionBar`/`Playhead`, `TextField` |
| F — Desktop | 18–21 | editor model and wiring, bottom tabs, Editor tab, region strip/export/rename |
| G — Finish | 22 | headless walk, smoke test, docs, the sub-project 5 review |

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Verify the repo; Vizia and old-format inventory | [task-00](task-00-repo-and-api-inventory.md) |
| 1 | `domain`: `RegionId`, `RegionName`, `RegionColour`, `Region` | [task-01](task-01-region-values.md) |
| 2 | `domain`: the project holds regions | [task-02](task-02-project-regions.md) |
| 3 | `dsp`: `PeakBuilder` and `PeakPyramid` | [task-03](task-03-peak-pyramid.md) |
| 4 | Unity finalise and the loop-aware offline render | [task-04](task-04-looped-render.md) |
| 5 | `application`: region commands | [task-05](task-05-region-commands.md) |
| 6 | `application`: `CancelGesture` | [task-06](task-06-cancel-gesture.md) |
| 7 | `application`: `PeakStore` port and the peaks job | [task-07](task-07-peaks-job.md) |
| 8 | `ProjectRepository::export_path` (port, fake, folder repository) | [task-08](task-08-export-path.md) |
| 9 | `application`: `ExportRegion` | [task-09](task-09-region-export.md) |
| 10 | `application`: regions in the legacy import | [task-10](task-10-legacy-regions-session.md) |
| 11 | `storage`: `project.json` format 2 | [task-11](task-11-storage-v2.md) |
| 12 | `audio-files`: `FilePeakStore` | [task-12](task-12-file-peak-store.md) |
| 13 | `legacy-import`: old `regions.json` and `beats.json` | [task-13](task-13-legacy-regions-reader.md) |
| 14 | `ui-kit`: headless timeline model | [task-14](task-14-timeline-model.md) |
| 15 | `ui-kit`: `Waveform` view | [task-15](task-15-waveform-view.md) |
| 16 | `ui-kit`: `Ruler`, `RegionBar`, `Playhead` views | [task-16](task-16-ruler-regionbar-playhead.md) |
| 17 | `ui-kit`: `TextField` | [task-17](task-17-text-field.md) |
| 18 | `desktop`: editor model, peaks cache, bootstrap wiring | [task-18](task-18-editor-model.md) |
| 19 | `desktop`: bottom area with Editor and Rack tabs | [task-19](task-19-bottom-tabs.md) |
| 20 | `desktop`: the Editor tab | [task-20](task-20-editor-tab.md) |
| 21 | `desktop`: region strip, export dialog, stem rename | [task-21](task-21-region-strip-and-rename.md) |
| 22 | Headless walk, smoke test, docs and the review | [task-22](task-22-walk-docs-review.md) |

## Parallel execution

Sequentially this is 23 tasks. The dependency graph allows **14 rounds** with at most four workers.

### Dependency graph

| Task | Needs | Crates touched | Conflict-prone shared files |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | domain | `domain/src/lib.rs` |
| 2 | 1 | domain | `domain/src/{lib,project}.rs` |
| 3 | 0 | dsp | `dsp/src/lib.rs` |
| 4 | 0 | dsp, application, engine, desktop (`export.rs`) | `dsp/src/lib.rs`, **A** |
| 5 | 2 | application | **A** |
| 6 | 5 | application | **A** |
| 7 | 3 | application | **A** |
| 8 | 0 | application, storage | **A**, `storage/src/repository.rs` |
| 9 | 4, 5, 8 | application | **A** |
| 10 | 2, 5 | application | **A**, `session/import.rs` |
| 11 | 2 | storage | `storage/src/{format,convert}.rs` |
| 12 | 3, 7 | audio-files | `audio-files/src/lib.rs` |
| 13 | 10 | legacy-import | `legacy-import/src/scan.rs`, `Cargo.toml` of the crate |
| 14 | 0 | ui-kit | **K** |
| 15 | 14 | ui-kit | **K** |
| 16 | 14 | ui-kit | **K** |
| 17 | 0 | ui-kit | **K** |
| 18 | 5, 6, 7, 9, 10, 11, 12, 13 | desktop | **D** |
| 19 | 18 | desktop | **D** |
| 20 | 15, 16, 19 | desktop | **D** |
| 21 | 17, 20 | desktop | **D** |
| 22 | all | desktop tests, docs | – |

### The safe schedule

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | stops if sub-project 4 is not merged |
| 2 | 1 ∥ 3 ∥ 8 ∥ 14 | domain / dsp / application+storage / ui-kit |
| 3 | 2 ∥ 4 ∥ 15 ∥ 17 | ⚠ 15 and 17 both append to `gui/mod.rs` and the token files (**K**) |
| 4 | 5 ∥ 11 ∥ 16 | application / storage / ui-kit |
| 5 | 6 | application chain |
| 6 | 7 | |
| 7 | 9 ∥ 12 | application / audio-files |
| 8 | 10 | |
| 9 | 13 | |
| 10 | 18 | desktop; builds Skia (slow) |
| 11 | 19 | |
| 12 | 20 | |
| 13 | 21 | |
| 14 | 22 | |

The application chain 5 → 6 → 7 → 9 → 10 shares the **A** hot spots; it is kept serial so no round
has two application tasks.

### Protocol for parallel rounds

The protocol of sub-project 4 applies unchanged (see
[`../2026-10-18-app-shell/README.md`](../2026-10-18-app-shell/README.md), "Protocol for parallel
rounds"), with these names:

- Integration branch: **`feat/waveform-editor`**, created once from `design/rust-rewrite` after
  sub-project 4 is merged there.
- Worktree per task: `git worktree add ../infamous-audio-skills-wt/wf-NN -b feat/waveform-editor-task-NN feat/waveform-editor`.
- GUI tasks (15–17, 19–21) build Skia (about 3.5 GB of `target/`): at most two at a time, or share
  `CARGO_TARGET_DIR`.
- Append conflicts in **A**, **D**, **K**: keep both sides' additions; `Cargo.lock` is regenerated,
  never hand-merged; the gate decides.
- A reviewer per round reads only that round's merged diff plus `shared-constraints.md`. After rounds
  4, 9 and 13 add a second look at the seams (the commands↔model mapping, the peaks keying, the
  timeline↔editor wiring).

## Starting the work

### Orchestrating agent

```text
You are orchestrating sub-project 5 (waveform editor) of /home/chris/develop/hai-fa-solutions/infamous-audio-skills.
Plan: docs/superpowers/plans/2026-10-20-waveform-editor/ (README.md is the index and holds the schedule).

Rules:
- Work through the rounds of the "safe schedule" in README.md. Start the tasks of one round together,
  each in its OWN git worktree and branch, each in a FRESH sub-agent of the SAME model. Never reuse a
  worker's context for another task.
- Hand each worker exactly four things: shared-constraints.md, its single task file, its worktree
  path, and the integration branch name (feat/waveform-editor). Tasks 13-21 may also read
  api-inventory.md (their task file says so).
- You alone merge into feat/waveform-editor (git merge --no-ff, task-number order within a round)
  and write LEDGER.md (append only). After any restart, read the ledger and resume at the first
  round with a task that is not done.
- After each merge run `mise run rs-check`; if it is red, send the LATER task back to its worker.
- Every task is test-first: a task that is green without a red step is not done.
- After each round start a fresh reviewer on that round's merged diff plus shared-constraints.md;
  fix its findings before the next round.
- Never use --no-verify. Never commit to main or design/rust-rewrite. Never push.
- STOP AND ASK THE HUMAN when: sub-project 4 is not merged (Task 0 checks); an action is
  irreversible; a task file is contradicted by the code and the fix is not obvious; the same task
  failed twice. Report the ledger state when you stop.

Begin with round 1 (Task 0).
```

### Worker prompt (one per task)

```text
You are implementing ONE task of sub-project 5. Read, in this order, and nothing else:
1. docs/superpowers/plans/2026-10-20-waveform-editor/shared-constraints.md
2. docs/superpowers/plans/2026-10-20-waveform-editor/task-NN-<name>.md
   (and api-inventory.md if the task file names it)
Your worktree: <path> on branch feat/waveform-editor-task-NN (based on feat/waveform-editor).
Do every step as written, test first. Run `mise run rs-check` before you commit. Make ONE commit with
the message in the task. Then `git rebase feat/waveform-editor`, re-run the gate, and report: commit
hash, a one-line note, and every place the plan disagreed with the code (fix the task file in the same
commit). Do not push, merge, or edit LEDGER.md. If the task cannot be done with what you were given,
STOP and say what is missing.
```

### Manual variant

One person, in order 0 → 22, on one branch `feat/waveform-editor`: read `shared-constraints.md`
once, then each task file; commit after each task; append the ledger row yourself.
