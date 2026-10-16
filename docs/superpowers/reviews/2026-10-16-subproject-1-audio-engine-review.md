# Sub-project 1 (audio engine) — implementation review

**Sub-project:** 1 — audio engine
**Spec:** `docs/superpowers/specs/2026-10-15-audio-engine-design.md`
**Plan:** `docs/superpowers/plans/2026-10-15-audio-engine/` (`shared-constraints.md`, `task-*.md`)
**Reviewed:** branch `design/rust-rewrite` at `0bcac0d`, 2026-10-16
**Method:** two passes of `/code-review` (low, then high) against the spec and plan.

## Verdict

The implementation follows the design closely and the automated gates are green. The review found
**10 defects**, none of which any existing test catches, plus 5 lower-severity items. Four are
user-audible or lose data (R1, R4, R5, R6); the rest are latent or edge cases.

## What was verified clean

- Full workspace tests pass, clippy is clean, `cargo xtask arch-check` is ok.
- Every test name listed in the task files exists in the repo.
- E4, E8, E9 and E11 were traced and no defects found. No allocation or lock is reachable from
  `LiveCore::process`; the retire queue leaks rather than frees when full. Pan law, balance,
  crossfade shapes and `finalize_gain` match the spec.
- Coverage: all of `crates/adapters/engine`, `audio-files`, `application`, `dsp`, `domain`,
  `units`, `apps/cli` and the stress bench. `live_changes_tests.rs` was not read in full.

Line numbers below come from the reviewer and may have drifted; re-find the symbol before editing.

## Findings

| ID | Severity | Where | Spec link | Summary |
|----|----------|-------|-----------|---------|
| R1 | High | `engine/src/live.rs:298` | E8 | `LiveCore.length` never updated after load/edit |
| R2 | High | `engine/src/voice.rs:298` | E8 | `in_channels` stale after a source swap |
| R3 | High | `audio-files/src/decode.rs:100` | Task 6 | `ResetRequired` treated as end of file; truncated cache |
| R4 | High | `engine/src/live.rs:249` | E8, E13 | `SetLoop` implemented as a seek; loses seek, rewinds, resets effects |
| R5 | High | `engine/src/live.rs:211` | E8 | `Play` dropped during a pending pause fade |
| R6 | Medium | `engine/src/live.rs:335` | E8 | Stem removal only completes while running |
| R7 | Medium | `engine/src/voice.rs:141`, `core.rs:24` | E8 | Second chain swap within 5 ms clicks |
| R8 | Medium | `engine/src/prefetch.rs:90`, `input.rs:624` | Task 6/11 | Read errors swallowed as EOF or silence |
| R9 | Low | `engine/src/live.rs:379` | Task 9 | Spurious underruns when a stem ends mid-block |
| R10 | Medium | `engine/src/engine.rs:503` | E3 | Resume position/loop not rescaled on project-rate change |
| R11 | Low | several | — | Efficiency and logging items (see below) |

### R1 — project length is never updated
`LiveCore.length` is set in `LiveCore::new` only. `AddStem`, `RemoveStem` and `ReplaceSource` change
stems but not the length that Play, Seek, `advance` and the end-of-project stop use.
*Failure:* load an empty graph, then a graph with stems: length stays 0, so `Play` is ignored and
`Seek` clamps to 0. With a short first project, playback stops at the old length and cuts off the
longer stem. Removing the longest stem leaves a silent tail.

### R2 — stale channel count after a source swap (found in the low pass)
`in_channels` is cached in `Voice::new`; neither `replace_source_now` nor the swap-finish branch of
`process_block` refreshes it, and the incoming input's channel count is never checked.
*Failure:* a swapped-in input with a different channel count is read with the old stride, so L/R
interleave wrongly and a mono source under a stereo voice plays at the wrong pitch. The crossfade
branch has the same flaw (`interleaved_b` is indexed with the old count). `NativeEngine::apply_diff`
avoids it today by using remove + add, so it is latent on that path only.

### R3 — decoder reset is treated as end of file (found in the low pass)
`SymphoniaError::ResetRequired` returns `Ok(false)`, which the caller treats as end of stream.
*Failure:* a chained Ogg/Vorbis file resets after its first logical stream. `PrepareSource` commits
a truncated cache entry and reports success, and every later import is a cache hit on truncated audio.

### R4 — `SetLoop` is a seek
`SetLoop` is implemented as `apply(Seek(self.position))`.
*Failure:* (1) a `Seek` and a `SetLoop` in the same batch, or within the 5 ms fade: the user's seek
target is overwritten. (2) Editing the loop while playing: the seek target is the position at message
time, but the transport advances ~240 frames during the fade-out, so about 5 ms repeats, with an
audible dip. `restart_voices` calls `chain.reset()`, cutting reverb tails. This conflicts with E13
(effect state continues across a loop wrap) and with the no-interruption goal of E8.

### R5 — `Play` dropped during a pending pause
`Message::Play` is honoured only from `Phase::Paused`.
*Failure:* Pause, Seek(0), Play in one callback or within the fade: Pause sets `FadeOut(Pause)`,
Seek turns it into `FadeOut(SeekPaused(0))`, Play sees a non-paused phase and is ignored. The
transport ends in `Paused` with no error to the caller.

### R6 — stem removal depends on the transport phase
Removal completes only in the `Running`/`FadeOut` branch of `process_chunk`.
*Failure:* while paused, loading a graph without a soloed stem leaves that stem's `solo=true` in
`mixes`, so `apply_mixes` mutes every remaining stem on resume until the doomed voice has faded.
Removed voices also hold voice capacity, and a re-added stem with the same id coexists with the old voice.

### R7 — second chain swap within 5 ms clicks
`Voice::replace_chain` and `MasterRuntime::replace_chain` retire the in-flight `ChainFade` immediately
and start a new fade from the current chain.
*Failure:* dragging a parameter that rebuilds the chain drops a half-faded chain, so output jumps.
This breaks the E8 "no clicks on live structural changes" requirement.

### R8 — read errors swallowed
`prefetch.rs` uses `.unwrap_or(0)` on reads; `DirectInput::pull` has the same pattern.
*Failure:* a truncated or replaced cache file makes `read` fail, which becomes end of stream (or
silence in a loop). Live: the stem goes permanently silent with no underrun or error. Offline: the
WAV gets a hole and the render reports success.

### R9 — spurious underruns
The test `last_delivered < frames && self.position < voice.length` also fires when a stem ends partway
through a block (`self.position` is the block start).
*Failure:* every stem shorter than the project counts one underrun per play-through, which feeds
`EngineHealth.underruns`, `audio.underruns`, `UnderrunsIncreased` events and buffer-size advice.

### R10 — project-rate change resumes at the wrong position
`engine.rs` resumes with `(u64, bool, Option<(u64, u64)>)` in the old rate's frames.
*Failure:* playing at 44.1 kHz, frame 441 000 (10 s), then loading a 48 kHz project resumes at
9.19 s with the loop region on the wrong span. The spec says a rate change resumes at the same position.

### R11 — lower-severity items
- `apply_diff`, `pdc_of` and `build_voices` each rebuild every stem chain just to compute latency.
- `decode.rs` allocates a new `SampleBuffer` per packet.
- `poll` logs `tracing::error!` for leaked retired objects on every call, with no rate limit.
- The cpal backend tries only six candidate rates, so 32 kHz and 22.05 kHz projects always resample.
- A `ChainRuntime` rebuilt only because its PDC changed also resets effect state.

## Fix tasks

> **For agentic workers:** use superpowers:subagent-driven-development. Steps use checkbox syntax.
> Follow `docs/superpowers/plans/2026-10-15-audio-engine/shared-constraints.md`. Each task is test
> first: write the failing test, watch it fail, fix, watch it pass, run `mise run rs-check`, commit.
> Tasks are ordered so later ones can build on earlier ones; R-tasks touching `live.rs` share state
> and must not run in parallel.

Test names are suggestions; keep them in the style of the neighbouring test modules
(`crates/adapters/engine/src/live.rs` tests, `crates/adapters/engine/tests/`).

### Task F1: Keep the project length in sync (R1)
**Files:** modify `crates/adapters/engine/src/live.rs`, `engine.rs` (message definitions); test in the live tests.
- [ ] Add a failing test `loading_a_longer_graph_after_an_empty_one_allows_play`, plus
  `removing_the_longest_stem_shortens_the_project`.
- [ ] Add a `SetLength(u64)` message (or derive length from the voices after each apply). Prefer
  deriving it, so it cannot drift: recompute from the voices at the end of every add/remove/replace.
- [ ] Clamp `position` if the new length is shorter; keep loop bounds valid.
- [ ] Verify, check, commit `fix(engine): keep the project length in sync with the stems`.

### Task F2: Channel-count safety for source swaps (R2)
**Files:** modify `voice.rs`, `engine.rs`; tests in the voice tests.
- [ ] Failing tests: swapping mono for stereo input keeps correct output for both the immediate
  replace and the crossfaded swap.
- [ ] Refresh `in_channels` (and size the interleave buffers) whenever the input changes, in both the
  immediate and the swap-finish path; the crossfade branch must index each input with its own count.
- [ ] If a layout change is not supported by design, instead reject it in `ReplaceSource` with a typed
  error and test that. Decide against the spec (E5/E6 on mono/stereo stems) and record it.
- [ ] Commit `fix(engine): handle channel-count changes when swapping a stem source`.

### Task F3: Decoder reset is an error or a re-created decoder (R3)
**Files:** modify `crates/adapters/audio-files/src/decode.rs`; test in `tests/`.
- [ ] Failing test with a chained-stream fixture (or a unit test with an injected `ResetRequired`):
  the result is not a silent truncation.
- [ ] Either recreate the decoder from the new track list and continue, or return a typed
  `DecodeError::ResetRequired` that `PrepareSource` reports. Never cache a truncated file.
- [ ] Commit `fix(audio-files): do not treat a decoder reset as end of stream`.

### Task F4: `SetLoop` re-points readers instead of seeking (R4)
**Files:** modify `live.rs`, `prefetch.rs` as needed; tests in the live tests.
- [ ] Failing tests: `set_loop_does_not_discard_a_pending_seek`,
  `set_loop_while_playing_keeps_position_continuous`, `set_loop_keeps_effect_tails`.
- [ ] Change the loop region and re-aim the prefetch readers without a transport seek, fade or
  `chain.reset()`. If the current position falls outside the new region, wrap using the E13 rules.
- [ ] Commit `fix(engine): apply loop changes without seeking or resetting effects`.

### Task F5: Transport commands during a pending fade (R5)
**Files:** modify `live.rs`; tests in the live tests.
- [ ] Failing tests: `pause_seek_play_in_one_batch_ends_playing_at_the_seek_target`,
  `play_during_a_pause_fade_resumes`, plus the toggle case.
- [ ] Make Play, Pause and Seek combine into the pending `After` state (a small table of
  state x message -> state), and test every cell.
- [ ] Commit `fix(engine): honour play and pause arriving during a transport fade`.

### Task F6: Complete stem removal in every phase (R6)
**Files:** modify `live.rs`, `voice.rs`; tests in the live tests.
- [ ] Failing tests: `removing_a_soloed_stem_while_paused_unmutes_the_rest`,
  `removed_stems_release_voice_capacity_while_paused`, `re_adding_a_removed_id_replaces_the_old_voice`.
- [ ] Drop removed voices' mix state (solo/mute) immediately; finish the fade-out and the free in
  `Paused` and `Syncing` too (silent fade or immediate drop, since nothing is audible).
- [ ] Commit `fix(engine): finish stem removal regardless of transport phase`.

### Task F7: Never cut an in-flight chain fade (R7)
**Files:** modify `voice.rs`, `core.rs`; tests in the voice tests.
- [ ] Failing test: two `replace_chain` calls 1 ms apart produce output with no step larger than the
  signal's own slope (assert a maximum sample-to-sample jump).
- [ ] Start the new fade from the current blended state (fade out `old` blend -> new), or queue the
  second replacement until the first fade ends. Retire superseded chains only after their gain is zero.
  Apply to both the voice and the master runtime.
- [ ] Commit `fix(engine): crossfade overlapping chain replacements without clicks`.

### Task F8: Surface read errors (R8)
**Files:** modify `prefetch.rs`, `input.rs`, engine health reporting; tests in the engine tests.
- [ ] Failing tests: a reader returning `Err` mid-stream (a) raises a counter/event in the live
  engine and (b) makes an offline render return `Err`, not a WAV with a hole.
- [ ] Offline: propagate the `PortError`. Live: count it (`read_errors`), keep the stem silent, emit
  a health event and a rate-limited warning. Never convert an error to EOF.
- [ ] Commit `fix(engine): report source read errors instead of treating them as end of stream`.

### Task F9: Underrun accounting (R9)
**Files:** modify `live.rs`; tests in the live tests.
- [ ] Failing test: a stem that ends mid-block yields zero underruns; a genuinely starved reader
  yields one.
- [ ] Compare against the frames the stem should supply in this block
  (`min(frames, length - position)`), not just `position < length`.
- [ ] Commit `fix(engine): do not count a stem ending mid-block as an underrun`.

### Task F10: Rescale resume state on project-rate change (R10)
**Files:** modify `engine.rs`; tests in the engine tests.
- [ ] Failing tests: reload at 48 kHz while at 10 s at 44.1 kHz resumes at 10 s; the loop bounds
  keep the same time span.
- [ ] Convert position and loop bounds through seconds (or `units` helpers) when the rate differs.
- [ ] Commit `fix(engine): resume at the same time position when the project rate changes`.

### Task F11: Lower-severity cleanups (R11)
One commit per item, each with a test where behaviour changes.
- [ ] Compute PDC without rebuilding every chain (cache per stem, or ask the chain description).
- [ ] Reuse the `SampleBuffer` in `decode.rs` across packets.
- [ ] Rate-limit the "leaked retired object" error in `poll` (log on change, or once per N seconds).
- [ ] Offer every rate the device supports in the cpal backend, not just six candidates.
- [ ] Keep effect state when a `ChainRuntime` is rebuilt only for a PDC change.

### Task F12: Close the test gaps
- [ ] Read `live_changes_tests.rs` in full (the reviewer skipped it) and check it against Task 9.
- [ ] For each of R1–R10, confirm a regression test exists and fails without its fix.
- [ ] Run `mise run rs-check` and `cargo xtask arch-check`; update `ARCHITECTURE.md` only if a layer
  boundary changed.

## Suggested order

F1, F5, F6 (transport state, same file) -> F4 -> F2 -> F7 -> F10 -> F3 -> F8 -> F9 -> F11 -> F12.
