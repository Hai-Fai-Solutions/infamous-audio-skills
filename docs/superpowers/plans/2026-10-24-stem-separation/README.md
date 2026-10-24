# Stem Separation (Sub-project 8) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** One stem in the project → the four HTDemucs v4 stems (drums, bass, vocals, other) as
ordinary stems, imported in one undo step, with the model downloaded once behind a consent dialog
and the GPU work done in a bundled helper process that cannot take the app down.

**Architecture:** A new pure-ish `application::separation_ports` defines the two ports — a
`StemSeparator` (the GPU work) and a `SeparationModels` (the verified weights cache) — and a session
job composes them with the existing `StemImporter`: download/verify 0–15 %, separate 15–85 %,
import 85–100 %, one `commit_edit`. The real separator is a subprocess adapter that spawns the
bundled `infamous-separate` binary (a `demucs-core`/Burn/wgpu program) in its own process group and
reads a JSON-lines protocol; the real model store is an HTTP download with a pinned sha256. The
desktop wires both at the composition root and offers the action in a per-strip popup.

**Tech Stack:** Rust 1.99 (edition 2024); `demucs-core` (commit-pinned git, Burn 0.20 + wgpu) inside
`apps/separate` only; `ureq` (rustls), `sha2`, `serde_json`; `symphonia` and `hound` as in the
existing audio adapters; the existing jobs, session, storage and desktop of sub-projects 1–5.

**Spec:** [`../../specs/2026-10-24-stem-separation-design.md`](../../specs/2026-10-24-stem-separation-design.md).
Constraints, review focus, file structure: [`shared-constraints.md`](shared-constraints.md).

## Provenance — read before starting

Written **without compiling anything**, from the spec above and `design/rust-rewrite` at `9388790`
(sub-project 5 merged; 6a/6b are on their own branches). Names borrowed from the code are recorded
by Task 0 in [`api-inventory.md`](api-inventory.md); **a task file that disagrees with the code is
wrong and is fixed in the same commit.**

Task 1 is a **hard gate**: if the checkpoint may not be redistributed, the sub-project stops for a
human decision. Task 2 is a **machine gate**: if wgpu does not initialise on the development
machine, the sub-project stops for a human decision (the CPU fallback is out of scope). Neither gate
blocks the tasks of its round that do not touch the GPU or the weights.

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Verify the repo; inventory; toolchain; licences | [task-00](task-00-repo-and-inventory.md) |
| 1 | **Gate**: weights licence, conversion, release asset, manifest | [task-01](task-01-weights-gate.md) |
| 2 | **Gate**: the demucs-core spike — load, separate, measure | [task-02](task-02-demucs-spike.md) |
| 3 | `application`: separation ports, kinds, errors, messages | [task-03](task-03-separation-ports.md) |
| 4 | Jobs: `JobContext::status`, `JobEvent::Status`, `Event::JobStatus` | [task-04](task-04-job-status.md) |
| 5 | `application`: `StemImporter::discard` | [task-05](task-05-importer-discard.md) |
| 6 | `adapters/separation`: crate, constants, `info`/`status`/`consent` | [task-06](task-06-model-store-skeleton.md) |
| 7 | `adapters/separation`: verify, quarantine, download, atomic cache | [task-07](task-07-model-download.md) |
| 8 | `adapters/separation`: spawn, protocol, `--version`, happy path | [task-08](task-08-subprocess-happy-path.md) |
| 9 | `adapters/separation`: crash, hang, flood, cancel, `Busy` | [task-09](task-09-subprocess-failures.md) |
| 10 | `apps/separate`: CLI, probe, cap, protocol, `--version` | [task-10](task-10-helper-skeleton.md) |
| 11 | `apps/separate`: demucs-core inference, warmup, WAVs | [task-11](task-11-helper-inference.md) |
| 12 | `application`: the result type, `apply_separation`, one undo step | [task-12](task-12-apply-separation.md) |
| 13 | `application`: the command, the job, atomic discard, cleanup | [task-13](task-13-separation-job.md) |
| 14 | Desktop: cache dir, helper resolution, wiring | [task-14](task-14-desktop-wiring.md) |
| 15 | Desktop: separation view, `separation_choice`, pump refresh, `has_audio` | [task-15](task-15-desktop-model.md) |
| 16 | Desktop: the strip menu, the consent screen, the status line | [task-16](task-16-desktop-ui.md) |
| 17 | Headless walk, docs, and the review | [task-17](task-17-walk-docs-review.md) |

## Parallel execution

| Task | Needs | Crates touched | Shared files |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | docs, a release asset | – |
| 2 | 1 | `apps/separate` (new), `mise.toml`, docs | root `Cargo.toml` |
| 3 | 0 | application | `application/src/lib.rs` |
| 4 | 0 | application, jobs | **A** (`job_ports.rs`, `event.rs`, `fakes.rs`, `import.rs`), `jobs/src/runner.rs` |
| 5 | 3 | application, audio-files | **A** (`job_ports.rs`, `fakes.rs`), `audio-files/src/importer.rs` |
| 6 | 0, 1 | adapters/separation (new) | `Cargo.toml`, `deny.toml` |
| 7 | 6 | adapters/separation | – |
| 8 | 3 | adapters/separation | – |
| 9 | 8 | adapters/separation | – |
| 10 | 2 | apps/separate | – |
| 11 | 10, 1 | apps/separate | – |
| 12 | 3, 4, 5 | application | **A** (`job_ports.rs`, `import.rs`, `session/mod.rs`) |
| 13 | 7, 8, 9, 12 | application | **A** (`command.rs`, `session/mod.rs`, `session/lifecycle.rs`) |
| 14 | 6, 7, 9, 13 | desktop | **D** (`bootstrap.rs`, `paths.rs`, `lib.rs`, `options.rs`) |
| 15 | 3, 4, 13, 14 | desktop | **D** (`model/mod.rs`, `model/project.rs`, `pump.rs`, `flows.rs`) |
| 16 | 15 | desktop | **D** (`shortcuts.rs`, `ui/mod.rs`, `ui/state.rs`, `ui/mixer.rs`) |
| 17 | all | tests, docs | – |

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | |
| 2 | 1 ∥ 3 | the weights gate runs beside the first pure application work |
| 3 | 2 ∥ 4 | root `Cargo.toml` + `mise.toml` vs the jobs/application seams |
| 4 | 5 ∥ 6 | 5 needs 3 (`fakes.rs`); 6 needs 1's manifest |
| 5 | 7 ∥ 8 ∥ 10 | store download / helper subprocess / the helper's CLI |
| 6 | 9 ∥ 11 ∥ 12 | helper failures / inference / the result type |
| 7 | 13 | the job builds on round 6's result type |
| 8 | 14 | the composition root needs `with_separation` from 13 |
| 9 | 15 | |
| 10 | 16 | |
| 11 | 17 | |

No two tasks in a round edit the same file. Tasks 4 and 5 both touch `job_ports.rs`/`fakes.rs`, so
they are in different rounds; Tasks 2 and 6 both touch the root `Cargo.toml`, likewise. Task 14 is
alone in its round because it calls `SessionHandler::with_separation`, which Task 13 adds: a branch
cut before 13 merges would not compile, and a task that only compiles after its sibling is a task
that waits.

**Protocol:** as sub-project 5 (`../2026-10-20-waveform-editor/README.md`) and 6b, with the integration
branch **`feat/stem-separation`**, worktrees `../infamous-audio-skills-wt/ss-NN` on
`feat/stem-separation-task-NN`, the orchestrator alone merging and writing `LEDGER.md`, a fresh
reviewer per round, and a second look at the seams after round 8 (application ↔ desktop) and round 10
(model ↔ UI). **First act:** this plan and its spec live on `design/stem-separation`; merge that
branch into `feat/stem-separation` (built from `design/rust-rewrite` after 6a and 6b land) *before*
dispatching Task 0, or the task branches will not contain the plan. The worker and orchestrator prompts of sub-project 5
apply with the names replaced ("sub-project 8 (stem separation)", this plan's path,
`feat/stem-separation`, and "Tasks 2, 8, 10–16 may also read api-inventory.md").

**Manual variant:** 0 → 17 on `feat/stem-separation`, one commit per task, ledger appended by hand.

**Before Task 0:** confirm `design/rust-rewrite` contains 6a and 6b, or note that this plan only
touches `crates/application/src/{command,event,job_ports,lib}.rs` and the desktop hot spots — the
two new crates are conflict-free, so it can start on the current `design/rust-rewrite` and land
after them. Either way, the merge of `design/stem-separation` into `feat/stem-separation` comes
first.
