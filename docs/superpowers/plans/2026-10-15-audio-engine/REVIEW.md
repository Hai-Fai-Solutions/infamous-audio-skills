# Audio Engine Plan Review — 2026-10-15

Cross-review of `docs/superpowers/specs/2026-10-15-audio-engine-design.md`
against `docs/superpowers/plans/2026-10-15-audio-engine/` (tasks 0–11).
Context: the whole app is being rewritten to Rust as a desktop app; the engine
lands in sub-project 1 (M1).

## Status after decomposition (2026-10-15)

The plan has been split from the monolithic document + `phase-0`…`phase-6` into a
flat, small-context-friendly set: `README.md` (index), `shared-constraints.md`
(global constraints, review focus, file structure) and one self-contained file per
task, `task-00`…`task-11`. Each task file carries its own Files/Interfaces and the
full test-first steps, so a worker reads exactly two files per task. The former
phase-4 mini-monolith (Tasks 7–9, 3 230 lines) is dissolved into `task-07`,
`task-08` and `task-09`.

All spec↔plan mismatches and plan defects flagged below have been settled; the
decisions are recorded in the spec and the task files.

## Decisions taken (was High/Medium severity)

1. **Export behaviour — settled.** Spec E9/§4 amended: export uses one static gain
   (`finalize_gain`), no running limiter, matching v0.11.0 `finalize_mix_bus` and
   the golden export tests. Task 11 implements it.
2. **Position telemetry — settled.** Spec §5 amended: `EngineHealth.position` reports
   the *heard* position = transport − (core latency + device buffer), clamped at 0.
   Task 10 implements it and the `engine_ports.rs` doc comment is fixed.
3. **Stems added while playing — settled.** `Voice::new` gains a `fade_in: bool`
   parameter; a stem added while playing gets a 5 ms initial gain ramp. Test-first:
   Task 9 `an_added_stem_fades_in_without_a_click` (non-constant signal).
4. **Missing metrics / profiling — settled as follow-ups.** `audio.callback.duration`
   histogram and `tracing-tracy` (profiling feature) are not part of this plan; they
   are listed as explicit follow-ups in `shared-constraints.md`.
5. **Fade shape policy — settled.** Spec E8 amended: `Linear` for chain swaps
   (correlated), `EqualPower` for source swaps (unrelated).
6. **Max block / default block — settled.** Live `MAX_BLOCK` raised to 4096 (was 512)
   in `live.rs` and `engine.rs`, matching the spec and the offline renderer. Task 08,
   Task 10.
7. **Task ordering — settled.** Spec "Order of work" updated: application layer is
   Task 5 (ports before adapters).
8. **"One boxed schedule" — settled.** Spec §3 amended: per-stem/per-graph messages
   applied at a block boundary (preserving effect state), replaced objects retired
   via the retire queue.
9. **Rubato preset — settled.** Spec §4 amended: `SincFixedIn` (high-quality sinc).
   Applied in Task 6 (`resample.rs`) and Task 10 (`output_resampler.rs`).
10. **Reader-underrun rate limiting — settled.** Spec §5 ("one rate-limited warning per
    second") now implemented in `NativeEngine::poll` via `rate_limited_warn`. Task 10.
11. **Stem-count constant — settled.** `MAX_STEMS = 64` is the domain constant; the
    stress bench uses 24 (the spec's success criterion). Reconciled in the spec.

## Plan defects fixed during decomposition

12. **Device config overwritten on recovery — fixed.** `NativeEngine::poll` recovers
    into a temporary flag and restores `config.device`; the user's configured device
    name is no longer lost. Task 10.
13. **Seek test generosity — fixed.** `seek_lands_on_the_requested_frame` tolerance
    tightened from 20 000 to 4 096 frames (one block). Task 08.
14. **`assert_no_alloc` — verified correct.** `AllocDisabler` delegates to the system
    allocator outside `assert_no_alloc!` blocks, so the global-allocator wiring in
    `testing.rs` is sound. No change.
15. **Golden export tolerance — kept at `3e-3`.** The plan reports a loudness
    disagreement instead of widening. Task 11.
16. **`Db::from_linear(0.0) == Db(-120.0)` — documented.** Spec §2 now states the
    contract (required for the loudness fallback).
17. **Overview spec newtypes — fixed.** `SampleCount`/`Bpm` → `FrameCount`/`SampleRate`
    to match `crates/units`.
18. **Commitizen `version_provider` — fixed.** Spec Task 0 now says `"scm"` (matches
    the plan).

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
- Cache design: temp-then-rename, positioned `pread`, damaged-header treated as absent
  (rebuilt), foreign files rejected; `truncated_cache_file_is_an_error_or_short_read`
  covers the corruption path.
- Device backend is fully testable without a sound card (`FakeBackend`), including rate
  fallback, device loss and recovery.

## Remaining follow-ups (explicit, not in this plan)

- `audio.callback.duration` histogram in `OtelMetrics` (overview §3.3/§5).
- `tracing-tracy` behind a `profiling` cargo feature (overview §3.3/§9).
- Generating the golden fixtures (Task 0) before any engine code lands, so the first
  golden-test failure report is meaningful.

— end —
