# Audio Engine Plan Review — 2026-10-15

Cross-review of `docs/superpowers/specs/2026-10-15-audio-engine-design.md`
against `docs/superpowers/plans/2026-10-15-audio-engine/` (phases 0–6).
Context: the whole app is being rewritten to Rust as a desktop app; the engine
lands in sub-project 1 (M1).

## Bottom line

The plan is well-structured, test-first, and aligned with the layer rules. The
decoupled design (compile on the main thread, send messages, swap at block
boundary) is sound and arguably *better* suited to the goal than the spec's "one
boxed schedule" wording implies. Before implementation begins, however, several
spec↔plan mismatches and missing requirements should be settled, because some of
them change observable behaviour.

## High-severity (settle before implementation)

1. **Export behaviour contradicts the spec — real output difference.**
   Spec E9 says "the same true-peak limiter" runs in export; spec §4 says `loudness`
   mode "measures integrated loudness, applies the gain, then the same true-peak
   limiter." The plan's `OfflineEngine` builds the master *without* the limiter
   (`with_limiter = false`) and `RenderMix` enforces the ceiling via one static gain
   (`finalize_gain`). A running limiter and a static gain produce different output
   for any mixture above ceiling. **Either** amend spec E9 / §4 to say export uses a
   single static gain (matching v0.11.0's `finalize_mix_bus`), **or** put the
   limiter back into `OfflineEngine`. Recommend: amend the spec; the golden export
   tests (`apps/cli/tests/export_golden.rs`) already target this behaviour.

2. **Position reported is transport-position, not "heard" position.**
   Spec §5: "Position telemetry reports what is being heard (latency and device
   buffer included)." `Shared.position` and `EngineHealth.position` report
   transport progress. Every UI playhead will be misaligned by the latency (voice PDC
   + master + device buffer). **Decide:** subtract `core.latency()` + device buffer
   in the reported value, or relabel. Applies to `NativeEngine::health()` and
   `report_engine_health`.

3. **Stems added while playing start at full level with no fade-in.**
   `NativeEngine::apply_diff` sends `AddStem` with a fresh `Voice` whose level ramp is
   initialised at full level. For non-constant source signals this is a click at
   block 0. Spec E8 covers "any live change … without clicks." Add a 5 ms initial
   gain ramp, plus an unhappiness-ending test with a non-constant signal.

4. **Missing spec-listed metrics / profiling.**
   - `audio.callback.duration` histogram (overview §3.3 / §5) is absent from
     `OtelMetrics`. The plan records `audio.dsp_load` (gauge) only.
   - `tracing-tracy` behind a `profiling` cargo feature (overview §3.3 / §9 CI) is
     never added anywhere. Add both to the plan.

## Medium-severity (alignment / policy)

5. **Fade shape policy.** Spec E8 says "short equal-power crossfade." Plan: `Linear`
   for chain swaps (correlated signals — both chains process the same source) and
   `EqualPower` for source swaps. Technically defensible (see the `FadeShape` docs).
   Amend the spec to state which shape applies to which swap.

6. **Max block / default block numbers.** Spec: "default block size 256 (a setting);
   maximum 4096; a larger device buffer processed in sub-blocks of at most that
   size." Plan: hard-coded `MAX_BLOCK = 512` in `live.rs`, `engine.rs`, and the core
   tests; no block-size setting in `EngineConfig`. Live path never reaches 4096.
   (Offline renderer uses 4096.) **Decide**: raise the live `MAX_BLOCK` to 4096, or
   amend the spec. Either way, write it down.

7. **Task ordering.** Spec lists application at 9; plan at 5. Plan's order (ports
   before adapters) is sound. Amend §`Order of work` to match the plan.

8. **"One boxed schedule" language.** Spec §3 describes a single `Schedule` swapped
   atomically. Plan sends per-stem/per-graph messages that apply at a block boundary
   (preserving effect state, avoiding resets on unchanged stems — a genuine
   improvement). Amend §3 accordingly; the retire queue stays, but object-by-object.

9. **Rubato preset.** Spec §4: "high-quality sinc". Plan's `RubatoFactory` uses
   `FftFixedIn` (FFT resampler) — lower quality than the spec implies. Either swap to
   `SincFixedIn` or amend the spec; the plan makes this choice silently.

10. **Reader-underrun rate limiting.** Spec §5: "one rate-limited warning per second."
    Plan counts and logs only inside `poll()`, with no smoothing window.

11. **Stem-count constant.** Spec success criterion 1 says "up to 24 stereo stems";
    plan `MAX_STEMS = 64`. The stress bench uses 24. Reconcile.

## Lower-severity / implementation hazards

12. **Device config overwritten on recovery.** `NativeEngine::poll()` sets
    `self.config.device = None` after a lost/recovered device; the user's configured
    device name is lost forever. Recover into a temporary flag instead.

13. **Seek test generosity.** `seek_lands_on_the_requested_frame` tolerates up to
    20 000 frames; spec promises "fast click-free seeks". Impulse-train fixtures would
    pin this. Tighten to (at least) rule out regressions beyond one block.

14. **True-peak / limiter alignment.** `TRUE_PEAK_LATENCY = 10`, `audio delay =
    look + TRUE_PEAK_LATENCY − 1`. With the averaged minimum covering only most-recent
    frames, validate that no sample > ceiling × 1.023 on real (inter-sample heavy)
    input.

15. **External-crate API adaptation.** Highest-risk compile sites (per the plan's
    own guidance): `cpal::supported_output_configs` / `SupportedBufferSize`,
    `symphonia` probe/decoder, `rubato::FftFixedIn::process_into_buffer` + `output_delay`,
    `ebur128` (`add_frames_planar_f32`, `loudness_global`), `rtrb::read_chunk`/`as_slices`.

16. **Golden export tolerance is tight.** `3e-3` in `export_golden.rs`; the gain
    comes from `ebur128` (Rust) vs whatever Python v0.11.0 used for
    `finalize_mix_bus`. If the two loudness measurements differ by even 0.05 LU, the
    applied gain lands ≈1.006× off and the diff can exceed 3e-3 on peaky mixes.
    Use the provided instrumentation (`outcome.integrated_lufs`) before deciding to
    widen.

17. **`Db::from_linear(0.0) == Db(-120.0)`** (FLOOR) — required for the loudness
    fallback path; matches Python. Keep; document the dependency.

18. **Phase 4 is itself a mini-monolith.** 3 230 lines (Tasks 7–9) in one file. Split
    into `engine-core`, `live-transport`, `live-changes` for the same reason the top-level
    plan was split.

## What the plan gets right

- Golden baseline captured *before* Python deletion (Task 0, with `cases.json` and 3 WAVs
  per case: stems / pan-sum / finalised), so golden tests cannot be silently invalidated.
- `assert_no_alloc` wired through one global allocator (`testing.rs`) with a real RT-path
  test.
- Golden invariants: mono-centre pan `(1.0, 1.0)` exactly when compensated; W3C balance
  bit-exact centre pass-through; ramps exact framing.
- Offline renderer drops `core.latency()` frames so rendered audio stays aligned with
  playback delay — this is what makes "bit-identical for any block size" hold.
- Effect state contract (reset on seek; continues across loop wrap; fresh for export)
  matches E13 and is structurally implemented per `Voice::restart`.
- Layer rules respected (`application → dsp` used directly for `finalize_gain` /
  `LoudnessMeter`; no adapter↔adapter edges; `units` introduced per E14); architecture
  test extended.
- `assert_no_alloc` and channel-table tests (mono/stereo/widening/dual-mono) exist.

## Recommended preflight before handing to implementers

1. Apply the spec amendments (items 1, 2, 7, 8, 5, 9) as a committed follow-up PR.
2. Add the missing OTel instruments and `tracing-tracy` (item 4).
3. Commit the `AddStem` level ramp + test (item 3) and confirm the limiter alignment
   on a 3.0 white-noise fixture.
4. Split phase 4 into three files (item 18).
5. Generate `spec-golden/` commit before any code lands, so the first failure report
   is meaningful.

— end —
