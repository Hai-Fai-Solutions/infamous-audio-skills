# Tempo Analysis (Sub-project 6a) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** The app finds the band's beats by itself, shows the real tempo and its drift, and lays a
bar and beat grid over the editor that regions snap to; the audio is never changed.

**Architecture:** A port of librosa 0.11.0's beat tracking lives in `mir`, accepted against goldens
captured from v0.11.0. The domain holds the user's tempo settings (saved, undoable) and the beat
grid (saved in `analysis/tempo.json`, tied to the settings by an analysis key). A background job,
started by the desktop pump 2 s after the inputs last changed, sums the decoded stems and runs the
tracker; stale results are dropped. ui-kit gets grid, snapping and curve geometry and two views;
the desktop wires the controls, the overlay and the transport.

**Tech Stack:** Rust 1.99 (edition 2024), `rustfft`, Vizia/ui-kit as in sub-project 5, the existing
jobs/storage/audio-files adapters; Python + librosa 0.11.0 once, through `uv`, to capture goldens.

**Spec:** [`../../specs/2026-10-21-tempo-analysis-design.md`](../../specs/2026-10-21-tempo-analysis-design.md)
(decisions T1–T14). Constraints, review focus and file structure:
[`shared-constraints.md`](shared-constraints.md).

## Provenance — read before starting

This plan was written **without compiling any of its code**, from sub-project 5's **plan**
(`../2026-10-20-waveform-editor/`, not executed at the time) and the code of `feat/app-shell` at
`7068374`. Consequences:

- **Sub-project 5 must be merged into `design/rust-rewrite` before Task 0 starts** (Task 0 stops
  otherwise). Every name taken from sub-project 5 (`Viewport`, `Drag`, `DragOutcome`, `EditorState`,
  `RegionBar`, `Ruler`, `AppModel.regions`, `format_version` 2, …) is checked by Task 0 against the
  merged code and recorded in `api-inventory.md`; a task file that disagrees is wrong and is fixed in
  the same commit as the code.
- Task 1 needs the user's rehearsal excerpt (20–30 s, may be committed). Task 0 asks for its path.
- Every task is test-first.

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| A — Preparation | 0–1 | verified base, inventory, golden fixtures from v0.11.0 |
| B — Tracker | 2–5 | STFT and mel, onset envelope, tempo estimate, DP beat tracker |
| C — Domain | 6–7 | tempo settings, beat grid and derived values; the project holds them |
| D — Application | 8–9 | settings commands; the analysis port, job and stale guard |
| E — Adapters | 10–11 | `project.json` format 3 and `analysis/tempo.json`; `FileTempoAnalyzer` |
| F — ui-kit | 12–13 | grid lines, snapping, curve geometry; grid overlay and curve views |
| G — Desktop | 14–15 | tempo model, debounce, snapping, wiring; controls, overlay, transport |
| H — Finish | 16 | headless walk, docs, the sub-project 6a review |

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Verify the repo; inventory of sub-project 5's names; golden environment | [task-00](task-00-repo-and-inventory.md) |
| 1 | Golden fixtures from v0.11.0 | [task-01](task-01-golden-fixtures.md) |
| 2 | `mir`: STFT, mel filter bank, power to dB | [task-02](task-02-stft-and-mel.md) |
| 3 | `mir`: onset envelope | [task-03](task-03-onset-envelope.md) |
| 4 | `mir`: tempo estimate | [task-04](task-04-tempo-estimate.md) |
| 5 | `mir`: DP beat tracker | [task-05](task-05-beat-tracker.md) |
| 6 | `domain`: tempo settings, analysis key, beat grid | [task-06](task-06-tempo-domain.md) |
| 7 | `domain`: the project holds tempo settings and grid | [task-07](task-07-project-tempo.md) |
| 8 | `application`: tempo settings commands | [task-08](task-08-tempo-commands.md) |
| 9 | `application`: `TempoAnalyzer` port and the analysis job | [task-09](task-09-analysis-job.md) |
| 10 | `storage`: format 3 and `analysis/tempo.json` | [task-10](task-10-storage-tempo.md) |
| 11 | `audio-files`: `FileTempoAnalyzer` | [task-11](task-11-file-tempo-analyzer.md) |
| 12 | `ui-kit`: grid lines, bar ticks, snapping, curve geometry | [task-12](task-12-grid-model.md) |
| 13 | `ui-kit`: `BeatGridOverlay`, `TempoCurve`, bar labels on the `Ruler` | [task-13](task-13-grid-views.md) |
| 14 | `desktop`: tempo model, 2-second wait, snapping, wiring | [task-14](task-14-desktop-tempo-model.md) |
| 15 | `desktop`: tempo controls, overlay, curve lane, transport | [task-15](task-15-desktop-tempo-ui.md) |
| 16 | Headless walk, docs and the review | [task-16](task-16-walk-docs-review.md) |

## Parallel execution

### Dependency graph

| Task | Needs | Crates touched | Conflict-prone shared files |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | mir (fixtures only) | – |
| 2 | 1 | mir, root `Cargo.toml` | **M**, `Cargo.toml` |
| 3 | 2 | mir | **M** |
| 4 | 3 | mir | **M** |
| 5 | 4 | mir | **M** |
| 6 | 0 | domain | `domain/src/lib.rs` |
| 7 | 6 | domain, storage (one literal) | `domain/src/project.rs` |
| 8 | 7 | application | **A** |
| 9 | 8 | application | **A** |
| 10 | 7 | storage | `storage/src/{format,convert,repository}.rs` |
| 11 | 5, 9 | audio-files | `audio-files/src/lib.rs` |
| 12 | 0 | ui-kit | **K** |
| 13 | 12 | ui-kit | **K** |
| 14 | 8, 9, 10, 11 | desktop | **D** |
| 15 | 13, 14 | desktop | **D** |
| 16 | all | desktop tests, docs | – |

### The safe schedule

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | stops if sub-project 5 is not merged or the excerpt is missing |
| 2 | 1 ∥ 6 ∥ 12 | mir fixtures / domain / ui-kit |
| 3 | 2 ∥ 7 ∥ 13 | mir / domain / ui-kit (GUI build) |
| 4 | 3 ∥ 8 ∥ 10 | mir / application / storage |
| 5 | 4 ∥ 9 | mir / application |
| 6 | 5 | |
| 7 | 11 | |
| 8 | 14 | desktop |
| 9 | 15 | |
| 10 | 16 | |

### Protocol

Sub-project 5's protocol applies (see `../2026-10-20-waveform-editor/README.md`), with these names:
integration branch **`feat/tempo-analysis`** from `design/rust-rewrite` after sub-project 5 is
merged; worktrees `../infamous-audio-skills-wt/ta-NN` on `feat/tempo-analysis-task-NN`; the
orchestrator alone merges (`--no-ff`, task order) and writes `LEDGER.md`; a fresh reviewer per round;
after rounds 6 and 9 a second look at the seams (tracker ↔ goldens, key ↔ storage ↔ job,
snap ↔ editor).

### Orchestrating agent and worker prompts

Use sub-project 5's two prompts with these replacements: "sub-project 5 (waveform editor)" →
"sub-project 6a (tempo analysis)", the plan path → `docs/superpowers/plans/2026-10-21-tempo-analysis/`,
the integration branch → `feat/tempo-analysis`, and "Tasks 13-21 may also read api-inventory.md" →
"Tasks 1 and 12-15 may also read api-inventory.md".

### Manual variant

One person, in order 0 → 16, on `feat/tempo-analysis`, one commit per task, appending the ledger.
