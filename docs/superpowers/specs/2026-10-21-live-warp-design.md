# Live Warp and Speed — speed, steady tempo, transpose, warped export (sub-project 6b)

**Date:** 2026-10-21 · **Branch:** `design/tempo-warp` (from `design/rust-rewrite`) · **Status:** approved in sections 2026-10-21; plan written
**Depends on:** sub-project 6a (tempo analysis, `plans/2026-10-21-tempo-analysis/`, **must be merged before
this plan starts**), and through it sub-projects 1–5
**Plan:** [`plans/2026-10-21-live-warp/`](../plans/2026-10-21-live-warp/README.md)
**Sibling:** [`2026-10-21-tempo-analysis-design.md`](2026-10-21-tempo-analysis-design.md) (6a)

## Goal

Milestone M2 "Edit it", completed: hear the band slower or faster without changing the pitch, at one
steady tempo along the tempo map, or transposed — live, while editing — and export what is heard as
practice tracks, with a check that a steady export really is steady.

## Scope

In: per-project listening settings (speed 50–150 %, steady tempo with a target BPM, transpose
±12 semitones, beat-curve smoothing method and strength, stretcher kind); a new pure crate
`beat-smoothing` with seven methods; a piecewise warp map shared by all stems; warp planning; a
stretcher port with Signalsmith Stretch (default) and Bungee adapters; the engine's warp stage with
latency compensation, source-time transport, smooth parameter changes and a bypass at neutral
settings; "as heard" / "original" exports with a file suffix; automatic verify of steady exports;
the transport controls and a Warp panel; `project.json` format 4.

Out: Rubber Band; per-stem warp settings; formant control; hand-dragged warp markers; recording;
`timestretch` (fallback only if the C++ build fails).

## Decisions

| # | Decision | Rationale |
|---|---|---|
| L1 | **Controls: speed (pitch kept), steady tempo, transpose** | Chosen by the user (option C) |
| L2 | **They are listening settings**: remembered per project, never undo steps, never make the project dirty | Chosen by the user; a way of hearing the song, not a change to it (like the zoom) |
| L3 | **Steady tempo starts at the rounded median BPM**; another target can be set; a warning beyond ±5 % | Chosen by the user; the old skill's advice: a far target costs audible quality |
| L4 | **The smoothing method is per project, seven methods** — Spline (FITPACK via `splinefit`, default, the v0.11.0 curve), Whittaker–Eilers, LOWESS (`lowess` crate), Savitzky–Golay, Kalman/RTS, Moving line, Every beat — with **one shared jitter tolerance** σ (5–30 ms, default 12) that sets each method's single knob | Chosen by the user after the research (knowledge base `rust-audio/beat-curve-smoothing`); csaps dropped (same model as the FITPACK spline, heavier) |
| L5 | **Anchors every 4 beats** on the smoothed curve | v0.11.0: removes drift, keeps the feel inside the bar |
| L6 | **Stretcher: Signalsmith Stretch by default, Bungee selectable per project** | Chosen by the user; both MIT/MPL-2.0 (allowed unmodified, overview D11); `timestretch` only keeps pitch within ±20 % |
| L7 | **The editor shows the recording's time**; the transport counts source frames; the engine maps through the time map | Chosen by the user (A); nothing in the project moves when the settings change |
| L8 | **One warp map for all stems**; a stereo stem goes through one linked stretcher | Stems and stereo images stay locked (the old skill measured L/R correlation collapse with independent channels) |
| L9 | **Neutral settings bypass the stretcher** | No latency, bit-identical to today |
| L10 | **Exports offer "As heard" or "Original"**; "As heard" is preselected when a setting is active and names it; file suffix `-80pct-124bpm-+2st` | Chosen by the user |
| L11 | **Verify runs automatically after a steady "as heard" export** and adds one line to the result; a warning beyond ±2 BPM names the bar | Chosen by the user; the old `verify` |
| L12 | **A listening spike decides nothing structural but is the plan's first task**: both stretchers rendered at 50 %, 80 %, steady and ±3 st, CPU and latency measured, the user listens | Quality is a matter of ears |

## 1. Pieces

| Crate | New or changed |
|---|---|
| `crates/beat-smoothing` (new, pure, no crate of ours) | `BeatSmoother` trait, `calibrate` (bisection on a method's knob until the RMS residual is σ), seven methods; deps `splinefit`, `lowess` |
| `domain` | `PracticeSettings`, `Speed`, `SteadyTempo`, `Semitones`, `SmoothingMethod`, `JitterTolerance`, `StretcherKind`; **`WarpMap`**, a piecewise rate map shared by all stems (the per-stem `TimeMap` of the engine spec stays the identity until per-stem warp, J1); `Project.practice` |
| `application` | `SetSpeed`, `SetSteadyTempo`, `SetTranspose`, `SetSmoothing`, `SetStretcher` (not undoable, not dirty); `WarpPlan`; the engine port gains `set_warp(WarpMap, pitch, kind)`; export `render` option; verify |
| `adapters/stretch` (new) | `SignalsmithStretcher` (through the safe `ssstretch` wrapper), `BungeeStretcher` (`bungee-rs`); the `Stretcher`/`StretcherFactory` port lives in `application` |
| `adapters/engine` | the warp stage per voice, source-time transport, latency compensation, prefill on seek and loop, crossfade on a kind switch; the offline render with warp |
| `adapters/storage` | format 4 with `practice` |
| `apps/desktop` | transport controls (speed, steady, transpose), the Warp panel (method, strength, stretcher), the export dialog option, verify line, playhead mapping |

Layering: `beat-smoothing` depends on nothing of ours (like `units`); `application` and `mir` may use it;
`adapters/stretch` is an adapter (it may not use another adapter — the engine gets the stretcher
through a factory trait defined in `application`).

## 2. Domain

```rust
pub struct Speed(f64);            // 0.50..=1.50, default 1.0
pub struct SteadyTempo { pub target_bpm: f64 }   // 40..=240
pub struct Semitones(i8);         // −12..=12, default 0
pub enum SmoothingMethod { Spline, WhittakerEilers, Lowess, SavitzkyGolay, Kalman, MovingLine, EveryBeat }
pub struct JitterTolerance(u8);   // 5..=30 ms, default 12
pub enum StretcherKind { Signalsmith, Bungee }

pub struct PracticeSettings {
    pub speed: Speed,
    pub steady: Option<SteadyTempo>,
    pub transpose: Semitones,
    pub smoothing: SmoothingMethod,
    pub jitter: JitterTolerance,
    pub stretcher: StretcherKind,
}

pub struct WarpMap { segments: Vec<(FrameCount, f64)> }   // (source start, source frames per output frame)
```

- `PracticeSettings::is_neutral()`: speed 1, steady off, transpose 0 (method and kind do not matter).
- `WarpMap`: at least one segment; starts strictly increasing, the first at 0; rates finite in
  0.25…4.0. `rate_at(source)`, `output_len(from, to)` (∫ 1/rate), `source_after(from, output_frames)`.
  `WarpMap::identity()` = `[(0, 1.0)]`. The per-stem `TimeMap` of the engine spec (E7) is not changed:
  it stays the identity, reserved for per-stem warp (J1).
- `pitch_ratio(Semitones) = 2^(st/12)`.

## 3. Warp planning (`application::WarpPlan`, pure)

1. Steady off: one segment, rate = speed.
2. Steady on with a grid of ≥ 8 beats: smoothed beats = `beat-smoothing` with the method and σ;
   anchors `a[k]` every 4 beats from the first; between anchors the rate is
   `(a[k+1] − a[k]) / (4 · 60 · fs / (T · speed))`; before the first and after the last anchor the
   nearest rate continues; every rate clamped to 0.25…4 (a clamp is reported).
3. Steady on without a usable grid: as steady off, plus `PlanNote::NeedsTempo`.
4. `far_from_median` when `|T − median| / median > 0.05`.

Re-planned on the main thread whenever a listening setting or the grid changes (microseconds for
hundreds of anchors); handed to the engine like a graph update (built off the audio thread, swapped
lock-free, the old one retired outside the callback).

## 4. Smoothing methods (`crates/beat-smoothing`)

The input is beat times over beat index (frames as `f64`) plus optional per-beat weights (suspect
intervals' beats weighted 0.1 where a method supports weights). Every method has one knob tuned by
`calibrate` so that the RMS residual is σ, except where noted.

| Method | Implementation | Knob |
|---|---|---|
| Spline | `splinefit::CubicSplineFit::smoothing_spline(rms)` | RMS = σ directly (FITPACK `s = n·σ²`, the v0.11.0 rule) |
| Whittaker–Eilers | own, order 2, pentadiagonal solve, weights | λ |
| LOWESS | `lowess` crate, 2 robustness iterations | span |
| Savitzky–Golay | own, quadratic, SciPy `mode="interp"` edges | odd window length |
| Kalman/RTS | own, state (time, period), constant-tempo model, 3σ gating | measurement noise σ² directly; process noise 0.5 % of the period per beat |
| Moving line | own, least-squares line over the neighbours | window length |
| Every beat | identity | – |

The spline is checked against `smooth_beats()` captured from v0.11.0 (an extra output of 6a's
capture script); all methods share a synthetic test suite (drift, jitter, slips).

## 5. Stretchers and the warp stage

```rust
pub trait Stretcher: Send {           // one per voice, created off the audio thread
    fn latency(&self) -> (usize /*input*/, usize /*output*/);
    fn reset(&mut self);
    fn prefill(&mut self, input: &[f32]);                        // before playback from a position
    fn process(&mut self, input: &[f32], output: &mut [f32], rate: f64, pitch: f64); // interleaved, no allocation
}
pub trait StretcherFactory: Send + Sync {
    fn create(&self, kind: StretcherKind, channels: Channels, rate: SampleRate, block: usize, quality: Quality) -> Result<Box<dyn Stretcher>, PortError>;
}
```

- **Per block:** the core reads the rate at the current source position (binary search in a
  preallocated array), glides toward it (≈50 ms), and decides the source frames of the block once
  (`floor(carry + N × rate)`); every voice's stretcher turns exactly those into N output frames; the
  transport advances by them. A segment start inside a block is reached through the glide rather
  than by splitting the block (a deliberate simplification; the glide is far shorter than a beat).
- **Alignment:** every voice uses the same map and the same transport source position; a stereo
  stem is one stretcher with linked channels.
- **Latency:** all voices share one kind, so one latency L; the displayed playhead is
  `position − L · rate`; a seek prefills from `position − L_in`. Loops need nothing extra: the
  prefetch stream already wraps the source sample-exactly, so the stretcher hears a loop as
  continuous audio.
- **Neutral:** bypass, no latency.
- **Changes while playing:** speed and pitch glide over ≈50 ms; a new plan takes over at the next
  block; a kind switch recompiles the voices through the existing graph-load path, whose voice fades
  make it click-free.
- **Real time:** `process` must not allocate, lock or log (`assert_no_alloc` in tests); a stretcher
  error makes that block silent and bumps a health counter; the notice is sent through the existing
  telemetry path.
- **Signalsmith:** header-only C++11 (MIT) through the `ssstretch` wrapper, a safe Rust API over
  `cxx`, so the workspace's `unsafe_code = forbid` holds (an own C shim would need an exception — a
  decision for the user, only if the wrapper fails). **Bungee:** `bungee-rs` stream API; MPL-2.0
  unmodified; needs C++17 and CMake at build time.

## 6. Commands, exports, verify

| Command | Effect | Undo / dirty |
|---|---|---|
| `SetSpeed(f64)` | `practice.speed`, re-plan | no / no |
| `SetSteadyTempo(Option<f64>)` | a target (`Some`) or steady off (`None`), re-plan | no / no |
| `SetTranspose(i8)` | `practice.transpose` | no / no |
| `SetSmoothing { method, jitter_ms }` | re-plan | no / no |
| `SetStretcher(StretcherKind)` | rebuild warp stages | no / no |

`SetSteadyTempo(Some(t))` sets the target; `SetSteadyTempo(None)` turns steady off; turning it on
from the UI without a target sends the rounded median. Event: `PracticeChanged { settings, note:
Option<PlanNote>, far_from_median: bool }`. Listening settings are saved with the next save or
autosave, and on close even when they are the only change (they never make the project dirty, so
the close is not blocked by them).

**Exports:** `ExportMix`, `ExportRegion` gain `render: RenderAs::{AsHeard, Original}`. "As heard"
renders offline with the same map, pitch and kind in `Quality::Offline` (larger blocks); region
bounds are source frames; the output length is `output_len` over the region × repetitions; the
suffix lists only the active settings (`-80pct`, `-124bpm`, `+2st` / `-3st`).

**Verify** (steady, as heard): after writing, the job runs `mir::beats::analyse` on the rendered mix
(the first stem of a stems export), compares with the effective tempo (target × speed) and adds `VerifyReport { lowest_bpm, highest_bpm, median_offset_ms,
spread_ms, worst_bar }` to the export result; beyond ±2 BPM a warning names the bar.

## 7. Storage

`project.json` **format 4** adds `"practice": { "speed": 1.0, "steady": null | { "target_bpm": 124.0 },
"transpose": 0, "smoothing": "spline", "jitter_ms": 12, "stretcher": "signalsmith" }`. Formats 1–3
read with the defaults; unknown method or stretcher names read as the default with a warning (a
newer build may add methods); an older build refuses format 4.

## 8. Failure behaviour

| Situation | Behaviour |
|---|---|
| Steady on, no or too small grid | plays unwarped; status "Steady tempo needs a tempo"; the setting is kept |
| The grid changes while steady is on | re-planned; playback continues from the same source position |
| Bungee fails to initialise | Signalsmith for this session; status message; the setting is kept |
| A stretcher error in a block | that block silent; engine health counter; a notice |
| A planned rate outside 0.25–4 | clamped; status note |
| A target far from the median | the warning shows the effective change ("−38 % — artifacts likely") |
| The C++ build of Bungee is unavailable on a platform | the build fails loudly in CI; `timestretch` is the documented fallback, not shipped |

## 9. Testing

| Area | Tests |
|---|---|
| beat-smoothing | every method on synthetic drift + jitter + slips (error to the true curve, slips not bending, calibration hits σ); the spline against the v0.11.0 goldens |
| domain | `WarpMap` rules and integrals both ways; settings ranges; neutrality |
| application | `WarpPlan`: constant tempo → one rate; drifting grid → output beat intervals ≈ target; speed scaling; clamps; notes; commands neither dirty nor in history; export suffixes; verify thresholds |
| stretch | each stretcher on a sine at 50 % and 150 % (frequency measured, pitch kept), +3 st measured, reported latency = measured latency, no allocation in `process` |
| engine | neutral = bit-identical; two stems stay aligned under a varying map (cross-correlation); seek and loop prefill without gaps; a kind switch without clicks |
| spike | listening renders, CPU per stem, the user's verdict recorded |
| desktop | headless walk: grid → steady → plan → export as heard → verify line |

## 10. Follow-ups

| # | Follow-up | Why not now |
|---|---|---|
| J1 | Per-stem warp settings | one map for all stems keeps them locked |
| J2 | Hand-dragged warp markers | needs editing single beats (6a H2) |
| J3 | Formant control for transpose | a later quality option |
| J4 | Rubber Band adapter | only if the spike finds both stretchers lacking; a licence purchase first |
| J5 | `timestretch` adapter | fallback if a platform cannot build the C++ stretchers |
