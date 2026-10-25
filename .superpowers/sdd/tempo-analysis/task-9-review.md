# Review — sub-project 6a (tempo analysis), Task 9: `TempoAnalyzer` port and the analysis job

Range 4dc302f..c328299 (one commit, worktree `ta-09`). Baseline `cargo test --release -p infamous-application --features fakes`: 236 pass. I ran the mutants and probe tests on scratch copies outside the worktree, which was not touched.

**Spec compliance: ❌**: two §7 rows are not met (#2, #3), and T12 is weakened in a common case (#1).
**Quality: not approved**: the lifecycle edge branches have no tests (7 mutants survive in the job state machine).

## What is right

- The decision table works as the brief says: no project/analyzer/runner, a stem still waiting, key `None`, the same key, and replace. The values are copied out before the `&mut` calls.
- **Stale results:** a key mismatch drops the result (M2 killed). Results that arrive out of order are handled correctly: probe P5 had the cancelled A land after B, and A was dropped while B installed. A result that arrives after close or a new project is dropped by the epoch (M4 killed).
- **Cancelling the older job** is tested (M3 killed). `tempo_job_ended` and `tempo_job_failed` check the job id, so a late event from a replaced job does not clear the current one.
- **`History::patch_gesture`** is right against `history.rs`. It touches only the gesture start snapshot, never the undo or redo stacks, so a result never clears redo (asserted by `!can_redo()`). An unchanged gesture stays no step, and a gesture that edits stays one step and keeps the grid (M1 killed).
- **Undo/redo ping-pong: no endless loop.** Probe P1: an undo that loses the grid re-analyses once. After that the grid is carried by the `commit_undo`/`commit_redo` swaps of the live project, so the second undo and the redo both keep it and `AnalyseTempo` is empty. The Task 14 pump is debounced on input events (it ignores `TempoAnalysed`/`TempoFailed`/`JobFinished`), so a result never triggers another analysis.
- **Dirty flag:** setting the grid on the live project goes through `handle`'s saved comparison, and `DirtyChanged(true)` is asserted (M7 killed).
- **Unavailable stems** are not waited for, are left out of the inputs and are still counted in `included`. The test drives a real failed prepare (M8, M8b, M16 killed).
- **`tempo_idle_reported`** fixes the plan's bug of reporting on every call (M11 killed).
- The edits to the hot-spot files are additive. They fit with Task 8's `tempo.rs`, and the no-op rule is untouched. `JobFailure(e.0)` keeps the port's message. The spec §2 amendment matches the plan's "undo brings back the grid" test.

## Findings

### Critical
None.

### Important

1. **Undoing an edit that was made before the result arrived throws the grid away and re-analyses the same key** (`session/tempo.rs:203-207`, `history.rs:62`).
   - The result is installed in the live project and the gesture snapshot only. The undo snapshots taken while the job ran, or before the first analysis ever landed, have no grid, even when their key is the same.
   - Probe P1: analyse, Mute, land, Undo → grid `None`, and `AnalyseTempo` starts a new job for the identical key.
   - This is very common: open a project without `tempo.json`, the ≈30 s analysis runs, the user edits meanwhile, then undoes. The grid and snapping vanish for 2 s plus the analysis time, then the identical grid comes back.
   - This weakens T12: undoing an unrelated edit undoes the analysis. It is also not what the amended §2 text promises ("undo snapshots carry the grid").
   - Fix, cheapest first:
     - (a) In `undo`/`redo`, carry the live grid into the target when `target.analysis_key == live.beat_grid.key` and the target's grid is missing or has another key.
     - (b) Or patch every undo/redo snapshot whose key matches. Watch the memory: up to 200 copies of a 3-hour beat list, so `Arc` the beats.
   - Add the P1 scenario as a test.
2. **A stem that will never be prepared blocks the tempo for the whole session, silently** (`session/tempo.rs:77`).
   - "Waiting" is measured as "included, no audio, not in `unavailable`". `unavailable` is only filled on a prepare failure, so two cases wait forever:
     - (i) a prepare job that was **cancelled** (the `Cancelled` arm at `import.rs:283` neither inserts nor reports `StemUnavailable`). Probe P4: after the cancel, `AnalyseTempo` returns `[]` indefinitely.
     - (ii) a stem with `audio_file: None` and no `prepared` (a hand-edited or damaged `project.json`, which counts as untrusted input). `prepare_missing_stems` skips it, so it is never marked.
   - Spec §7: an unavailable stem is analysed around; "no analysis yet" is only for a stem "still being prepared".
   - Fix: count a stem as waiting only while a `PREPARE_STEM` job for it is in flight (`in_flight` already holds the stem), or insert into `unavailable` in both cases.
3. **A user cancel of the tempo job reports no `TempoFailed`** (`import.rs:283-287`, `session/tempo.rs:156`).
   - Spec §7: "The analysis fails (read error, **cancelled**) → `TempoFailed`; the old grid stays."
   - Probe P2: `CancelJob` + `Cancelled` → `[JobCancelled]` only, so the status line stays on "Analysing tempo…".
   - The pump then restarts the job at the next input change, which undoes the user's cancel.
   - Fix: in `tempo_job_ended`, when `tempo_job == Some(id)` the cancel was not one of our replacements (`cancel_tempo_job` already took the job). Emit `TempoFailed { reason: "cancelled" }` and set `tempo_failed = Some(key)`.
4. **`tempo_failed` cannot be retried, even after the user leaves the key and comes back** (`session/tempo.rs:102,108`).
   - It is cleared only when a *new job starts*, so returning to the failed key through a key that matches the grid, or through key `None`, keeps it blocked.
   - Probe P3: factor −1 fails → 0 (grid matches, nothing starts) → −1 again: `[]`, with no event. Excluding every stem and including them again: also `[]`.
   - A transient failure (full disk, file locked) leaves a ÷2 click doing nothing silently until reopen. Neither the spec nor the plan defines a retry.
   - The anti-loop is not needed against the pump: Task 14 is debounced on input events, and `TempoFailed` is not a trigger.
   - Proposal, in order of preference:
     - (a) Clear `tempo_failed` whenever `AnalyseTempo` sees a key ≠ `tempo_failed`, including the `None` and grid-matching early returns. A failed key then stays blocked only while nothing changes, and any user action that goes back to it retries.
     - (b) And/or have the UI offer "Retry", through a `Command::AnalyseTempo { force: bool }` or by clearing `tempo_failed` on any `TempoSettingsChanged`. Add one line to spec §7 ("a failed key is retried when the inputs change or the user retries").
   - M12 surviving shows this behaviour is untested either way.
5. **Seven lifecycle mutants survive; the edge branches of the state machine are untested.**
   - M15: if the `Cancelled` arm does not end the job, a cancelled job leaves `tempo_job = (id, key)`, and every later `AnalyseTempo` for that key returns early forever. That bug would ship green.
   - M13, M14: the id guards in `tempo_job_failed` and `tempo_job_ended`. Nothing tests a late fail or cancel of a *replaced* job while a newer one runs.
   - M18: the `None` branch must cancel the running job. Nothing tests excluding every stem while a job runs.
   - M19: a `BeatGrid::new` error must block the key. Nothing tests a non-finite estimate or beats that are not increasing.
   - M6: the gesture snapshot must be patched only when its key matches.
   - M12: covered by #4.
   - Add one test each: user cancel → no stuck job (#3); replaced job fails or is cancelled late → current job unaffected and silent; exclude all while running → cancelled; analyzer returns an invalid result → `TempoFailed` and not retried; gesture with a key change plus a result → snapshot untouched.

### Minor

6. **`LoadGraph` bumps the epoch without `forget_tempo_state`** (`session/mix.rs:43`). The doc at `tempo.rs:145-146` says "called with every epoch bump", which is false.
   - The stale `unavailable` ids can collide with the new project's ids 1..n, and a stale `tempo_failed`/`tempo_job` key carries over.
   - The project after `LoadGraph` has no folder, so `AnalyseTempo` returns `Err` from `repository.cache_dir()?` (`tempo.rs:106`) on every pump trigger, and the pump logs a warning each time.
   - Fix: call `forget_tempo_state` there, and return `Ok(vec![])` when there is no folder.
7. **The `None` branch clears the grid in the live project only** (`tempo.rs:86`). It is not patched into the gesture snapshot, so if it lands during a gesture that changed nothing, that gesture becomes a step whose undo brings back a stale grid. Use `patch_gesture` there too.
8. **A running tempo job is not cancelled on close or open** (`tempo.rs:148`). The result is dropped correctly, but a 30 s analysis of the closed project keeps a worker busy next to the new project's job. Call `cancel_tempo_job()` before forgetting.
9. **Progress and cancellation are not tested at all** (M10 survives).
   - `FakeJobRunner::run_next` throws progress away (`fakes.rs:1409`, `|_| {}`) and never raises the token.
   - `FakeTempoAnalyzer` ignores `_cancel`.
   - Wiring `ctx.cancel()` and `ctx.report` into the closure is therefore unverified. A unit test could run the `JobSpec` closure with a recording `JobContext`.
10. **`unavailable.remove` on `StemPrepared`** (`import.rs:382`) can never take effect within an epoch today, because nothing re-prepares a failed stem. M8c survives; it is harmless, but the comment should say it is for a future re-link or retry.
11. **The doc at `tempo.rs:63` is wrong.** "The pump may ask on every tick" is not true: Task 14 sends `AnalyseTempo` once, 2 s after the inputs last changed. Rewrite the reason for `tempo_failed` to match #4.
12. **Tests**
    - `without_a_project_an_analyzer_or_a_runner_nothing_happens` (`tempo.rs:622`) does not cover the "project + analyzer, no runner" case its name claims.
    - Style differs from the `session/*.rs` tests: inline paths `crate::job_ports::JobId` (`:584`) and `infamous_domain::PreparedStem`/`CacheKey`/`Channels` (`:874`) instead of `use` items.
    - The spec §2 amendment should add one clause about #1, or be made true by fixing #1.

## Mutants (19 run, 12 killed, 7 survivors that matter)

| # | Mutant | Result |
|---|---|---|
| M1 | `patch_gesture` no-op | killed (both gesture tests) |
| M2 | key compare in `finish_tempo` removed | killed |
| M3 | older job not cancelled | killed |
| M4 / M4b | close forgets nothing / `forget_tempo_state` empty | killed |
| M5 | failed-key anti-loop removed | killed |
| **M6** | gesture snapshot patched without key check | **survived** |
| M7 | grid not installed live (dirty) | killed |
| M8 / M8b | unavailable not excluded from wait / not inserted on Failed | killed |
| M8c | not removed on StemPrepared | survived (cannot take effect today, #10) |
| M9 / M9b | skip when grid key equal / job key equal removed | killed |
| M10 | progress ignored | survived (#9) |
| M11 | idle flag ignored | killed |
| **M12** | `tempo_failed` not cleared on new start | **survived** |
| **M13** | `tempo_job_failed` ignores id | **survived** |
| **M14** | `tempo_job_ended` ignores id | **survived** |
| **M15** | Cancelled arm does not end the tempo job | **survived** (real lock-up bug, #5) |
| M16 | `included` counts ready only | killed |
| M17 | `None` branch keeps the grid | killed |
| **M18** | `None` branch does not cancel the job | **survived** |
| **M19** | `BeatGrid` error does not block the key | **survived** |

## Probes (scratch tests, all observed)

- P1: Mute, then the result, then Undo → grid gone and a re-analysis of the same key starts. Redo and a second Undo keep the grid, so it converges with no loop.
- P2: user cancel → `[JobCancelled]` only, and the pump would restart the job.
- P3: going back to the failed key → `[]`; excluding every stem and including them again → `[]`.
- P4: cancelled prepare → `AnalyseTempo` returns `[]` forever.
- P5: A (cancel ignored) lands after the change → dropped; B installs.
