# Tempo Analysis (sub-project 6a) — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then your single task
file. Nothing else is needed; if it is not enough, STOP and report that instead of guessing.

**Spec:** [`../../specs/2026-10-21-tempo-analysis-design.md`](../../specs/2026-10-21-tempo-analysis-design.md)
(decisions T1–T14). The spec is the authority for *what*; the task file is the authority for *how*.
Where a task file and the real code disagree, **the task file is wrong**: fix it in the same commit as
the code and say so in your report.

**API inventory:** [`api-inventory.md`](api-inventory.md) is written by Task 0: the real names of
sub-project 5's code this plan builds on, the golden-capture environment and the path of the
user's rehearsal excerpt. Tasks 1, 12–15 refer to it.

## Global Constraints

- Everything of sub-project 5's `shared-constraints.md` "Global Constraints" applies unchanged:
  Rust `1.99.0`, edition `2024`, the workspace lints, the layer rules (`mir` → `units`, `dsp` only;
  `ui-kit` → nothing of ours; adapters never use another adapter), `thiserror` in libraries and
  `anyhow` only in `apps/*`, the thread rule (`Application`, engine and Vizia on the main thread;
  only job closures elsewhere), test-first, one Conventional Commit per task, never `--no-verify`,
  never push, `mise run rs-check` green before every commit.
- **Real time:** nothing in this sub-project runs on the audio thread. The tracker runs in a job.
- **`mir` is pure:** no I/O, no logging, no threads, deterministic; buffers allocated once per run,
  not inside the per-frame loops.
- **The librosa parameters are fixed** (spec section 4): hop 256, `n_fft` 2048, 128 Slaney mel
  bands, `power_to_db(ref=max, top_db=80)`, lag 1, median aggregate, centred frames with reflect
  padding, tempogram window 384, log-normal prior `start_bpm=120`, `std_bpm=1.0`, `max_tempo=320`,
  `tightness=300`, `trim=True`. Run at the **project rate**, no resampling (T9).
- **Goldens:** the tracker is accepted against outputs of tag `v0.11.0` with librosa `0.11.0`
  (Task 1). Tolerances: envelope max abs error ≤ 1e-3 after normalising to the golden's maximum;
  tempo estimate within 0.5 %; beats F-measure ≥ 0.98 at ±70 ms.
- **Untrusted input:** `analysis/tempo.json` and `project.json` may be truncated or hand-edited:
  caps (tempo file 8 MiB), finite numbers, strictly increasing beats; a bad tempo file is
  *ignored and re-analysed*, never an error dialog.
- **Undo:** the four settings commands are undoable (`History` snapshots); a finished analysis is
  **not** an undo step but makes the project dirty (T12).
- **Dependencies:** `rustfft` (MIT/Apache-2.0) is added to the workspace by Task 2;
  `cargo deny check` stays green. The golden capture (Task 1) runs Python through `uv` once; Python
  is never a build or test dependency.
- **Theme:** new tokens `--ui-grid-bar`, `--ui-grid-beat` (Task 13) in both token files; no literal
  colours outside them.
- **Where plan and code differ the plan is wrong** (provenance: this plan was written from
  sub-project 5's **plan**, which was not executed at the time, and from the code of
  `feat/app-shell` at `7068374`; no snippet was compiled).

## Review Focus

Inputs the spec implies but no happy-path test exercises, most likely first; each has its test in
the owning task.

1. **The tracker's octave error and the user's fix** — a half-tempo result, then ×2, then undo →
   the grid follows each step and undo brings the old factor back and re-analyses. Tests: Task 8
   `the_factor_is_undoable`, Task 9 `a_factor_change_makes_the_key_stale_and_runs_again`,
   Task 5 `a_start_bpm_twice_the_tempo_finds_twice_the_beats`.
2. **A result for inputs that changed meanwhile** (a stem removed or excluded while the job ran) →
   dropped, the next run follows; never a grid from the wrong stems. Tests: Task 9
   `a_result_whose_key_is_stale_is_dropped`, `a_running_job_is_cancelled_by_a_new_key`.
3. **A damaged, foreign or stale `analysis/tempo.json`** (copied from another project, other rate,
   truncated, 50 MB, beats out of order, NaN) → ignored, re-analysed, the project opens. Tests:
   Task 10 `a_tempo_file_of_another_key_or_rate_is_ignored`, `a_damaged_or_oversized_tempo_file_is_ignored`,
   `a_symlinked_analysis_folder_is_refused`.
4. **Edge audio** — silence, a 1-frame stem, a click with one beat, a 3-hour stem → "no tempo
   found" or a grid, never a panic, an overflow or a NaN BPM. Tests: Task 5
   `silence_has_no_beats`, `a_one_frame_input_has_no_beats`; Task 6
   `median_and_curve_need_two_beats`; Task 3 `the_envelope_of_a_short_input_has_one_frame`.
5. **The downbeat after a re-analysis or outside the grid** → the nearest beat is bar 1, numbering
   never panics on negative bars. Tests: Task 6 `a_downbeat_outside_the_grid_uses_the_nearest_beat`,
   `beats_before_the_downbeat_are_a_pickup`.
6. **Snapping without a grid or when beats are dense** → no snap without a grid; bars when beats
   are closer than 12 px; Alt never snaps. Test: Task 12 `snapping_follows_zoom_and_alt`.
7. **Excluding every stem** → no analysis, grid cleared, a clear status, re-including starts it
   again. Test: Task 9 `excluding_every_stem_clears_the_grid`.

## File Structure

```
crates/mir/tests/fixtures/{capture.py,*.wav,*.json}       goldens from v0.11.0                     (Task 1)
crates/mir/src/beats/{mod,stft,mel,onset,tempo,track}.rs   the tracker                              (Tasks 2–5)
crates/domain/src/tempo.rs  project.rs  lib.rs             TempoSettings, BeatGrid, project fields  (Tasks 6, 7)
crates/application/src/
  tempo_ports.rs  session/tempo.rs                         port, commands, the analysis job         (Tasks 8, 9)
  command.rs event.rs fakes.rs lib.rs session/mod.rs       hot spots
crates/adapters/storage/src/{format,convert,repository}.rs format 3, analysis/tempo.json            (Task 10)
crates/adapters/audio-files/src/tempo.rs                   FileTempoAnalyzer                        (Task 11)
crates/ui-kit/src/timeline/{grid,curve}.rs                 grid lines, snap, curve geometry         (Task 12)
crates/ui-kit/src/gui/{beat_grid,tempo_curve}.rs ruler.rs  views                                    (Task 13)
apps/desktop/src/{editor,pump,bootstrap}.rs model/*        tempo model, debounce, snap, wiring      (Task 14)
apps/desktop/src/ui/{editor,transport,statusbar}.rs        controls, overlay, transport             (Task 15)
apps/desktop/tests/headless.rs ARCHITECTURE.md README.md docs/superpowers/reviews/...               (Task 16)
```

**Hot spots** (append conflicts expected and harmless): **A** = `crates/application/src/{command,
event,error,fakes,lib}.rs`, `session/mod.rs`; **D** = `apps/desktop/src/{lib.rs,ui/mod.rs,
ui/state.rs,model/mod.rs}`, `assets/shell.css`; **K** = `crates/ui-kit/src/{lib.rs,gui/mod.rs,
timeline/mod.rs}`, the token files; **M** = `crates/mir/src/{lib.rs,beats/mod.rs}`.
