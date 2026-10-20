# App Shell — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then your single task
file. Nothing else is needed; if it is not enough, STOP and report that instead of guessing.

**Spec:** [`../../specs/2026-10-18-app-shell-design.md`](../../specs/2026-10-18-app-shell-design.md)
(decisions S1–S19). The spec is the authority for *what*; the task file is the authority for *how*.
Where a task file and the real code disagree, **the task file is wrong**: fix it in the same commit as
the code and note it in the ledger.

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests; `unsafe_code`
  forbidden; every public item documented). `clippy.toml` exempts `#[test]` functions and
  `#[cfg(test)]` modules, not helpers in `tests/*.rs` or benches: such files start with an inner
  `#![allow(…)]` for exactly the lints they need.
- Layer rules (enforced by `cargo xtask arch-check`): `units` → nothing; `domain` → `units`;
  `application` → `units`, `domain`, `dsp`, `mir`; `adapters/*` → `units`, `application`, `domain`,
  `dsp`, `mir` and external crates, **never another adapter**; `apps/*` → everything; `ui-kit` →
  nothing of ours. `domain` has no serde, no I/O, no threads, no logging.
- Errors: library crates use `thiserror`; only `apps/*` use `anyhow`. Ports return `PortError`
  (`infamous_application::PortError(pub String)`); handlers map it to `AppError::Port { port, message }`.
- Edition-2024 clippy: `collapsible_if` fires on an `if let` nested in an `if`/`if let`; write let
  chains.
- **Threads.** The `Application`, the `NativeEngine` and Vizia all live on the process main thread (spec
  S5). CLAP requires every plugin lifecycle call on one thread and `ClapControl` is `!Send`. Only job
  closures run elsewhere; they receive owned data and `Send` handles, and return owned results through
  the `JobRunner`. The offline export constructs its own `OfflineEngine` inside the job closure (its
  plugin instances live and die on that worker thread, never shared with the live engine).
- **Real time.** Nothing on the audio thread allocates, locks, does I/O or logs. The only audio-thread
  change in this plan is the peak telemetry (Task 15): relaxed atomic stores into preallocated
  `AtomicU32` cells.
- **Undo (S2).** `History` stores `Project` snapshots. A command that fails must leave project, history,
  engine and dirty flag untouched: work on a clone, ask the engine, then commit.
- **Ids (spec section 2).** `StemId` and `SlotId` come from the project's counters and are never
  reused. `Project::from_graph` seeds the counters above the highest id present.
- **Files.** Project and settings files are written atomically: write `<name>.tmp-…` in the same
  directory, `sync_all`, `rename`. File names under `audio/` are never taken from user input
  unchecked: `safe_audio_name` (Task 21) is the one function that makes them. No path read from a
  project file is joined to the project folder without the containment check `resolve_inside`
  (Task 18), which also refuses symlinks that leave the folder.
- **Logs.** `tracing` in `application`, adapters and apps. `domain` does not log. Logs contain paths
  and parameters, never audio samples.
- **Dependencies** (Task 1 adds them, `cargo deny check` must pass after each change): `toml`
  (MIT/Apache-2.0), `rfd` (MIT), `rmcp` + `tokio` (CLI `mcp` subcommand only, spec S15), `vizia` is already pinned by
  sub-project 3. No GPL, no MPL-modified. `serde`/`serde_json` are already workspace dependencies.
- **Tests.** Test-first, always: write the failing test, run it, watch it fail for the reason the task
  states, implement, run it green. Application behaviour is tested through commands and events with
  the in-memory fakes in `crates/application/src/fakes.rs` (they use `Rc<RefCell<…>>` — except
  `FakePluginCatalog` and `FakeSourceCache`, which use `Arc<Mutex<…>>` — so they are single-threaded
  like the app). The fakes live behind the `fakes` Cargo feature of `infamous-application`, so a
  downstream crate that uses them needs `infamous-application = { features = ["fakes"] }`.
  Adapters are tested on real files in `tempfile` directories. UI logic
  is tested headless (`--no-default-features`).
- **Commits.** Conventional Commits; one commit per task with the message the task gives; the
  commitizen hook runs; never `--no-verify`; never commit to `main` or `design/rust-rewrite`; work on
  `feat/app-shell`; never push. `mise run rs-check` is green before every commit unless the task says it
  is *deliberately red* and names why.
- **Where plan and code differ the plan is wrong.** The first-run of a task may find small differences
  (names, a lint); fix them and keep the plan file in step.

## Review Focus

The spec is a vision document; these are the inputs that will bite a person using the app, with the
behaviour they expect. Each has a test in the task that owns the code.

1. **Close or crash with unsaved work** → recovery is offered, never silent loss, and a failed or
   cancelled save never destroys the previous `project.json`. Tests: Task 18 `a_failed_save_keeps_the_old_file`,
   `a_newer_autosave_is_offered_for_recovery_and_a_save_clears_it`; Task 9
   `closing_a_dirty_project_without_force_is_refused`, `a_failed_save_leaves_the_project_dirty`.
2. **A hostile or damaged project folder** (`..` or absolute path in `audio` or a state file, symlink out
   of the folder, truncated JSON, a newer `format_version`) → typed error naming the file, nothing outside
   the folder is read or written, nothing is changed. Tests: Task 17
   `a_newer_format_is_reported_with_its_version_before_anything_else_is_read`, Task 18
   `a_newer_format_is_rejected_with_its_version`, `a_state_file_that_points_outside_the_folder_is_rejected`,
   `a_stem_path_escaping_the_project_is_rejected`, `damaged_json_is_unreadable_and_names_the_file`.
3. **Two instances on one project** → the second gets `Locked`, no data is corrupted; a reader is still
   welcome. Test: Task 18 `a_second_writer_gets_a_locked_error`; Task 33 offers "open read-only".
4. **Import of a bad file** → the job fails with the file name and reason, the project is unchanged,
   the half-copied file is removed. Tests: Task 11
   `a_failed_import_removes_the_copied_file_and_changes_nothing`; Task 21
   `a_file_that_cannot_be_decoded_leaves_nothing_behind`, `a_cancelled_import_leaves_nothing_behind`.
5. **Undo/redo must never desynchronise the engine** → after any undo the engine's graph equals
   `Project::graph()`. Tests: Task 7 `undo_resyncs_the_engine_with_the_project`, Task 8
   `undo_of_an_added_effect_removes_it_from_the_engine`,
   `a_parameter_drag_is_one_undo_step_and_undo_restores_the_plugin`.
6. **A slider drag is one undo step, not hundreds**, even when the project is replaced or closed
   mid-gesture. Tests: Task 7 `a_gesture_is_one_undo_step`, `loading_a_graph_resets_history_and_gesture`;
   Task 9 `closing_the_project_ends_the_gesture_and_forgets_the_history`.
7. **Hand-edited or half-written settings never stop the app from starting** → invalid values fall back
   to defaults with a warning; a corrupt file is moved aside, not deleted. Tests: Task 19
   `a_corrupt_file_is_moved_aside_and_defaults_are_used`, `invalid_values_in_a_good_file_become_warnings`;
   Task 25 `build_with_a_corrupt_settings_file_starts_with_defaults_and_a_notice`.
8. **A plugin that disappeared** → the project opens, the slot is a labelled pass-through, saving keeps
   its state byte for byte. Tests: Task 9 `a_missing_plugin_slot_keeps_its_state_through_a_save`; Task 8
   `a_slot_the_engine_cannot_answer_for_keeps_its_stored_state`.
9. **Meters and the playhead keep moving while a job runs** → the pump never blocks on a job, a
   channel, a file or the engine. Tests: Task 27 `a_slow_job_does_not_stall_the_pump`; Task 20
   `poll_does_not_block_when_nothing_happened`.
10. **The MCP server never changes anything and never crashes on garbage input** → unknown tools,
    malformed arguments, oversized lines and a missing `status.json` give a JSON-RPC error or a "not
    running" result. Tests: Task 23 `only_read_only_commands_can_ever_be_executed`,
    `bad_arguments_are_rejected_before_any_command_runs`, Task 24
    `unknown_methods_garbage_and_non_requests_get_the_standard_errors`,
    `an_oversized_line_is_refused_and_the_next_line_still_works`.
11. **A graph load must not restart a running plugin** just because its values changed. Test: Task 16
    `a_second_load_with_new_plugin_values_does_not_rebuild_the_plugin`.

## File Structure

```
Cargo.toml  deny.toml                                        deps, members                     (Tasks 1, 17, 19, 20, 22, 23, 25)
crates/domain/src/
  project_name.rs  project.rs  chain_edit.rs  settings.rs     Project model, names, slots, settings   (Tasks 2-5)
crates/application/src/
  session/{mod,mix,history,effects,lifecycle,import,export,legacy}.rs   SessionHandler               (Tasks 6-14)
  history.rs  storage_ports.rs  job_ports.rs  settings_ports.rs                                       (Tasks 7, 9-11)
  telemetry_ports.rs  legacy_ports.rs  settings_handler.rs                                            (Tasks 10, 13, 14)
  command.rs  event.rs  error.rs  router.rs  fakes.rs  lib.rs  engine_ports.rs                        (Tasks 6-14)
crates/adapters/
  engine/src/{meters,telemetry}.rs + live/voice/engine      peak telemetry, notices, plugin-aware diff   (Tasks 15, 16)
  storage/        project.json format, folder repository                                              (Tasks 17, 18)
  settings/       settings.toml                                                                       (Task 19)
  jobs/           worker pool                                                                         (Task 20)
  audio-files/    FileStemImporter                                                                    (Task 21)
  legacy-import/  old project scanner                                                                 (Task 22)
  mcp/            tools, status snapshot, JSON-RPC server                                             (Tasks 23, 24)
apps/cli/         `mcp` subcommand, NoSettings stub                                                   (Tasks 10, 24)
apps/desktop/src/
  main.rs  lib.rs  paths.rs  bootstrap.rs  catalog.rs  export.rs        composition root              (Task 25)
  model/{mod,project,status}.rs                                          AppModel                      (Task 26)
  pump.rs                                                                30 Hz main-thread pump        (Task 27, 31, 33)
  options.rs  shortcuts.rs  dialogs.rs  close_policy.rs  ui/{mod,state,toolbar,statusbar}.rs           (Task 28)
  transport.rs ui/transport.rs  bindings.rs ui/mixer.rs  rack.rs ui/rack.rs                           (Tasks 29-31)
  plugin_rows.rs ui/plugins.rs  flows.rs ui/projects.rs  legacy.rs ui/legacy.rs  settings_draft.rs ui/settings.rs   (Tasks 32-35)
  assets/shell.css  tests/{headless.rs,css_contract.rs}                                                 (Tasks 25, 28)
scripts/desktop-smoke.sh  mise.toml  .github/workflows/ci.yml                                         (Task 36)
ARCHITECTURE.md  README.md  docs/superpowers/reviews/...                                              (Task 37)
```
