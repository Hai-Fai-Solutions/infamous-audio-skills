# Plugin SDK + Compressor + CLAP Host (Sub-project 2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time.

**Goal:** Turn the engine's internal `AudioEffect` seam into a real plugin system: our own effects
become first-party CLAP plugins built on a small SDK, and the engine hosts them through `clack-host`
with parameter automation, state save/load, latency reporting into the PDC, and no allocation on the
audio thread.

**Architecture:** A new `crates/plugin-sdk` crate sits between `dsp` and `plugins/*` and holds the
conventions every first-party plugin shares. `plugins/compressor` and `plugins/test-fixture` are
`cdylib`s that export CLAP through `nice-plug`. The host lives entirely inside
`crates/adapters/engine/src/clap/`, split into a main-thread half (`control`, `entry`, `factory`)
and an audio-thread half (`effect`); a new adapter, `crates/adapters/plugins`, owns the catalog:
scanning, verification, install/enable/disable/uninstall. Scanning runs in a helper process so a
bundle that crashes cannot take the app down.

**Tech Stack:** Rust 1.99 (edition 2024), `clack-host` / `clack-extensions` 0.2 (host side),
`nice-plug` 0.4 (plugin side), `rtrb` (parameter queue), `sha2` (SHA-256 manifest verification for first-party
plugins), `clap-validator` (CI conformance).

**Spec:** design decisions are recorded in [`shared-constraints.md`](shared-constraints.md).
The dedicated spec was written after execution:
[`../../specs/2026-10-18-plugin-sdk-design.md`](../../specs/2026-10-18-plugin-sdk-design.md).

**Review:** [`../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md`](../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md)
(fix tasks G1–G12 are folded into this plan).

## Provenance — read before starting

This plan was recovered from a stopped agent. On 2026-10-16 a planner was asked to write the spec
and this plan, and was killed by a usage limit before it wrote a single document. In the time it
had, it instead **implemented the sub-project** in a throwaway copy of the repository, which was
then verified green and copied to disk.

That is a gift, not a substitute: the code in every task file below was compiled and tested as part
of a green workspace (389 tests, `clippy -D warnings`, `arch-check`, `cargo deny`, `mise run
rs-check`). But it has **never been reviewed as a plan**, and it has several gaps, which is why
Tasks 17–20 exist and why the review's findings are spread through the tasks instead of appended at
the end.

Consequences for a worker:

- Do not treat the recovered code as authoritative over this plan. Where the two differ, **this
  plan wins**; it incorporates the review findings, the recovered code does not.
- Every task is still test-first. The failing test is written before the implementation, run, and
  watched fail. Transcribing a green implementation is not an excuse to skip the red step.
- Tasks 17–20 have no recovered reference at all. They are new work.

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| A — SDK foundation | 0–6 | Repo inventory, the `PluginSdk` arch layer, the compressor DSP port with golden fixtures, workspace wiring, the SDK crate |
| B — First-party plugins | 7–8 | `plugins/compressor` and `plugins/test-fixture` as CLAP `cdylib`s |
| C — Scanning and loading | 9–12 | Bundle entry loading and descriptors, the plugin folders and manifest, the plugin ports and the catalog, crash-isolated scanning |
| D — Host processing | 13–15 | The main/audio thread split, control events, host handlers, parameters, state |
| E — Engine integration | 16–19 | The engine effect API and fakes, resolver and placeholder, commands and CLI, the review fixes |
| F — Validation and packaging | 20–21 | `.clap` packaging with manifest verification, `clap-validator` in CI |

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Scan the repo and record the sub-project 1 APIs this plan relies on | [task-00-repo-and-api-inventory.md](task-00-repo-and-api-inventory.md) |
| 1 | `PluginSdk` layer and the `xtask arch-check` rules | [task-01-plugin-sdk-arch-layer.md](task-01-plugin-sdk-arch-layer.md) |
| 2 | `dsp` compressor port from `rust/audiofx` | [task-02-dsp-compressor.md](task-02-dsp-compressor.md) |
| 3 | Golden compressor fixtures captured from `v0.11.0` | [task-03-compressor-golden.md](task-03-compressor-golden.md) |
| 4 | Compressor presets and `mir` preset suggestion | [task-04-presets-and-suggestion.md](task-04-presets-and-suggestion.md) |
| 5 | Workspace wiring and retiring `rust/audiofx` | [task-05-workspace-and-audiofx.md](task-05-workspace-and-audiofx.md) |
| 6 | `crates/plugin-sdk`: ids and parameter helpers | [task-06-plugin-sdk-crate.md](task-06-plugin-sdk-crate.md) |
| 7 | `plugins/compressor` as a CLAP plugin | [task-07-compressor-plugin.md](task-07-compressor-plugin.md) |
| 8 | `plugins/test-fixture` for the host tests | [task-08-test-fixture-plugin.md](task-08-test-fixture-plugin.md) |
| 9 | CLAP entry loading, descriptors, `infamous-plugin-scan` | [task-09-clap-entry-and-scan.md](task-09-clap-entry-and-scan.md) |
| 10 | Plugin folders, the first-party manifest and the scan trait | [task-10-plugin-folders-and-manifest.md](task-10-plugin-folders-and-manifest.md) |
| 11 | The plugin ports, the catalog, the enabled state and the lifecycle tests | [task-11-plugin-catalog.md](task-11-plugin-catalog.md) |
| 12 | Crash-isolated `ProcessScanner` | [task-12-process-scanner.md](task-12-process-scanner.md) |
| 13 | `EffectControl`, the control sink and the graveyard | [task-13-effect-control.md](task-13-effect-control.md) |
| 14 | CLAP host handlers, port layout, the audio-thread effect | [task-14-clap-host-and-effect.md](task-14-clap-host-and-effect.md) |
| 15 | The main-thread control: parameters, state, notifications | [task-15-clap-control.md](task-15-clap-control.md) |
| 16 | The engine effect API and the fakes | [task-16-application-ports.md](task-16-application-ports.md) |
| 17 | Resolver, placeholder and engine integration | [task-17-engine-integration.md](task-17-engine-integration.md) |
| 18 | Plugin commands and the CLI subcommands | [task-18-commands-and-cli.md](task-18-commands-and-cli.md) |
| 19 | Drain control events, expire pending values, assert contracts | [task-19-review-fixes.md](task-19-review-fixes.md) |
| 20 | Package first-party plugins as verified `.clap` bundles | [task-20-packaging.md](task-20-packaging.md) |
| 21 | `clap-validator` in CI and in `mise` | [task-21-clap-validator.md](task-21-clap-validator.md) |

Each task file carries its own Files/Interfaces and the full test-first steps, so a worker reads
exactly two files per task: `shared-constraints.md` and that task file.

## Order and dependencies

Tasks are numbered in the order they must run. The only freedom is within a phase:

- **A** is strictly ordered: 1 needs 0's inventory, 3 needs 2's DSP, 5 needs 2 and 4, 6 is
  independent of 2–5 but must precede 7.
- **B** needs A (6 for the SDK, 5 for the workspace members).
- **C** is ordered 9 → 10 → 11; 9 needs the engine adapter from A, 10 and 11 are independent of B.
- **D** needs 9 (entry loading) and 12 before 13, 13 before 14.
- **E** needs 12–14. **15 and 16 touch the same engine files and must not run in parallel.**
- **F** needs B (19 packages what 7 builds) and can run once E is green.

If a task turns out to be wrong, fix the plan file in the same commit as the code, so the next
worker does not inherit the defect.

## Review Focus

See the "Review Focus" section of [`shared-constraints.md`](shared-constraints.md). The short
version: a hostile or broken `.clap` bundle must never crash, hang or silently corrupt audio;
nothing may allocate, lock or log on the audio thread; and the plugin's own view of its parameters
must win over ours.

## Starting the work

### Orchestrating agent

Copy-paste this prompt. It is harness-agnostic: it does not use Claude-specific subagents or
features, and it names no model, so it works with whatever harness and model the orchestrator
itself is running on.

```text
You are implementing docs/superpowers/plans/2026-10-16-plugin-sdk/ (sub-project 2) of the Rust
rewrite in /home/chris/develop/hai-fa-solutions/infamous-audio-skills, branch design/rust-rewrite.

Rules:
- Work one task at a time. Each task runs in a FRESH sub-agent or sub-session of the SAME model and
  harness you are running on. Do not use a different model, and do not reuse a context between
  tasks.
- Hand each fresh worker exactly three things and nothing else:
    1. docs/superpowers/plans/2026-10-16-plugin-sdk/shared-constraints.md
    2. the single task file for its task
    3. the path of the progress ledger
  A worker that asks for more context is asking for the wrong thing: tell it to use only what it
  was given, and if that is genuinely insufficient, to STOP and report that instead of guessing.
- Maintain docs/superpowers/plans/2026-10-16-plugin-sdk/LEDGER.md: one row per task with the task
  number, its status (pending / in-progress / done / blocked), the commit hash, and a one-line
  note. Append, never rewrite history. The ledger is what survives context loss: after any crash,
  interruption or restart, read the ledger and resume from the first task that is not `done`.
- Every task is test-first: write the failing test, run it, watch it fail for the reason the task
  file states, implement, run it green. A task that is green without a red step is not done.
- `mise run rs-check` must be green before every commit. Commit once per task, with the commit
  message the task file gives. Never use --no-verify. Never commit to main or design/rust-rewrite;
  work on feat/plugin-sdk. Never push.
- After each phase completes, start another fresh reviewer that reads ONLY that phase's git diff,
  plus shared-constraints.md, and reports defects. Fix what it finds before starting the next
  phase. Do not let a worker review its own task.
- STOP AND ASK THE HUMAN when: an action is irreversible or destructive; a change is
  security-sensitive; you would have to push, merge or rebase; a task file is contradicted by the
  real code and the fix is not obvious; or the same task has failed twice. Report state from the
  ledger when you stop.

Begin with Task 0.
```

### Manual variant

To work on a single task yourself: read `shared-constraints.md`, then the task file, then do the
steps exactly as written. Update the ledger row before you commit. Do not read ahead into later
tasks — the plan is deliberately sliced so that each task is understandable on its own.
