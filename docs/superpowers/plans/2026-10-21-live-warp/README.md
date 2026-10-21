# Live Warp (Sub-project 6b) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** Hear the band slower or faster with the pitch kept, at one steady tempo along the tempo
map, or transposed — live — and export what is heard as practice tracks, verified when steady.

**Architecture:** A pure `beat-smoothing` crate smooths the 6a beat grid by one of seven methods;
`WarpPlan` turns it, with the listening settings, into one piecewise rate map (source frames per
output frame) shared by all stems. The engine wraps each stem's input in a `WarpInput` that pulls
exactly the source frames the core decides per block and runs a `Stretcher` (Signalsmith by
default, Bungee per project) created through a factory port; neutral settings bypass it. Offline
renders use the same map in an offline quality; exports offer "as heard" and verify steady results
with 6a's tracker.

**Tech Stack:** Rust 1.99; `splinefit`, `lowess`; Signalsmith Stretch through `ssstretch` (C++11 via
`cxx`); `bungee-rs` (C++17, CMake); `assert_no_alloc`; the existing engine, jobs, storage and
desktop of sub-projects 1–6a.

**Spec:** [`../../specs/2026-10-21-live-warp-design.md`](../../specs/2026-10-21-live-warp-design.md).
Constraints, review focus, file structure: [`shared-constraints.md`](shared-constraints.md).

## Provenance — read before starting

Written **without compiling anything**, from the **plans** of sub-projects 5 and 6a (neither
executed) and `feat/app-shell` at `7068374`. **Sub-project 6a must be merged into
`design/rust-rewrite` before Task 0** (it stops otherwise). Task 0 records every name this plan
borrows; a task file that disagrees with the code is wrong and is fixed in the same commit.

Task 1 is a **listening spike** that ends with the human's verdict. It does not block the other
tasks of its round, but its verdict is recorded before Task 15 starts; if the human prefers Bungee
as the default, Task 9's `StretcherKind::default()` changes and the ledger says so.

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Verify the repo; inventory; toolchain; licences | [task-00](task-00-repo-and-inventory.md) |
| 1 | Spike: stretcher listening renders and verdict | [task-01](task-01-stretcher-spike.md) |
| 2 | Smoothing goldens from v0.11.0 | [task-02](task-02-smoothing-goldens.md) |
| 3 | `beat-smoothing`: crate, trait, calibration, Every beat, Moving line, the shared suite | [task-03](task-03-smoothing-core.md) |
| 4 | `beat-smoothing`: Spline (`splinefit`) | [task-04](task-04-spline.md) |
| 5 | `beat-smoothing`: Whittaker–Eilers | [task-05](task-05-whittaker-eilers.md) |
| 6 | `beat-smoothing`: LOWESS | [task-06](task-06-lowess.md) |
| 7 | `beat-smoothing`: Savitzky–Golay | [task-07](task-07-savitzky-golay.md) |
| 8 | `beat-smoothing`: Kalman / RTS | [task-08](task-08-kalman-rts.md) |
| 9 | `domain`: listening settings and the piecewise `TimeMap` | [task-09](task-09-practice-domain.md) |
| 10 | `domain`: the project holds its listening settings | [task-10](task-10-project-practice.md) |
| 11 | `storage`: format 4 | [task-11](task-11-storage-v4.md) |
| 12 | `application`: `WarpPlan` | [task-12](task-12-warp-plan.md) |
| 13 | `application`: listening commands, `set_warp`, re-planning | [task-13](task-13-practice-commands.md) |
| 14 | `application`: "as heard" exports, suffix, verify report | [task-14](task-14-export-and-verify.md) |
| 15 | Stretcher port and the Signalsmith adapter | [task-15](task-15-signalsmith.md) |
| 16 | Bungee adapter | [task-16](task-16-bungee.md) |
| 17 | Engine: the real-time warp stage | [task-17](task-17-engine-warp-stage.md) |
| 18 | Engine: offline warp render; the desktop exporter's verify | [task-18](task-18-offline-warp-and-verify.md) |
| 19 | Desktop: wiring, practice model, fallback | [task-19](task-19-desktop-wiring.md) |
| 20 | Desktop: transport controls, Warp panel, export option | [task-20](task-20-desktop-ui.md) |
| 21 | Headless walk, docs and the review | [task-21](task-21-walk-docs-review.md) |

## Parallel execution

| Task | Needs | Crates touched | Shared files |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | a throwaway example + docs | – |
| 2 | 0 | beat-smoothing fixtures | – |
| 3 | 0 | beat-smoothing (new), xtask, root `Cargo.toml` | **B**, `Cargo.toml` |
| 4 | 2, 3 | beat-smoothing | **B** |
| 5–8 | 3 | beat-smoothing | **B** |
| 9 | 0 | domain | `domain/src/{lib,transport}.rs` |
| 10 | 9 | domain, storage literal | `domain/src/project.rs` |
| 11 | 10 | storage | `storage/src/{format,convert}.rs` |
| 12 | 3, 9 | application | **A** (`lib.rs`) |
| 13 | 10, 12 | application | **A** |
| 14 | 13 | application | **A** |
| 15 | 9 | application (port), stretch (new), xtask, CI, mise | **A** (`lib.rs`), `Cargo.toml` |
| 16 | 15 | stretch | `stretch/src/lib.rs`, `Cargo.toml` |
| 17 | 13, 15 | engine | **E** |
| 18 | 14, 17 | engine, desktop (`export.rs`) | **E** |
| 19 | 11, 16, 18 | desktop | **D** |
| 20 | 19 | desktop | **D** |
| 21 | all | tests, docs | – |

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | stops if 6a is not merged or the C++ toolchain is missing |
| 2 | 1 ∥ 2 ∥ 3 ∥ 9 | spike / goldens / smoothing crate / domain |
| 3 | 4 ∥ 5 ∥ 10 ∥ 15 | ⚠ 4 and 5 append to `beat-smoothing/src/lib.rs` (**B**); the spike's verdict is recorded before 15 merges |
| 4 | 6 ∥ 7 ∥ 11 ∥ 16 | ⚠ 6 and 7 append to **B** |
| 5 | 8 ∥ 12 | |
| 6 | 13 | |
| 7 | 14 ∥ 17 | application / engine |
| 8 | 18 | |
| 9 | 19 | |
| 10 | 20 | |
| 11 | 21 | |

**Protocol:** as sub-project 5 (`../2026-10-20-waveform-editor/README.md`), with the integration
branch **`feat/live-warp`** (from `design/rust-rewrite` after 6a is merged), worktrees
`../infamous-audio-skills-wt/lw-NN` on `feat/live-warp-task-NN`, the orchestrator alone merging and
writing `LEDGER.md`, a fresh reviewer per round, and a second look at the seams after rounds 5
(smoothing ↔ plan), 7 (plan ↔ engine) and 10 (engine ↔ UI). The worker and orchestrator prompts of
sub-project 5 apply with the names replaced ("sub-project 6b (live warp)", this plan's path,
`feat/live-warp`, and "Tasks 1–8 and 15–20 may also read api-inventory.md").

**Manual variant:** 0 → 21 on `feat/live-warp`, one commit per task, ledger appended by hand.
