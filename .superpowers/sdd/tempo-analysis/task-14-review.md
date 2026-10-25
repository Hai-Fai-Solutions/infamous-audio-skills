# Task 14 review — sub-project 6a (tempo analysis): desktop tempo model, 2 s wait, snapping, wiring

Commit 85b2c58 (feat/tempo-analysis-task-14), reviewed against the task-14 brief (worktree copy with the
"As built" note), shared-constraints.md, api-inventory §2.6, and spec §3, §5, T4, T13 and §7.

**Spec compliance: ❌**: two §7 rows are not met in the model (findings 1 and 2).
**Quality: not approved**: findings 1–4 have to be fixed first. 5–6 are test gaps, the rest are minor.

## Verification

- `cargo build -p infamous-adapter-engine --bins && cargo test --release -p infamous-desktop`: 219 lib tests pass, and so do all the integration binaries.
- Probe tests, run on a scratch copy at `$SCRATCH/m14`, confirmed findings 1 and 2. Both fail on the commit as built.
- Mutants: I ran 36 on the scratch copy. 24 were killed. 12 survived, and 5 of those are equivalent (see the table). The worktree was not changed.

## Findings

### Critical

**1. When every stem is excluded, the model keeps the grid the session cleared** (`apps/desktop/src/model/mod.rs:379`; spec §7 "Every stem excluded → … grid cleared"; Task 15's acceptance says "grid gone").
`SetTempoExcluded` emits only `TempoSettingsChanged` and `HistoryChanged`, and no `ProjectChanged` (`session/tempo.rs:58`, `commit_edit`). Then `AnalyseTempo` clears the project's grid and emits only `TempoFailed { NO_STEMS_REASON }` (`session/tempo.rs:89-109`). The model's `TempoFailed` arm only sets the status. So `model.tempo.grid` keeps the old grid: `grid_beats` keeps drawing lines, drags keep snapping to a grid the project no longer has, and `position_label` keeps showing bars. The application exports `NO_STEMS_REASON` (`application/src/lib.rs:73`) so that the desktop can tell this case apart. Probe `probe_excluding_every_stem_clears_the_model_grid` fails.
Fix: `Event::TempoFailed { reason } if reason == NO_STEMS_REASON => { grid = None; status = Failed(..) }`, plus a test. A cleaner option is for the session to emit something that carries the cleared grid, but that is outside Task 14.

### Important

**2. "Analysing tempo…" (or a stale "Tempo: cancelled") can stick while the grid on screen is current** (`apps/desktop/src/model/tempo.rs:48-69`).
`follow` keeps `Analysing` and `Failed` across every rebuild. Example: the ×2 analysis runs (a 3-hour song takes about 30 s), and the user presses Undo. The undo's `ProjectChanged` brings back grid G with its current key. `follow` leaves the status at `Analysing`. Two seconds later `AnalyseTempo` returns at once, because `grid_key == key` (`session/tempo.rs:112-117`), without cancelling job A or emitting anything. A's result is then dropped as stale and produces only `JobFinished`. The status bar shows "Analysing tempo…" indefinitely, although Task 15's acceptance says "Undo → the old grid at once (no 'Analysing')". The same thing happens with `Failed` after an undo back to a grid that matches. Probe `probe_analysing_is_not_stuck_after_an_undo_back_to_the_grid` fails.
Fix: in `follow`, when `project.beat_grid().key() == project.analysis_key(ALGORITHM_VERSION)`, set the status from the grid (`Ready`/`NoTempo`) whatever it was before. The session never analyses a key that is already current, so in that state `Analysing`/`Failed` are always stale. Alternatively, clear `Analysing` on `JobFinished`/`JobFailed`/`JobCancelled` of the `JobKind::TEMPO` job. Also worth sending to the Task 9 owner: `analyse_tempo` should cancel a running job for another key when it skips because the grid is current.

**3. Resizing one edge also snaps the other edge, which the user did not touch** (`apps/desktop/src/editor.rs:386-402`, which goes through `snap_outcome`'s `Resize` arm).
`DragOutcome::Resize` from a right-edge drag carries the region's *original* start (`ui-kit/src/timeline/regions.rs:181-187`). `snap_outcome` snaps both `start` and `end`. So a region placed off the grid (with Alt, imported, or from a legacy conversion) jumps its left edge as soon as its right edge is dragged without Alt. Spec T13 says "a drag's result is snapped", which means the edge being dragged. The editor can fix this here: look up the region with `region_of(model, key)` and keep any edge that equals the region's current value unsnapped. Or fix `snap_outcome` in ui-kit and tell the Task 12 owner.

**4. `position_label` and `grid_beats` redo the full work on every call, and Task 15 calls both each heartbeat** (`editor.rs:481-510`).
`bpm_at` rebuilds the whole curve (allocating every interval) on every call (`domain/src/tempo.rs:211`). `grid_beats` calls `bar_beat` once per beat, and each call repeats `downbeat_index`, a binary search. That is O(n log n) plus a fresh `Vec`, and `set_if_changed` then compares it element by element. Task 15's heartbeat writes both signals at heartbeat rate (task-15 lines 119-125). The hover closure calls `position_label` on every mouse move, and `commands_for` calls `grid_beats` on every drag step. At about 22k beats for 3 hours this is not fatal (sub-millisecond), but it is wasted work on the UI thread on every frame. Fix: compute `downbeat_index` once in `grid_beats`. Cache the `Vec<GridBeat>` and the curve on `TempoView`, recomputed only when `grid` or `settings` changes (in `follow`, the `TempoAnalysed` arm and the `TempoSettingsChanged` arm). Then `position_label` can look up the BPM in the cached curve with a binary search.

**5. The move-snap test does not test `span`** (`editor.rs:1375`). Mutant M15 (span always 0) survives. With region 3 at 1000 frames and start 479 500, the grid ends at 456 000, so the result is the same with any span. The brief asked for the real 5-argument `snap_outcome` with the grabbed region's length, but no test proves the length is passed. Use a grid that reaches the project end, for example beats up to 480 000, and assert that the start lands on the latest line that still fits (456 000 rather than 480 000).

**6. Undo/redo, and two of the stem events, do not move the deadline in any test** (`pump.rs:404-418`). M2 (`StemAdded`), M5 (`StemUnavailable`) and M8 (`ProjectChanged`) survive. T4 names undo/redo explicitly, and `ProjectChanged` is the only event that carries them. Add a test that runs `Command::Undo` after a tempo edit and asserts one `AnalyseTempo` 2 s later, and add `StemAdded`/`StemUnavailable` to `every_input_event_restarts_the_wait`.

### Minor

7. `snapped`/`snapped_range` check `self.alt` and also pass `snap_mode()`, which returns `Free` for Alt (`editor.rs:387, 407`). The check is done twice, and the mutants on either half are equivalent (M14, M14b, M16). Keep one. Better is the `beats`/`mode` computed once, as the brief describes. No test covers Alt on a loop drag.
8. The failure text reads "Tempo: No stems for the tempo" (`model/tempo.rs:83`), while Task 15's acceptance expects "No stems for the tempo". Show `NO_STEMS_REASON` as it is.
9. The summary range is never tested (M25 survives). With fewer than 16 intervals the curve is empty and the line reads "120–120 BPM". Print a single BPM when the rounded low and high are equal, and test the range.
10. In `the_summary_names_the_range_the_median_and_the_suspects`, `starts_with("Tempo ")` also matches "Tempo from 2 of 2 stems" (M24 survives). Assert `!contains("from")` for `used == included`.
11. `position_label` is never tested with the frame exactly on a beat (M21, `<=` versus `<`, survives). Add `FrameCount(5 * 24_000)` → "2.2".
12. When a rebuild leaves no grid, `follow` sets the status to `Idle` (`tempo.rs:61`). M28 survives because `summary` returns `None` without a grid anyway, so a `Ready` status with no grid goes unnoticed. Add an assertion on the status after the "grid None" rebuild in the existing test.
13. On a rebuild, the derived `Ready { used, included }` uses the *current* inputs even when the grid is stale (key ≠ current key), for example after a factor change and before the new result arrives. In that window, "Tempo from x of y" describes the new inputs, not the grid. Acceptable, but worth a comment, or derive `Ready` only when the keys match (this falls out of the fix in finding 2).
14. `DownbeatAt` maps to the nearest beat even on a grid with fewer than 2 beats (`NoTempo`, `editor.rs:207-212`). It is harmless, but `filter(|g| !g.is_empty())` would match `position_label`.

## Points checked and found sound

- Every `AppModel.tempo` event arm is there. An empty grid gives `NoTempo`. `reset_project_state` resets the tempo view. Opening a project with a stored grid gives `Ready`. Deriving the status at rebuild time is a sound idea, apart from findings 2 and 13.
- The suspect count is `grid.suspects().len()`, the same source as the lane dots. A suspect past the last curve window is covered by a test.
- The pump:
  - One `AnalyseTempo` after 2 s of quiet. The deadline is consumed when it fires.
  - Nothing is sent without a project.
  - The deadline is cleared on close, and an open re-arms it.
  - Mute and region edits are not inputs. They emit `MixChanged`/`RegionsChanged`, and `tempo_inputs` ignores mute. This is correct.
  - `SetDownbeat`/`SetBeatsPerBar` re-arm the deadline through `TempoSettingsChanged`, which is harmless because the key check makes the request free.
- **No retry loop:** none of `TempoFailed`, `JobFinished`, `TempoAnalysing` or `DirtyChanged` is an input event, and the session's `tempo_failed` key guard makes a repeated request a no-op.
- **AnalyseTempo during a gesture:** region drags do not change the key, so the request does nothing. A result that lands mid-gesture is patched into the gesture snapshot by `finish_tempo`, and the no-stems clearing is patched the same way. Not gating on the gesture is fine.
- The `Clock` use is consistent (`clock.now()` in `apply_all`, `now` in the tick).
- `DownbeatOutOfRange` produces an Info status line, and a test covers it.
- `RulerContext` maps to `DownbeatAt`, which maps to `SetDownbeat(Some(nearest beat))`.
- `EditorState.alt` is consumed only by `commands_for`. Nothing else in Task 14 needs it. Task 15 must set it before every `commands_for`, including the loop drag.
- `bootstrap.rs` has `.with_tempo(Arc::new(FileTempoAnalyzer::new()))` next to `with_peaks`.
- The edits to the shared files are minimal and well placed.

## Mutants (36 run: 24 killed, 12 survived)

| # | Mutant | Result |
|---|---|---|
| M1 | TEMPO_WAIT 2 s → 0 | killed |
| M2 | StemAdded not an input | **survived** (finding 6) |
| M3 | StemReady not an input | killed |
| M4 | StemRemoved not an input | killed |
| M5 | StemUnavailable not an input | **survived** (finding 6) |
| M6 | TempoSettingsChanged not an input | killed |
| M7 | ProjectOpened not an input | killed |
| M8 | ProjectChanged (undo/redo) not an input | **survived** (finding 6) |
| M9 | close keeps the deadline | survived; equivalent (covered by the no-project check, and an open overwrites the deadline) |
| M10 | sent with no project | killed |
| M11 | deadline not consumed | killed |
| M12 | DownbeatOutOfRange → Error | killed |
| M13 | grid_beats bar off by one | killed |
| M14 / M14b | Alt early return removed / snap_mode never Free | survived; equivalent (finding 7) |
| M15 | span always 0 | **survived** (finding 5) |
| M16 | loop ignores Alt early return | survived; equivalent (finding 7) |
| M17 | loop empty fallback dropped | killed |
| M18 | loop not snapped | killed |
| M19 | drag not snapped | killed |
| M20 | DownbeatAt uses the raw frame | killed |
| M21 | position_label `<` | **survived** (finding 11) |
| M22 | RulerContext → Err | killed |
| M23 | used/included swapped | killed |
| M24 | `used <= included` | **survived** (finding 10) |
| M25 | range = median | **survived** (finding 9) |
| M26 | rebuild used = included | killed |
| M27 | rebuild never derives the status | killed |
| M28 | rebuild None keeps the status | **survived** (finding 12) |
| M29 | failure leaves the status (stays Analysing) | killed |
| M30 | empty grid → Ready | killed |
| M31 | reset keeps the tempo | killed |
| M32 | rebuild skips follow | killed |
| M33 | settings event ignored | killed |
| M34 | wrong plural | killed |
| M35 | rebuild ignores the settings | killed |
