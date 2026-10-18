# Plugin SDK Follow-ups (Sub-project 2 conformance review) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time. **Tasks can run in parallel: read "Parallel execution" below before dispatching more than one.**

**Goal:** Close every still-open finding of the sub-project 2 conformance review (I1–I4, M1–M10, M12–M17,
P1, P5, P6) so that the plugin host is correct under the situations a user actually creates — unplugging a
device after editing a plugin, running the CLI while the app is open, installing an upgrade, a hung bundle —
and so that sub-project 4 (app shell) can build on it.

**Architecture:** No new subsystem. Eight small changes in the engine's plugin host (`engine.rs`,
`clap/{host,effect,control,placeholder}.rs`, `effect_control.rs`), a rework of how the crash ledger is owned
and written (`crates/adapters/plugins`: a flock-based lease per process plus read-modify-write under a lock),
catalog/CLI wiring fixes, and tests and docs that were missing. Design decisions already taken are in the
plugin SDK spec; the ones this plan adds are in each task's header and in "Decisions needing the user" below.

**Tech Stack:** Rust 1.99 (edition 2024), `clack-host`, `nice-plug`, `rtrb`, `rustix` (already present),
`std::fs::File::lock`. No new crate.

**Spec:** [`../../specs/2026-10-18-plugin-sdk-design.md`](../../specs/2026-10-18-plugin-sdk-design.md)
(decisions D1–D17, "Known gaps"). **Review being closed:**
[`../../reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md`](../../reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md).
Constraints, review focus and file structure: [`shared-constraints.md`](shared-constraints.md).

## Not in this plan (decided or done elsewhere)

D13 (plugins stay in-process); D10 (block-granular automation stays — only the overview's wording changes,
Task 24); D15 / P4 / M11 (compressor dB knee, golden fixtures retired — merged on `fix/compressor-db-knee`);
G7 / G8 (spec and `ARCHITECTURE.md` main-thread rule — written). P2/P3/P7 of the review are history or D13.

## Provenance — read before starting

The plan was written by reading the code at `8e67782`. A first pass produced Tasks 0–1 and the shared
files; a second pass re-read them against the code and wrote the rest. In that second pass the code of
**Tasks 1–22 was applied to a scratch copy of the tree** (outside the repository, discarded afterwards) and
built there: it compiles, `cargo clippy --workspace --all-targets -- -D warnings` is clean after
`cargo fmt --all`, `cargo test --workspace` passed in all 44 test binaries, `cargo xtask arch-check` is ok
and its mutation checks bite, and the CLI walk-through of Task 11 (`cargo xtask dist --profile dev`, then
`plugin list` with and without the helper) behaves as the task says. Several plan defects were found and
fixed that way (a clippy `type_complexity`, an unused-import in a debug build, an unfulfilled
`expect(dead_code)` in test builds, a CLI test that depended on a leftover helper binary).

**Not verified:** `cargo deny check` and the complete `mise run rs-check` (the pieces were run separately);
the *red* outputs of most tasks — only Task 1's were observed (the three failing assertions are as stated);
the `ELOOP` claims about the old symlink walk (Task 16); the manual third-party-editor check of Task 6;
Tasks 0, 23 and 24 (documents and probes); macOS. Where a task says "expected FAIL with …", that text is
a prediction from reading the code.

Consequences:

- Task 0 re-checks the baseline and answers the open questions (V3, V7, V10). **Where the plan and the
  code differ, the plan is wrong:** fix the task file in the same commit as the code and note it in the ledger.
- Every behavioural task is test-first and says which failure to expect. A few tasks are *characterization*
  tasks (8, 21, 22 and the smoke test of 19): their behaviour exists, they say so and use a mutation check.
- Tasks 17 and 18 contain a conditional fix (does the compressor's `process` allocate? does it recover from
  `NaN`?). Both were probed on a scratch copy of the tree during the plan's second pass and the answers are
  "no" and "yes" (`api-inventory.md` V6), so both tests are expected green on arrival; the fixes stay in the
  plan for the day a DSP change breaks them.
- Tasks that depend on the real platform (Task 11's `cargo xtask dist` walk-through, Task 6's third-party
  editor check, Task 19's bench numbers) end with a manual step whose result goes into the ledger note.

## Phases

| Phase | Tasks | What it delivers |
|---|---|---|
| 0 — Preparation | 0 | Branch, baseline, answers to the open API questions |
| A — Gates sub-project 4 | 1–3 | I1 device recovery keeps plugin values; I2 the crash ledger knows its owners |
| B — Host correctness | 4–9 | M3 failed rebuilds reported, M1 failures in health, I3 `request_flush`, M2 counted contract violations, M9 stepped test, M10 all-or-none edits |
| C — Catalog and CLI | 10–16 | M15 + M8 platform/HOME/helper/bundles/confirm, M7 atomic install + upgrades, M5 parallel scans, M4 no pid-reuse window, M6 symlink safety |
| D — Tests, structure, docs | 17–24 | I4 plugin-side allocation test, M17 fuzz + stress, M12 arch-check, M13/M14 layering and contract, M16/P1/P5 documents, closure |

Counts: Phase 0 — 1 task; A — 3; B — 6; C — 7; D — 8. Total 25 tasks (0–24).

## Task index

| Task | Finding | Content | File |
|---|---|---|---|
| 0 | – | Branch, baseline, probes V3/V7/V10 | [task-00](task-00-repo-and-api-inventory.md) |
| 1 | I1 | Device recovery restarts plugins from their current state | [task-01](task-01-device-recovery-keeps-plugin-state.md) |
| 2 | I2 | Ledger ownership primitives: lease, locked update, owners | [task-02](task-02-ledger-ownership-primitives.md) |
| 3 | I2 | Catalog claims plugins, recovers dead owners only; CLI test | [task-03](task-03-catalog-uses-ledger-ownership.md) |
| 4 | M3 | A restart whose rebuild fails is reported | [task-04](task-04-failed-rebuild-is-reported.md) |
| 5 | M1 | Plugin failures in `EngineHealth` and metrics | [task-05](task-05-plugin-failures-in-engine-health.md) |
| 6 | I3 | Honour `request_flush` | [task-06](task-06-honour-request-flush.md) |
| 7 | M2 | Count block-contract violations in release | [task-07](task-07-count-contract-violations.md) |
| 8 | M9 | Stepped-parameter rounding test | [task-08](task-08-stepped-parameter-test.md) |
| 9 | M10 | All-or-none edits across plugin copies | [task-09](task-09-all-or-none-set-param.md) |
| 10 | M15, M8 | Explicit platforms; `logs` without `HOME` | [task-10](task-10-platform-and-home-handling.md) |
| 11 | M8, P6 | CLI finds helper and bundles; `cargo xtask dist` | [task-11](task-11-cli-finds-its-helper-and-bundles.md) |
| 12 | M8 | `plugin enable` on a crash suspect needs `--yes` | [task-12](task-12-enable-needs-confirmation.md) |
| 13 | M7 | Atomic install; newer bundled version offered | [task-13](task-13-atomic-install-and-upgrades.md) |
| 14 | M5 | Bounded parallel scans | [task-14](task-14-bounded-parallel-scans.md) |
| 15 | M4 | Kill the helper's group before reaping its leader | [task-15](task-15-no-pid-reuse-window.md) |
| 16 | M6 | Symlink safety; trust-limit documentation | [task-16](task-16-symlink-safety-and-trust-docs.md) |
| 17 | I4 | Plugin-side allocation test; fix the host test's claim | [task-17](task-17-plugin-side-allocation-test.md) |
| 18 | M17 | Fuzz hostile blocks and parameters | [task-18](task-18-process-fuzz-test.md) |
| 19 | M17 | 24-stem stress run with plugins | [task-19](task-19-stress-bench-with-plugins.md) |
| 20 | M12 | `arch-check`: plugin-format crates, lint-table parity | [task-20](task-20-arch-check-hardening.md) |
| 21 | M13 | Layering leaks: accept, document, pin | [task-21](task-21-layering-leaks-accept-and-document.md) |
| 22 | M14 | Shared scan-report contract fixture | [task-22](task-22-scan-report-contract.md) |
| 23 | M16 | Old plan's test names, ledger erratum, fuzz attribution | [task-23](task-23-doc-drift.md) |
| 24 | M16, P1, P5 | Post-plan fixes record, overview wording, closure | [task-24](task-24-record-overview-and-closure.md) |

Each task file carries its own Files/Interfaces and full test-first steps and starts with a `Depends on`
line; a worker reads exactly two files: `shared-constraints.md` and its task file.

## Sub-project 4 gates

**Tasks 1, 2 and 3 gate sub-project 4** (they are the review's I1 and I2, the prerequisites listed in the
app-shell README). Nothing else here blocks it. Advised before specific app-shell tasks, because they change a
type those tasks build or match exhaustively:

| Follow-up task | Changes | App-shell tasks that should see it |
|---|---|---|
| 4 | new `EngineEvent::PluginRestartFailed { slot, reason }` | 13 (telemetry port), 15 (`notice` is an exhaustive `match`) |
| 5 | new `EngineHealth.plugin_failures` | 15, 26 (they build `EngineHealth` literals), 13 |
| 9 | new required `EffectControl::check_param`, all-or-none `set_effect_param` | 31 (parameter panel) |
| 10 | `PluginDirs::for_os` returns `Result` | 25 (desktop bootstrap) |
| 11 | layout contract `<exe_dir>/infamous-plugin-scan`, `<exe_dir>/plugins/` (or the cargo layout) | 25 |
| 13 | new `PluginInfo.update_available` | 23 (MCP status), 32 (plugin manager) |
| 21 | `infamous_domain::CLAP_KIND_PREFIX` | 25 (use it instead of repeating `"clap:"`) |

If the app-shell plan runs first, the follow-up task adapts those places in its own commit (the compiler
lists them); if this plan runs first, the app-shell tasks use the new shapes.

**Interaction between Task 1 and app-shell Task 16.** Task 1 keeps `running.spec` as the caller's baseline
and builds recovery instances from a snapshot of the controls. App-shell Task 16 makes `same_effects` ignore
`params`/`state` of plugin slots. They compose: after both, a caller that resends an unchanged spec after a
recovery rebuilds nothing, and the app (which records live values in its `Project`) is the single source for
the first re-compile.

## Parallel execution

Sequentially this is 25 tasks. The dependency graph allows **9 rounds** with at most four workers at once.

### Dependency graph

*Needs* = direct prerequisites (code or a file-ordering rule marked ◦); *Crates touched* decides overlap.

| Task | Needs | Crates / files touched | Conflict-prone shared files |
|---|---|---|---|
| 0 | – | docs | – |
| 1 | 0 | engine | `engine.rs` (**E**) |
| 2 | 0 | plugins | `plugins/src/lib.rs` (**P**), `state.rs` |
| 3 | 2 | plugins, `apps/cli/tests` | `catalog.rs` (**C**), `state.rs`, `cli/tests/cli.rs` (**T**) |
| 4 | 0 | engine | **E** |
| 5 | 0 | application, engine, logging | **E**, `application/src/fakes.rs` |
| 6 | 0 | engine (`clap/host.rs`, `clap/effect.rs`) | `effect.rs` (**F**) |
| 7 | 0 ◦6 | engine (`clap/effect.rs`, `tests/clap_effect.rs`) | **F** |
| 8 | 0 | engine tests | `tests/clap_params.rs` (**Q**) |
| 9 | 0 ◦5 ◦8 | engine (`effect_control.rs`, `clap/control.rs`, `placeholder.rs`, `chain.rs`) | **E** (tests only), **Q** |
| 10 | 0 | plugins (`layout.rs`), `apps/cli` | `cli/src/main.rs` (**M**), **T**, **P** |
| 11 | 10 | `apps/cli`, xtask | **M**, `xtask/src/main.rs` (**X**) |
| 12 | 11 | `apps/cli` | **M**, **T** |
| 13 | 3 ◦12 | application, plugins, `apps/cli` | **C**, **M**, `application/src/{plugin_ports,plugin_handler,fakes}.rs`, tests/catalog.rs (**K**) |
| 14 | 13 | plugins | **C**, **P** |
| 15 | 0 | plugins (`process_scanner.rs`) | – |
| 16 | 14 | plugins (`catalog.rs`, `manifest.rs`) | **C** |
| 17 | 0 | `plugins/compressor`, engine tests | – |
| 18 | 17 | `plugins/compressor`, engine tests | `plugin.rs` |
| 19 | 0 | engine benches and tests | – |
| 20 | 0 ◦11 | xtask | **X** |
| 21 | 3 | domain, application (comments), plugins tests | **K** |
| 22 | 0 | engine (`entry.rs` docs, tests), plugins (`scanner.rs`), `contracts/` | – |
| 23 | 5, 17 (names), all (verification) | docs, `mise.toml` | old plan's docs |
| 24 | all | docs | overview, spec, review, app-shell README |

**E** = `crates/adapters/engine/src/engine.rs` (Tasks 1, 4, 5 edit production code; 9 only test doubles).
**C** = `crates/adapters/plugins/src/catalog.rs`, strictly in the order 3 → 13 → 14 → 16.
**M** = `apps/cli/src/main.rs`, strictly 10 → 11 → 12 → 13. **T** = `apps/cli/tests/cli.rs` (3, 10, 12).
**P** = `crates/adapters/plugins/src/lib.rs` (one module or `pub use` line each: benign). **F** =
`clap/effect.rs` (6 edits `flush_params`/`run`, 7 edits `process`). **X** = `xtask/src/main.rs` (11 adds an
arm, 20 rewrites `run_arch_check`). **K** = `crates/adapters/plugins/tests/catalog.rs` (3, 13, 14, 21 append tests).
**Q** = `tests/clap_params.rs` (8, 9). A "◦" means the order is a merge-conflict rule, not a code need.

### The safe schedule (disjoint files; recommended)

Run the tasks of one row together, merge them all, then start the next row.

| Round | Tasks | Notes |
|---|---|---|
| 1 | 0 | creates `fix/plugin-sdk-followups`, answers V3/V7/V10 |
| 2 | 1 ∥ 2 ∥ 6 ∥ 10 | engine / plugins ledger / engine host / layout + CLI — ⚠ **P** (one line each) |
| 3 | 3 ∥ 4 ∥ 7 ∥ 11 | **Phase A completes here**; plugins + CLI tests / engine.rs / effect.rs / CLI main + xtask |
| 4 | 5 ∥ 8 ∥ 12 ∥ 15 | engine + application + logging / engine tests / CLI / process_scanner |
| 5 | 9 ∥ 13 ∥ 17 ∥ 20 | effect control / catalog + application + CLI / compressor plugin / xtask |
| 6 | 14 ∥ 18 ∥ 19 ∥ 22 | catalog / compressor + fuzz / bench / scan-report contract |
| 7 | 16 ∥ 21 | catalog + manifest / domain + docs + catalog tests |
| 8 | 23 | |
| 9 | 24 | |

Critical path: 0 → 10 → 11 → 12 → 13 → 14 → 16 → 23 → 24 (the CLI/catalog chain). Phase A (the only part
sub-project 4 waits for) is done after round 3.

### Protocol for parallel rounds

The same protocol as the app-shell plan ([`../2026-10-18-app-shell/README.md`](../2026-10-18-app-shell/README.md),
"Protocol for parallel rounds"), with these names: integration branch `fix/plugin-sdk-followups` (created by
Task 0 from the branch that contains `8e67782`; never `main`, never `design/rust-rewrite`), task branches
`fix/plugin-sdk-followups-task-NN`, worktrees `../infamous-audio-skills-wt/task-NN`. In short: one worktree per
task from the current head; a pre-flight overlap check of the `Files:` blocks against the hot-spot list above;
the worker makes **one commit** with the task's message, rebases onto the integration branch, re-runs
`mise run rs-check` and reports; the orchestrator merges `--no-ff` in task-number order, gates after every
merge, resolves append conflicts in the hot spots by keeping both sides (`Cargo.lock` is regenerated, never
hand-merged), and appends the ledger row. Workers never push, merge or touch `LEDGER.md`. A fresh reviewer
reads each round's merged diff; after rounds 3 (the end of Phase A) and 6 add a look at the seams (the ledger
files, the catalog).

Disk: these tasks build the plugin cdylibs and the engine in every worktree (a few hundred MB each); share
`CARGO_TARGET_DIR` between worktrees if disk is short — cargo serialises builds on it, tests still run.

## Decisions needing the user

Each task states the default it implements; none blocks starting. Please confirm or redirect:

1. **I2 — lease (flock) instead of pid** (Tasks 2–3). Default: a locked lease file per managing process; the
   ledger records lease ids. Chosen because a pid can be reused (macOS has ~100 000), which would make a dead
   owner look alive and *disarm* crash detection. Limit: `flock` on a network-mounted home directory may not
   behave (`api-inventory.md` V8, out of scope). Alternative: pid + process start time (more code, per-OS).
2. **M13 — accept the three layering leaks, or fix `locate`** (Task 21). Default: accept, document, pin with
   tests (the `clap:` prefix is part of the saved project format; `EffectParam`'s fields are format-neutral;
   `locate` is the "about to load" call and must write before the library runs). The fix (a separate
   `begin_load` port method) is outlined at the end of Task 21 and is a three-file change if wanted.
3. **M5 — scan parallelism** (Task 14). Default: a constant of 4 (`SCAN_PARALLELISM`, `pub`). Worst case
   ⌈hung ÷ 4⌉ × 10 s. Say if it should be a setting or a different number.
4. **M8 — `plugin enable` on a crash suspect** (Task 12). Default: refuse without `--yes` (scriptable, no TTY
   detection). Alternative: an interactive `y/N` prompt when stdin is a terminal.
5. **M7 — new public field `PluginInfo.update_available`** (Task 13). Default: yes; the CLI prints the update
   and `install` on an installed plugin with a newer bundled twin is an upgrade that keeps it enabled.
6. **P6 — the distribution layout and `cargo xtask dist`** (Task 11). Default: `<exe_dir>/infamous-plugin-scan`
   and `<exe_dir>/plugins/` (shipped), with `<exe_dir>` itself accepted when it holds `manifest.json` (the
   layout `package-plugins` leaves in `target/<profile>/`), `--bundled-plugins` and the new `--scan-helper`
   (Task 12) as overrides. The desktop app (app-shell Task 25) is meant to use the same contract.
7. **M2 — release-profile tests in CI** (Task 7). The release twins of two `should_panic` tests only run with
   `cargo test --release`; they are not part of `mise run rs-check`. Default: run by hand in the task. Say if
   CI should run `cargo test --release -p infamous-adapter-engine --test clap_effect`.
   **Decided 2026-10-18: yes** — CI runs it (`fe4310b`); `mise run rs-test-release` runs it locally; it stays out of `rs-check`.
8. **M3 — a restart that turns a plugin into a placeholder** (Task 4). With the real resolver a failed plugin
   start never fails the build, so a rebuild can silently replace a working plugin with a pass-through and the
   engine still says `PluginRestarted`. Default: not changed (recorded in the spec's "Known gaps"). Say if it
   should become `PluginRestartFailed`. **Decided 2026-10-18: yes** — it is now reported as
   `PluginRestartFailed` (`c0fcf67`).

## Review Focus

See [`shared-constraints.md`](shared-constraints.md) (five items plus the lower-ranked ones). The short
version: unplugging a device after editing a plugin keeps the edit; the CLI never turns the app's plugin into
a crash suspect and nobody loses the other's write; a hung bundle costs a bounded start-up; a crash suspect is
never enabled by accident.

## Self-review (writing-plans checklist, run when the plan was finished)

- **Spec/review coverage.** Every open finding of the review maps to a task: I1→1, I2→2–3, I3→6, I4→17,
  M1→5, M2→7, M3→4, M4→15, M5→14, M6→16, M7→13, M8→10–12, M9→8, M10→9, M12→20, M13→21, M14→22,
  M15→10, M16→23–24, M17→18–19, P1/P5→24, P6→11. Done elsewhere: M11, P4, G7, G8; decided: D10, D13.
- **Placeholders.** The remaining deliberate "answer after running" points are named in "Provenance"; they
  are inventory steps, not omissions.
- **Type consistency.** Names used across tasks: `Lease`, `ledger::update`, `owner_is_alive`,
  `CatalogState::{claim, release, release_plugin, recover_from_crash}` (2, 3, 13, 21); `FolderCatalog::crash`
  (3, 13, 21 tests); `EngineEvent::PluginRestartFailed` (4); `EngineHealth.plugin_failures` (5);
  `Flags.flush` (6); `block_violation` (7); `EffectControl::check_param` (9); `PluginDirs::for_os -> Result`
  (10); `PluginLayout`, `resolve_layout`, `ensure_helper`, `tool_build_args` (11); `PluginInfo.update_available`
  (13); `SCAN_PARALLELISM`, `scan_all` (14); `has_exited` (15); `copy_tree(from, to, depth)` and
  `MAX_BUNDLE_DEPTH` (16); `InfamousCompressor::{start, run}` (17, 18); `CLAP_KIND_PREFIX` (21).
- **Review Focus coverage.** Every line of the Review Focus has a named test in the owning task.

## Starting the work

### Orchestrating agent

```text
You are orchestrating the plugin SDK follow-ups in /home/chris/develop/hai-fa-solutions/infamous-audio-skills.
Plan: docs/superpowers/plans/2026-10-18-plugin-sdk-followups/ (README.md is the index and holds the schedule).

Rules:
- Work through the rounds of the "safe schedule". Start the tasks of one round together, each in its OWN
  git worktree and branch, each in a FRESH sub-agent or sub-session of the SAME model and harness you are
  running on. Never reuse a worker's context for another task.
- Hand each worker exactly four things: shared-constraints.md, its single task file, its worktree path and
  the name of the integration branch (fix/plugin-sdk-followups). A worker that needs more must STOP and
  report that instead of guessing.
- You alone merge into fix/plugin-sdk-followups and write LEDGER.md (append only). After a crash or restart,
  read the ledger and resume at the first round with a task that is not done.
- Round 1 is Task 0; its probes (V3, V7, V10) may force edits to later task files: apply them before round 2.
- Before each round run the overlap check against the hot-spot list. After each merge run
  `mise run rs-check`; if it is red, send the LATER task back to its worker.
- Every task is test-first (characterization tasks say so and use a mutation check). A task that is green
  without its stated red step is not done.
- Never use --no-verify. Never commit to main or design/rust-rewrite. Never push.
- STOP AND ASK THE HUMAN when: an action is irreversible or destructive; a task file is contradicted by the
  real code and the fix is not obvious; the same task has failed twice; a "Decisions needing the user" item
  turns out to matter for the task at hand (report which). Report the ledger state when you stop.

Begin with round 1 (Task 0).
```

### Worker prompt (one per task)

```text
You are implementing ONE task of the plugin SDK follow-ups. Read, in this order, and nothing else:
1. docs/superpowers/plans/2026-10-18-plugin-sdk-followups/shared-constraints.md
2. docs/superpowers/plans/2026-10-18-plugin-sdk-followups/task-NN-<name>.md
Your worktree: <path> on branch fix/plugin-sdk-followups-task-NN (based on fix/plugin-sdk-followups).
Work only there. Do every step exactly as written, test first: write the failing test, run it, see it fail
for the stated reason, implement, see it pass. Run `mise run rs-check` before you commit. Make ONE commit
with the message in the task. Then `git rebase fix/plugin-sdk-followups`, re-run the gate, and report:
commit hash, a one-line note, every place where the plan disagreed with the code (fix the task file in
the same commit). Do not push, merge, or edit LEDGER.md. If the task cannot be done with what you were
given, STOP and say what is missing.
```

### Manual variant

To work on one task yourself: read `shared-constraints.md`, then the task file, then do the steps exactly as
written, in a branch off `fix/plugin-sdk-followups`. Do not read ahead — each task is sliced to be understood
on its own. Task 0 first.
