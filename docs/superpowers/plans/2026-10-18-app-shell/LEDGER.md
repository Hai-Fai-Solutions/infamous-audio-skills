# Sub-project 4 — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a crash,
an interruption or a context loss. Read it first to find where to resume. **Only the orchestrator writes
here**, after merging a task into `feat/app-shell` (workers report a one-line note instead), so parallel
workers never conflict on this file.

**Plan:** `docs/superpowers/plans/2026-10-18-app-shell/`
**Integration branch:** `feat/app-shell` (from `design/rust-rewrite`)
**Worktrees:** `../infamous-audio-skills-wt/task-NN` on `feat/app-shell-task-NN`
**Started:** –

Statuses: `pending` · `in-progress` · `done` · `blocked`. To record progress append a new line below the
table in the **Log** (task, status, commit, note) — the table is the initial state only.

| Task | Round | Status | Commit | Note |
|---|---|---|---|---|
| 0 | 1 | pending | | |
| 1 | 2 | pending | | |
| 2 | 2 | pending | | |
| 3 | 3 | pending | | |
| 4 | 4 | pending | | |
| 5 | 3 | pending | | |
| 6 | 4 | pending | | |
| 7 | 5 | pending | | |
| 8 | 6 | pending | | |
| 9 | 7 | pending | | |
| 10 | 8 | pending | | |
| 11 | 9 | pending | | |
| 12 | 10 | pending | | |
| 13 | 11 | pending | | |
| 14 | 12 | pending | | |
| 15 | 12 | pending | | |
| 16 | 2 | pending | | |
| 17 | 8 | pending | | |
| 18 | 9 | pending | | |
| 19 | 9 | pending | | |
| 20 | 10 | pending | | |
| 21 | 10 | pending | | |
| 22 | 13 | pending | | |
| 23 | 3 | pending | | |
| 24 | 9 | pending | | |
| 25 | 14 | pending | | |
| 26 | 15 | pending | | |
| 27 | 16 | pending | | |
| 28 | 17 | pending | | |
| 29 | 18 | pending | | |
| 30 | 18 | pending | | |
| 31 | 19 | pending | | |
| 32 | 18 | pending | | |
| 33 | 19 | pending | | |
| 34 | 20 | pending | | |
| 35 | 18 | pending | | |
| 36 | 19 | pending | | |
| 37 | 21 | pending | | |

## Log

(append below: `- <date> — Task N <status> at <commit>: <note>`)

- 2026-10-20 — Task 0 done at ecb413f (merged 760f548): API inventory written; 6 task files corrected (Vizia fork path, EffectParam f64, fakes/feature, SliderTrack names, Ticker, PluginRestartFailed/plugin_failures/update_available).
- 2026-10-20 — Task 0 done at a9b2bef (merged b9a8277, round-1 review fixes): inventory corrected (Vizia registry copy exists, Popover is in-window, save_dialog example is a separate window, 6 line numbers, EventContext::modifiers); task-25/29/30 corrected (PluginDirs::for_os Result, ValueRange::UNIT/ValueFormat::Percent, Meter::new takes 4 args).
- 2026-10-20 — Task 1 done at 7c5b322 (merged 27c2c47): workspace deps toml 0.9, rfd 0.15 (xdg-portal, no GTK), tokio 1, rmcp 3.6 — all licence-clean, 198-crate probe tree, cargo deny green; Cargo.lock/deny.toml unchanged.
- 2026-10-20 — Task 2 done at 9e394c2 (merged d1695f9): the validated ProjectName in the domain crate.
- 2026-10-20 — Task 16 done at ef9e597 (merged d1890c2): a graph load no longer rebuilds plugins whose only difference is their values; the master chain uses the same rule.
- 2026-10-20 — Round-2 review fixes merged: 2015193 (Task 1: dependency order + API inventory), f32e8b1 (Task 2: length measured in characters), 73421d2 (Task 16: reordered-chain test + doc).
- 2026-10-20 — Unplanned fix at 2586444 (merged 3ede706): the engine published the end of a source before its frames were in the ring — a real race that made `live::tests::a_starved_reader_is_exactly_one_underrun` flaky (6/100 failures under load, now 0/100). Known residual: `live_changes_tests::set_loop_within_a_pending_swap_updates_its_region` still drifts under extreme load (~1/200), a different, pre-existing bug.
- 2026-10-20 — Task 3 done at 047e261 (merged fb8f50a): the `Project` model; `Project::graph()` derives the engine graph from the prepared stems only.
- 2026-10-20 — Task 5 done at 2bdde17 (merged 253f423): validated `AppSettings` with `sanitized()` and `note_recent()`.
- 2026-10-20 — Task 23 done at 79437b0 (merged 92fb9d7): new `crates/adapters/mcp` — the read-only diagnostics tool layer (5 tools) and the atomic `status.json` snapshot. Deviation: the crate also depends on `infamous-domain` (the plan did not list it), and the plan's `json!` on a `PathBuf` was replaced with `to_string_lossy()`.
- 2026-10-20 — Round-3 review fixes merged: 3a4bf7c (Task 5: dedupe test can now fail, `projects_dir` must be absolute), 6625137 (Task 3: checked id counters, fallible `from_graph`, ascending-stem invariant, `CountersTooLow { counter }`, `set_mix` reports an unknown stem first), f9d3054 (Task 23: unknown tool arguments rejected, hostile timestamp no longer overflows, non-finite numbers sanitised, uniform result shape, `infamous-domain` moved to dev-dependencies). `Project::from_graph` is now fallible — Task 6 must build the project before loading the engine.
- 2026-10-20 — Task 6 done at 814ad9b (merged 077e10c): `EngineHandler` → `SessionHandler` owning the `Project`; application tests 56 → 57, and it added one domain test (`check_mix_validates_without_a_project`), so the domain count moved 46 → 47. A refused graph never reaches the engine.
- 2026-10-20 — Task 4 done at c8cdde6 (merged 8de471f): effect-chain editing on a `Project` (add/insert/remove/move/bypass/params/state) with checked slot ids; domain tests 47 → 56.
- 2026-10-20 — Task 7 done at 7f84220 (merged 7ca063c): undo/redo over project snapshots with gesture coalescing; application tests 57 → 73.
- 2026-10-20 — Round-4 review fixes merged: dd816bb (Task 4: a refused `add_slot` no longer burns a slot id, the insert-chain limit and the per-chain limit are tested, `set_slot_param` reports an unknown slot first, the master-slots test now prepares its stem), 2291855 (Task 6: the `from_graph` refusal path is tested and the API inventory no longer names `EngineHandler`).
- 2026-10-20 — Task 8 done at 1444e0c (merged 23fcc14): the six effect commands with undo, live plugin-state capture before a rebuild, and parameter sync after an undo; application tests 74 → 86, domain 59 → 60. Deviations: `apply_project` rewritten (the old code took the project out), `AppError::NoProject` added, clippy `double_ended_iterator_last` → `rfind`, `Project::slot_index` added to the domain crate.
- 2026-10-20 — Task 9 done at 29c7d74 (merged eaf6370): the project lifecycle — `ProjectRepository`/`CacheLocation` ports and their fakes, the six lifecycle commands, the dirty flag with `DirtyChanged`, autosave and the recovery offer; application tests 86 → 103. Deviations: `CacheLocation` was missing from the plan's export list; `install` only sets the engine's loop when it differs; a failed install closes the repository again (nothing is ever half-attached).
- 2026-10-20 — Task 10 done at bc596a7 (merged d9fec06, append conflict in `command.rs`/`event.rs`/`fakes.rs` resolved by keeping both sides): the settings port, `SettingsHandler`, three settings commands, `CommandTarget::Settings` and a fourth router arm; application tests 103 → 110. Deviations: the router's second parameter is still named `engine`; clippy `box_default` forced `Box::default()`.
- 2026-10-20 — Note: the shared target directory held a `cargo xtask` binary compiled inside a since-deleted worker worktree (its `CARGO_MANIFEST_DIR` is baked in at compile time), which made `arch-check` read a missing path. Workers now use isolated target directories, and the main checkout's `xtask` was rebuilt.
- 2026-10-20 — Round-6 review fixes merged at 3dc0465 (Task 8): **blocker** — an undo rolled the id counters back, so a slot id was handed out twice (and with plugin state stored in `plugin-state/<slot-id>.bin`, the new effect inherited the old plugin's state); the domain now has `Project::keep_ids_above` and the counters are monotonic over a session. Also: the undo event carries the project as it stands, the parameter path validates before it touches the engine and edits a clone, the capture-ordering test now discriminates, the removed slot's state survives an undo, `NoProject` is used consistently, and the "live state overwrites the historical one" trade-off is written into the task file and the spec (S7). Application tests 110 → 119, domain 60 → 61.
- 2026-10-20 — Wave A merged: Task 19 at 92e9aaa (the `settings.toml` adapter — a damaged file is moved aside, unknown keys are preserved, a save never overwrites a file it could not read), Task 11 at b0c29a8 (the jobs port and the import flow — one job per file, epoch-guarded results, application tests 119 → 128), Task 24 at d71bc44 (the rmcp 3.6 stdio server and `infamous-audio mcp`; rmcp's own 16 MiB line limit sufficed), Task 17 at 256ffb3 (the `project.json` format crate). Deviations: rmcp 3.6 moved its API (`ServerConfig`, `ContentBlock`, RPITIT handler methods); the plan's `matches!` snippet was an unstable guard pattern; the settings crate uses the domain's own field names for its warnings; the storage crate's modules are public because crate-private items would be dead code. `cargo deny` now warns about two `toml` versions (0.9 ours, 1.1 elsewhere) — a warning only, the gate is green.
- 2026-10-20 — Wave B merged: Task 20 at 18bcd3f (the thread-pool job runner — cancellation, throttled progress, panic isolation), Task 12 at 3d02795 (the export job — the graph is snapshotted with the live plugin state and rendered on a worker thread), Task 18 at e43b89d (the folder repository — atomic saves, an OS lock, an `autosave/` folder and a containment check on every path from a project file; the spec's section 5 was updated to the autosave folder), Task 21 at c29a30e (the stem importer — the copy is removed on every failure path, and `safe_audio_name` is the only maker of names under `audio/`).
- 2026-10-20 — Wave-A review fixes merged: ca2a8b9 (Task 17: a non-finite slot parameter, a zero rate, a version of 0 and an out-of-range master ceiling are all typed errors now; the ceiling range went into the domain's `GraphSpec::validate`), 1959718 (Task 19: a save that cannot move a damaged file aside now fails instead of destroying it, a directory is never renamed away, an unknown platform is refused), c7486c8 (Task 11: a failed preparation flags its stem as unavailable, every failed job is reported the same way, the epoch comparison is the single guard, and a removed stem's audio is deleted when the project is left behind). Application tests 132 → 138.
- 2026-10-20 — Task 14 done at bda1ec6 (merged): the legacy import port and command — the old project is scanned, never written, and its audio is carried over through the normal import jobs.
- 2026-10-20 — Task 13 done at ad24540 (merged): the `EngineTelemetry` port, the `Peak`/`TelemetrySnapshot` types, the ten `EngineNotice` variants mirroring `EngineEvent` one for one, and `Command::PollEngine`. Application tests 138 → 148.
- 2026-10-20 — Task 22 done at 55d2fdd (merged) plus two follow-ups (0c22a63, 95d1f97): the legacy scanner. The plan's table was WRONG — the Python app kept audio in `stems/`, not the project root, so the plan would have imported nothing from a real old project; the extension list is now the v0.11.0 `INPUT_SUFFIXES` verbatim plus `caf` and `oga` (both decodable by symphonia); two skip reasons were corrected against the old sources (`regions/` holds rendered region exports, `locator.json` the play locator).
- 2026-10-20 — Task 15 done at 8435053 (merged): the engine publishes per-stem and master peaks through relaxed atomics and exposes the `EngineTelemetryHandle`; `poll_notices` translates the ten `EngineEvent` variants one for one. Engine lib tests 145 → 156. No allocation, lock, I/O or logging was added to the audio thread.
- 2026-10-20 — Task 24 review fixes merged at f3ab796: rmcp's own 16 MiB line limit DROPPED an oversized line silently, so the crate now brings its own bounded transport and answers it with a JSON-RPC parse error (`-32700`) while the connection stays open; `clippy::print_stdout` is scoped to the subcommands that legitimately print (a `println!` in the mcp path now fails the build — verified); the mcp subcommand no longer needs a home directory when `--status-file` is given. MCP crate 28 → 38 unit tests.
- 2026-10-20 — Task 25 done at 88c8437 (merged 58b16aa): `apps/desktop` — the composition root (`bootstrap::build`, `Paths`, `Options`, `Runtime`, `OfflineMixExporter`, `SharedCatalog`) with a headless test that drives create → import → play → peaks → save → export → close → reopen through `Application::execute` on the fake backend. The `gui` feature stays empty until Task 28.
- 2026-10-20 — Task 26 done at a10983a (merged): the headless `AppModel` — a pure function of `Event` + `TelemetrySnapshot` that never touches a port. 23 model tests. The `Event` enum has grown well past the plan's list (plugin install/enable, stem rename/ready/unavailable, settings warnings, log events) and each is handled explicitly.
- 2026-10-20 — Environment note: two `rs-check` runs died with a **rustc/LLVM crash (SIGILL/SIGSEGV)** while compiling an unrelated crate, and one gate run failed `infamous-adapter-plugins --test real_helper` while the same test passed in isolation and on a re-run. Both are environment/load flakes, not regressions; the gate is green on re-run.
- 2026-10-20 — Desktop phase merged so far: Task 28 (the window shell — options, shortcuts, dialogs and the close policy headless, a Vizia shell with toolbar, three regions and a status bar; the worker verified it on the machine's Wayland session), Task 29 (the transport bar), Task 30 (the mixer strips with live meters), Task 31 (the effect rack and the generic parameter panel), Task 32 (the plugin manager — a headless rule module plus an in-window modal, with `PluginStatus::{code,label}` added next to the types so there is ONE machine spelling and ONE prose spelling).
- 2026-10-20 — Two bugs found by the workers and fixed: the toolbar passed the ENABLE signals to Vizia's `disabled()`, so Save was greyed out exactly when there was something to save — the rule now lives in the headless `controls.rs` and both the toolbar and the transport follow it; and Vizia's reactive `disabled` does not see a change made after the view was built, so the views rebuild their controls when the answer changes.
- 2026-10-20 — **The milestone chain is verified end to end** (Task 25 follow-up at 1c0c03f): a headless test packages the first-party compressor the way `cargo xtask dist` does and drives list → install → enable → add as an effect → read the REAL parameters (Threshold, Ratio, Attack, Release, Makeup, Wet) → change one → undo the gesture. Two production fixes came out of it: the scan helper is now found beside the executable (a cargo test binary lives in `deps/`), and installing a plugin no longer copies into the user's home in a test run.
- 2026-10-20 — Desktop phase continued: Task 33 (the project flows — new, open, recents, recovery, batched drag-and-drop import, settings-driven export, and the unsaved-changes guard that asks before New, Open, Legacy import and Quit; New and Open are always enabled so the guard is always reached), Task 34 (the legacy import screen; the headless test imports a synthetic old project and asserts the old folder is byte-for-byte unchanged), Task 35 (the settings screen — the light/dark switch applies at once through `ThemeEvent::Select`, and the buffer, device and third-party switch are announced as restart-requiring; Apply writes `settings.toml`).
- 2026-10-20 — Note: the compressor's parameters are PLAIN (dB, ratio, ms, percent) — the plugin SDK builds nice_plug's `FloatParam`s with plain values and plain linear ranges, so the engine's `EffectParam` carries plain numbers and the plugin's own text. A worker's note claiming they are normalized was wrong; the correction is still to be made in the compressor test's comment.
- 2026-10-20 — Task 37 (docs) done at 1b6a48d (merged e3f2fef): `ARCHITECTURE.md` (the new crates, the main-thread rule, the data flow, the project folder, where the files live) and `README.md` (running the app, projects, plugins, old-project import, and the MCP setup for AI tools) — every command verified by running it.
- 2026-10-20 — **The final review found three BLOCKING bugs** (fresh reviewers, not the workers): **A1** two concurrent imports of the same base name corrupt each other's audio (the temp file name is derived from the target only, and the loser's error path deletes the winner's published file); **A2** a symlinked `audio/`, `cache/` or `autosave/` FOLDER lets the app write outside the project folder (the containment check covered file names, never those three directories); **B1** opening a second project keeps the first project's PLUGIN INSTANCES (slot ids collide across projects and the engine's diff ignores plugin values, so B plays with A's parameters and state, and the next save writes A's state into B). All three are fixed with regression tests (72fc7a2, e54f1b1, 2535e81).
- 2026-10-20 — **Correction to an earlier note in this ledger:** the compressor's parameters that reach the engine ARE normalized (0…1) — nice_plug deliberately reports every parameter to the host as `[0, 1]` and puts the plain value in the parameter's text ("-24.0 dB"). The plugin SDK's plain ranges only fix the plain↔normalized mapping. The project's stored value is therefore the normalized one, and the spec's `project.json` example (`"Threshold": -18.0`) shows a plain value — noted in the review as **O1**.
- 2026-10-20 — **The UI review found three more blocking bugs** and the MCP review one should-fix: **C1** the settings panel's Apply/Cancel could not be clicked (the hit test landed on the overflowing scroll content); **C2** after using Import, every later click and Space re-ran the import (the project grew from 4 to 47 stems); **C3** the rack offered NO effects, so no plugin could be added — the milestone was unreachable through the UI. Fixed: a669b22 (the scrim no longer swallows the shell's clicks — the root cause of C1, C4 and C10 was ONE thing: a widget that answered every window event), 8869d72 (the keyboard belongs to the text field and a dialog takes it with it — C2 and C6), e0f669d + f5ec37c (the app asks the catalogue at start-up AND the window is redrawn when the heartbeat changes something — C3), 7daad94 (the toolbar's buttons are built once — C8), 17eb9de (the `--data-dir` sandbox moved the SHARED plugin ledger, so the app and the CLI kept two ledgers — C9), 802baff (the mixer's strips scroll sideways — C5), c313cca (the heartbeat writes a signal only when it changed: 62 % → 3.5 % CPU idle, ~100 % → 23 % with 51 stems — C7), 99997cc (a future-dated `status.json` is not believed — D1).
- 2026-10-20 — The review is written down in `docs/superpowers/reviews/2026-10-21-subproject-4-app-shell-review.md`: 6 blocking findings (all fixed), 14 should-fix (all fixed), and the notes, plus the 10 mandated follow-ups and 4 new ones (F11 a read-only project has no decoded audio, F12 the light theme's tokens are not re-resolved — a bug in the Vizia fork, F13 the api-inventory misses the new public API, F14 a read-only open of the open folder releases the write lock).
- 2026-10-22 — The review's open follow-ups are closed on `fix/app-shell-followups`: A5 (a read-only open keeps the write lock of the open folder, `0570ba4`), A9 (every error that leaves the importer names its file — `PrepareError::Empty`/`Cancelled` now carry it, `2da5cb5`), A10 (a settings section of the wrong type falls back with a warning, `fa05f96`), B7 (the audio thread no longer allocates for a debug assertion, `cc0829d`), D2 (the server ends when its output breaks, `f54cd94`), D3 (a client that leaves before the handshake is not a failure, `ebf20e2`), D5 (a line that is JSON but unreadable is answered with `-32700`, `b78330f`), plus the two documentation follow-ups (F13 the api-inventory, O1 the spec's parameter example).
