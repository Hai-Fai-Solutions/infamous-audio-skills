# Review — sub-project 6a (tempo analysis), Task 8: `application` tempo settings commands

Commit reviewed: `e349c96` (5429234..e349c96), worktree `ta-08`.

**Spec compliance: ✅** (all commands/events/errors present; 4 reasoned deviations, one of which has a defect, see I1)
**Quality: not approved**: 2 Important findings (I1, I2). Both are small to fix.

## Verified

- `Command::{SetTempoFactor(i8), SetDownbeat(Option<FrameCount>), SetBeatsPerBar(u8), SetTempoExcluded{stem,excluded}}`, `kind()` = variant name; `Event::TempoSettingsChanged(TempoSettings)`; `AppError::InvalidTempo(#[from] TempoError)` with `#[error("{0}")]`; `mod tempo;` + dispatch arm; `pub(super) fn handle_tempo`. All match the brief.
- Undo/redo: the snapshot is taken via `self.snapshot()` (None inside a gesture → the edit folds into the gesture; `History::end_gesture` records one step only if the project changed). `commit_edit` records + clears redo. Tested (`corrections_inside_a_gesture_are_one_step`, `a_new_edit_after_an_undo_clears_the_redo_tail`).
- Engine-load claim is **true**: `undo`/`redo` → `apply_project` (`session/history.rs:95-114`) always calls `engine.load`. So the plan's test (counting loads across Undo/Redo) could never pass. The replacement test counts loads only around the edit. It has power: a mutant that adds `engine.load` to `handle_tempo` is killed.
- Dirty flag: `handle()` compares project vs saved after every command, so a real change marks the project dirty and a no-op cannot. No per-command work is needed.
- Task 9 handoff: Task 9 consumes only `Command::SetTempoFactor/SetTempoExcluded`, `handle_tempo`'s module and its imports (`AudioEngine`, `AppError`, `Event`); its `tests::job` sub-module defines its own `run`/`rig` and can see the private parent items anyway (Task 8 made `session`/`run` private instead of the plan's `pub(super)`, which is harmless). `analysis_key` includes `tempo.factor` and the excluded set (through `tempo_inputs`), so these commands make the key stale as Task 9 expects. Task 14's pump starts its 2 s debounce on `TempoSettingsChanged` (and `ProjectChanged` for undo/redo). Every real change emits it. No names mismatch.
- Hot-spot edits (`command.rs`, `event.rs`, `error.rs`, `session/mod.rs`) are purely additive. There is one extra additive edit in `crates/domain/src/tempo.rs` (new variant). No other task matches `TempoError` exhaustively, so it merges cleanly.
- `cargo test --release -p infamous-application --features fakes`: 220 pass. clippy `-D warnings` and `fmt --check` are clean.

## Mutation results (scratch copy, full crate test run)

| # | Mutant | Result |
|---|---|---|
| M1 | no-op still records an undo step (early return removed) | killed |
| M2 | factor not validated | killed |
| M3 | meter not validated | killed |
| M4 | wrong error for downbeat (NoProject) | killed |
| M5 | downbeat `>` → `>=` | killed |
| M6 | downbeat check off | killed |
| M7 | `excluded.insert` skipped | killed |
| **M8** | **`excluded.remove` skipped** | **SURVIVED** |
| M9 | no event | killed |
| M10 | history not recorded | killed |
| M11 | gesture ignored (`project.clone()` instead of `snapshot()`) | killed |
| M12 | unknown-stem pre-check off | killed |
| M13 | downbeat value ignored | killed |
| M14 | event carries the old settings | killed |
| M15 | `engine.load` added to the edit | killed |

## Findings

### Important

1. **I1: The downbeat check refuses every downbeat while the project has no prepared audio.** In `crates/application/src/session/tempo.rs:25-26`, `Project::length()` (`domain/src/project.rs:645`) is the longest *prepared* stem and returns 0 when none is prepared. So `SetDownbeat(Some(x>0))` fails with `DownbeatOutsideSong` in a new or reopened project until the stems are prepared, or for good if they are unavailable. A realistic case is Task 16's flow: delete `cache/` and reopen. The grid comes back from `analysis/tempo.json` and the UI offers "the bar starts here" (Tasks 14/15 send the nearest grid beat), but stems are still re-preparing, so the command is refused. The sibling check `Project::check_inside` (`project.rs:764-766`) has the same semantics but skips the check while `length == 0` ("once there is any"). The spec also has no refusal at all: §"The downbeat lies outside the grid → the nearest beat is used". There is a second trap: `FakeStemImporter` prepares 1 000 frames, while Task 9's `FakeTempoAnalyzer` places beats up to 456 000. Any later fake-driven test that sets the downbeat to a grid beat will be refused. **Fix:** either drop the validation (spec-faithful), or mirror `check_inside` with `length > FrameCount(0) && at > length`, and add a test for the 0-length case.
2. **I2: Un-excluding a stem is never tested (M8 survives).** `tempo.rs:44` `settings.excluded.remove(stem)` can be deleted with every Task 8 test still green. `including_a_stem_that_was_never_excluded_is_harmless` only covers the no-op. The spec row "adds/removes from `tempo.excluded`" is half-covered. Task 9's `excluding_every_stem_clears_the_grid` would catch it later, but this task owns the command. **Fix:** exclude stem 2, then include it again, and assert `excluded` is empty, one step per command, and a `TempoSettingsChanged` event.

### Minor

3. **M1: The no-op behaviour differs from the sibling handlers and the brief.** `tempo.rs:54-57` returns `Ok(vec![])` (no event, no `HistoryChanged`, no step) for an unchanged value. `update_mix` (`session/mix.rs:56-71`) and `handle_region` (`session/regions.rs:16-52`) always record and emit, and the brief says the event comes "after each of them". The deviation is harmless for the consumers: Task 14's model only copies settings from the event, and without an event the pump does not debounce, which is correct because the key is unchanged. Task 9 tests always change values. It is also the better UX. Accept it, but record it in the plan's deviation notes and the Task 14 brief ("a no-op command produces no events").
4. **M2: Naming and field types of the new variant.** `domain/src/tempo.rs:31-36`: the variant `DownbeatOutsideSong` only covers *past the end* (the message says "past the end"). `PastEnd`/`DownbeatPastEnd` would be more exact. Its fields are `u64`, whereas the analogous `ProjectError::RegionPastEnd` uses `FrameCount`. `FrameCount` would be consistent and keep `Copy`. If I1 is fixed by dropping the check, remove the variant too.
5. **M3: The validation lives in the application layer.** The rationale (stored projects may hold a downbeat past a shortened song, so `Project::set_tempo` must not refuse it) is sound. The rule would still read better as a domain helper next to `check_inside`, as the regions do.
6. **M4: Doc comment.** `command.rs:326-327`: the `SetDownbeat` doc does not mention the refusal (if kept).
7. **M5: Test coverage gap.** `SetTempoFactor` is not in the no-reload loop (`tempo.rs:137`). The code path is shared, so the risk is low; adding it costs one line.
8. **M6: Redundant check.** The unknown-stem pre-check (`tempo.rs:38`) duplicates `set_tempo`'s `check_exclusions` for `excluded: true`. It is needed for `false`, because the no-op return would otherwise hide the unknown id. That is fine, but a short comment saying why would help.
