# Waveform Editor (sub-project 5) — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then your single task
file. Nothing else is needed; if it is not enough, STOP and report that instead of guessing.

**Spec:** [`../../specs/2026-10-20-waveform-editor-design.md`](../../specs/2026-10-20-waveform-editor-design.md)
(decisions W1–W14). The spec is the authority for *what*; the task file is the authority for *how*.
Where a task file and the real code disagree, **the task file is wrong**: fix it in the same commit as
the code and say so in your report.

**API inventory:** [`api-inventory.md`](api-inventory.md) is written by Task 0 (the real Vizia draw,
scroll and textbox API, and the facts of the old v0.11.0 files). Tasks 13–21 refer to it.

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests; `unsafe_code`
  forbidden; every public item documented). `#[test]` functions and `#[cfg(test)]` modules are
  exempt; helpers in `tests/*.rs` start with an inner `#![allow(…)]` for exactly the lints they need.
- Layer rules (`cargo xtask arch-check`): `units` → nothing; `domain` → `units`; `dsp` → `units`;
  `application` → `units`, `domain`, `dsp`, `mir`; `adapters/*` → `units`, `application`, `domain`,
  `dsp`, `mir` and external crates, **never another adapter**; `apps/*` → everything; **`ui-kit` →
  nothing of ours** (it takes frame numbers, slices and closures, never `Region`, `StemId` or
  `PeakPyramid`). `domain` has no serde, no I/O, no threads, no logging.
- Errors: library crates use `thiserror`; only `apps/*` use `anyhow`. Ports return `PortError`;
  handlers map it to `AppError::Port { port, message }`.
- Edition-2024 clippy: `collapsible_if` fires on an `if let` nested in an `if`; write let chains.
- **Threads (app-shell S5).** `Application`, `NativeEngine` and Vizia live on the process main thread.
  Only job closures run elsewhere; they own their data (`Send`), get `Send + Sync` adapters
  (`Arc<dyn PeakStore>`, `Arc<dyn MixExporter>`) and return owned results through the `JobRunner`.
  Peaks are built only in jobs. `Arc<PeakPyramid>` is immutable and crosses threads without a lock.
- **Real time.** This sub-project changes **nothing** on the audio thread. The offline render (Task 4)
  is not real time and runs on a job thread.
- **Undo (app-shell S2).** `History` stores `Project` snapshots. A command that fails leaves project,
  history, engine and dirty flag untouched: edit a clone, apply it with `apply_project`, then
  `commit_edit(before, events)`. A drag is `BeginGesture … EndGesture` (one step); `CancelGesture`
  (Task 6) restores the gesture's start and records nothing.
- **Ids.** `StemId`, `SlotId` and now `RegionId` come from the project's counters, only ever grow in a
  session (`Project::keep_ids_above`) and are never reused.
- **Files.** Peak files, project files and exports are written atomically: `<name>.tmp-…` in the same
  directory, `sync_all`, `rename`. A name read from an old project (`regions.json`) is data, never a
  path. Export file names are made by `ProjectRepository::export_path` only (Task 8), from a slug of
  user text (`[a-z0-9-]`, max 48 chars).
- **Untrusted input.** `.peaks` files, `project.json` and the old `regions.json`/`beats.json` may be
  truncated, hand-edited or hostile: every length is checked before it is used, every float is checked
  with `is_finite`, files over a size cap are refused (peaks: 64 MiB, `regions.json`: 1 MiB,
  `beats.json`: 4 MiB). A bad file is *missing* (peaks) or a *report line* (legacy), never a panic.
- **Logs.** `tracing` in `application`, adapters and apps; `domain`, `dsp` and `ui-kit` do not log.
- **Dependencies.** No new external crate is needed. `legacy-import` gains `serde` + `serde_json`
  (workspace deps). `cargo deny check` stays green.
- **Theme.** No literal colours in Rust or CSS outside the token files: the region palette is eight
  new tokens `--ui-region-0` … `--ui-region-7` in both token files (Task 16), the waveform uses
  `--ui-wave` and `--ui-wave-dim` (Task 15). The desktop `css_contract` test enforces this.
- **Tests.** Test-first, always: write the failing test, run it, watch it fail for the reason the task
  states, implement, run it green. Application behaviour is tested through commands and events with
  the fakes in `crates/application/src/fakes.rs` (feature `fakes`). Adapters are tested on real files in
  `tempfile` directories. UI logic is tested headless; Vizia views with
  `infamous_ui_kit::gui::testing::Harness` (feature `test-support`).
- **Commits.** Conventional Commits; one commit per task with the message the task gives; never
  `--no-verify`; never commit to `main` or `design/rust-rewrite`; work on the task branch from
  `feat/waveform-editor`; never push. `mise run rs-check` is green before every commit.
- **Where plan and code differ the plan is wrong** (provenance: this plan was written from the code of
  `feat/app-shell` at `7068374` without compiling any snippet).

## Review Focus

Inputs the spec implies but no feature test of the happy path exercises, most likely first. Each has
its test in the task that owns the code.

1. **Undo after removing a stem that regions point at** → the stem leaves every region's set; undo
   brings stem, sets and waveform back (peaks are keyed by `CacheKey`, not `StemId`). Tests: Task 2
   `removing_a_stem_takes_it_out_of_every_region`, Task 5 `undo_of_a_stem_removal_restores_the_region_sets`,
   Task 18 `peaks_survive_a_project_rebuild`.
2. **A damaged, truncated, foreign or old-version `.peaks` file** (power loss, copied project, a later
   build) → treated as missing and rebuilt; a header claiming 4 billion buckets is refused before any
   allocation. Tests: Task 12 `a_truncated_file_is_missing`, `a_header_that_lies_about_its_length_is_missing`,
   `another_version_or_magic_is_missing`, `a_file_over_the_cap_is_missing`.
3. **Drags at the edges** — a region dragged past the project end or before 0, an edge dragged across
   the other edge, Esc mid-drag → clamped or refused, never inverted, Esc leaves no undo step. Tests:
   Task 2 `a_move_past_the_end_is_refused_and_changes_nothing`, Task 6
   `a_cancelled_gesture_restores_the_project_and_records_nothing`, Task 14
   `dragging_the_left_edge_past_the_right_keeps_one_frame`.
4. **Extremes of length and level** — a 3-hour stem, a 1-frame stem, samples above full scale, NaN
   in the cache → the pyramid always has a level, values clamp instead of wrapping, zoom clamps.
   Tests: Task 3 `samples_above_full_scale_clamp_and_do_not_wrap`, `non_finite_samples_count_as_silence`,
   `a_one_frame_source_has_one_level`; Task 14 `zoom_is_clamped_at_both_ends`,
   `a_three_hour_project_fits_without_overflow`.
5. **Region export under pressure** — the name is taken, the export folder is not writable, the region
   reaches past the end, the job is cancelled half-way through a stems export → a `-2` name, a failed
   job naming the path, silence past the end, and no partial file left behind. Tests: Task 8
   `a_taken_name_gets_a_number`, Task 9 `a_failed_stem_removes_the_files_already_written`,
   `a_region_past_the_end_still_exports`, Task 4 `a_looped_render_repeats_the_range_sample_exactly`, `a_looped_render_keeps_the_effect_tails_across_the_join`.
6. **A hostile old `regions.json`/`beats.json`** (wrong types, NaN, beats out of order, end before
   start, 50 MB) → the bad regions become report lines, the rest imports. Tests: Task 13
   `a_damaged_regions_file_is_one_report_line`, `beats_out_of_order_are_not_tempo_data`,
   `a_region_ending_before_it_starts_is_reported`, `an_oversized_file_is_reported_not_read`.
7. **Typing a name must not play the song** — Space, Delete and Ctrl+Z inside a `TextField` edit the
   text, not the transport or the regions. Tests: Task 17 `the_field_reports_focus`, Task 21
   `shortcuts_are_suspended_while_a_field_has_focus`.
8. **A peaks job for a stem or project that is gone** → its result is dropped by the epoch guard and
   never shown. Test: Task 7 `peaks_of_a_closed_project_are_dropped`.

## File Structure

```
crates/domain/src/region.rs  project.rs  lib.rs                 Region, rules, Project regions        (Tasks 1, 2)
crates/dsp/src/peaks.rs  loudness.rs  lib.rs                     PeakBuilder/PeakPyramid; Unity mode   (Tasks 3, 4)
crates/application/src/
  engine_ports.rs render_mix.rs job_ports.rs                      loop-aware render, ExportJob loop     (Task 4)
  session/regions.rs  session/history.rs                          region commands, CancelGesture        (Tasks 5, 6)
  peak_ports.rs  session/peaks.rs                                 PeakStore port, peaks job             (Task 7)
  storage_ports.rs                                                export_path                           (Task 8)
  session/export.rs                                               ExportRegion                          (Task 9)
  legacy_ports.rs  session/legacy.rs  session/import.rs           legacy regions                        (Task 10)
  command.rs event.rs error.rs fakes.rs lib.rs session/mod.rs     hot spots (Tasks 4–10)
crates/adapters/engine/src/render.rs                              offline loop                          (Task 4)
crates/adapters/storage/src/{format,convert,repository}.rs        v2 + export_path                      (Tasks 8, 11)
crates/adapters/audio-files/src/peaks.rs                          FilePeakStore                         (Task 12)
crates/adapters/legacy-import/src/regions.rs  scan.rs             old regions                           (Task 13)
crates/ui-kit/src/timeline/{mod,viewport,ruler,regions,peaks}.rs  headless timeline model               (Task 14)
crates/ui-kit/src/gui/{waveform,ruler,region_bar,playhead,text_field}.rs   views                        (Tasks 15–17)
crates/ui-kit/assets/themes/*.css                                 tokens                                (Tasks 15, 16)
apps/desktop/src/editor.rs  model/{mod,editor}.rs  bootstrap.rs  export.rs     headless editor model    (Task 18)
apps/desktop/src/ui/{mod,bottom,editor,region_strip,mixer,state}.rs  assets/shell.css                    (Tasks 19–21)
apps/desktop/tests/{headless,css_contract}.rs  scripts/desktop-smoke.sh                                   (Task 22)
ARCHITECTURE.md  README.md  docs/superpowers/reviews/2026-10-20-subproject-5-waveform-editor-review.md   (Task 22)
```

**Hot spots** (append conflicts expected and harmless): **A** = `crates/application/src/{command,event,
error,fakes,lib}.rs`, `session/mod.rs`; **D** = `apps/desktop/src/{lib.rs,ui/mod.rs,ui/state.rs,
model/mod.rs,shortcuts.rs}`, `assets/shell.css`; **K** = `crates/ui-kit/src/{lib.rs,gui/mod.rs}`,
`crates/ui-kit/assets/themes/*.css`.
