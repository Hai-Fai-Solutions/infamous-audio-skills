# Audio Engine Design (sub-project 1)

**Date:** 2026-10-15 · **Branch:** `design/rust-rewrite` · **Status:** draft
**Umbrella spec:** `2026-10-15-rust-architecture-overview-design.md` (sections 1, 3, 4, 5, 8).
This document refines its section 4 for sub-project 1 and amends sections 1, 3 (audio-thread
events, see §3 below) and "Sub-project index".

## Goal

A native real-time audio engine, as a library with automated tests: many stems play through a
per-stem chain into a master, parameters and structure change while playing without clicks, and the
same graph renders offline for export. Sub-project 1 also removes the Python implementation
(Task 0) so the repository is Rust-only from here on.

Success criteria:

1. A project of up to 24 stereo stems plays with per-stem trim, input slots, inserts, fader, pan,
   mute and solo, and a master chain with a safety limiter.
2. Seek, loop, gain, pan and structural changes (source swap, effect add/remove/reorder/bypass) are
   audible at the next block without clicks and without stopping playback.
3. Offline render runs the same voices and master chain as playback (without the safety limiter,
   see E9) and its output is bit-identical for any block size.
4. Real-time rules hold: no allocation, locks, I/O or logging in the audio callback.
5. Pan and finalise behave like v0.11.0 (golden reference files captured from tag `v0.11.0`).
6. No UI and no `play` command: correctness is proven by automated tests, plus an ignored
   real-device smoke test and a stress benchmark.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| E1 | Verification by library and tests only (no `play` command) | Nothing audible before the app shell; correctness through deterministic offline renders, plus an ignored real-device smoke test |
| E2 | CLAP hosting moves to sub-project 2; sub-project 1 has an internal `AudioEffect` trait | Host and first plugin are developed and tested against each other; smaller engine sub-project |
| E3 | Stems → master only; effect chains on every stem and on the master; `output: BusId` exists but only `Master` is valid | Needed for the "Master" preset; group buses can be added later without touching the real-time core |
| E4 | Channels: 1 or 2 through the chain; pan is where mono becomes stereo; mono uses equal-power pan with √2 compensation (default on), stereo uses balance with a bit-exact centre | Same sound as v0.11.0 (`2026-10-06-stem-panning-design.md`) |
| E5 | The engine runs at the project rate; the device is opened at the project rate when it accepts it, otherwise at its preferred rate with one output resampler | Exports are device-independent; device changes only touch the output stage |
| E6 | Source preparation (decode, resample, f32 cache) is part of this sub-project | The engine needs real inputs; cache format, writer and reader are designed together |
| E7 | A warp stage and a `TimeMap` are reserved in the chain; only the identity map is implemented here | Sub-project 6 plugs in the stretcher and tempo maps without reworking reader, prefetch and seek |
| E8 | Live changes take effect at the next block with a short crossfade (about 5–10 ms); parameters ramp over a few milliseconds. Chain swaps use a `Linear` fade (correlated signals — both chains process the same source); source swaps use an `EqualPower` fade (unrelated signals) | No clicks, no zipper noise, playback never stops |
| E9 | The master chain is open for user effects; a true-peak safety limiter follows it, on by default and switchable. Export finalising (`mix_render_mode`) is unchanged from v0.11.0: one static gain, no running limiter (see §4) | Cubase-style master with protection against DAC clipping |
| E10 | Sample-accurate gapless loop and fast click-free seeks are part of the core | Looping changes how prefetch works; adding it later reopens the reader |
| E11 | Stems have a trim before the chain, up to 3 input slots (mic-amp style) and up to 8 insert slots; master chain up to 8 slots | Channel-strip layout; limits are domain constants |
| E12 | Effect channel layout is declared per effect and the compiler widens or duplicates as needed | A stereo imager or reverb fits without special cases |
| E13 | Effect state resets on seek, continues across a loop wrap, starts fresh for an exported range | Predictable behaviour; pre-roll can be added later |
| E14 | New `crates/units` (depends on nothing, usable by every layer) holds `Db`, `Hz`, `FrameCount`, `Seconds` | `domain` and `dsp` may not depend on each other but both need the newtypes |

## Non-goals

CLAP hosting, any UI, the stretcher and tempo maps (sub-project 6), group buses, recording, peaks
for waveform display (sub-project 5), dithering and 16-bit export, automatic load shedding,
persisted undo, Windows.

## Task 0: remove the Python implementation

The repository becomes Rust-only. The old version stays reachable at tag `v0.11.0`.

| What | Action |
|---|---|
| `src/infamous_audio/`, `tests/`, `separator/`, `scripts/*.py`, `pyproject.toml`, `uv.lock`, `mkdocs.yml` | delete |
| CI jobs `check`, `separator`, `e2e`; workflows `separator-release.yml`, Python `release.yml` | delete |
| Python hooks (ruff, mypy) and mise tasks `install`, `test`, `coverage`, `lint`, `format`, `typecheck`, `separator-test`, `check`, `licenses`, `build`, `run`, `ui`, `e2e`, `docs`, `docs-build`, `build-ext`, `build-wasm` | delete |
| `rust/audiofx` | keep, outside the workspace until sub-project 2; its Rust tests run in the Rust CI job |
| Commitizen configuration (lives in `pyproject.toml`) | move to `.cz.toml`, `version_provider = "scm"`, `version_files` as today |
| The three `SKILL.md` files | move to top-level `skills/` with a note that they describe the v0.11.0 commands (updated in sub-project 9) |
| `README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `AGENTS.md` | rewrite for the Rust project |
| `docs/deployment`, `docs/separation*.md` | delete; `docs/superpowers/` stays |
| `samples/` | untouched (git-ignored, local) |

Order and checks:

1. Verify tag `v0.11.0` exists locally and on `origin` (`git ls-remote --tags origin v0.11.0`);
   stop if it does not.
2. Capture reference outputs from a throwaway checkout of the tag, with a one-off script: four
   small fixture mixes built with v0.11.0's pan law (`apply_pan`) and finaliser
   (`finalize_mix_bus`): mono pan, stereo balance, loudness finalised, loudness clamped by the
   ceiling. Commit the small WAVs as golden fixtures under
   `crates/adapters/engine/tests/golden/` (each below the 500 kB hook limit).
3. Delete, move and rewrite as listed.
4. Verify: `mise run rs-check` passes; `pre-commit run --all-files` passes; `git grep` finds no
   `uv`, `pytest`, `ruff` or `infamous_audio` outside the skills note and the old design docs;
   `cz bump --dry-run` works.

## 1. Crates and ports

New or extended, inside the layer rules of the overview spec (amended by E14):

| Crate | Content |
|---|---|
| `units` | `Db`, `Hz`, `FrameCount`, `Seconds`, `SampleRate` newtypes (new) |
| `domain` | `Stem`, `StemId`, `StemMix` (trim, fader, pan, mute, solo, polarity), `EffectSlot`, `LoopRegion`, `TimeMap` |
| `dsp` | `AudioEffect` trait (process, latency, reset, channel support), ramps, pan law, crossfade, true-peak limiter, loudness measurement |
| `application` | `AudioEngine` and `SourceCache` ports; commands `Play`, `Pause`, `Seek`, `SetLoop`, `SetTrim`, `SetGain`, `SetPan`, `Mute`, `Solo`, `SetSafetyLimiter`, `GetEngineHealth`; use cases `PrepareSource`, `RenderMix`; the engine-health metrics sampler |
| `adapters/engine` | graph compiler, audio-thread callback, lock-free queues, prefetch readers, `AudioBackend` trait with a cpal implementation and a fake, output resampler, offline render driver |
| `adapters/audio-files` | symphonia decoding, rubato resampling, f32 cache writer and reader |

`adapters/engine` is one crate (adapters may not depend on each other); the backend trait inside it
is what keeps the engine testable without a device. `crates/units` requires an amendment to the
overview spec's layer table and to `xtask arch-check` (Task 1).

## 2. Per-stem chain and channel rules

```
source → warp → trim → input slots (≤3) → insert slots (≤8) → fader → pan → master bus
master bus → master chain (≤8) → safety limiter (switchable) → output resampler (if needed) → device
```

- **Trim:** input gain in dB, default 0; polarity invert is part of the trim stage.
- **Input and insert slots** are the same `EffectSlot` type; the engine sees one ordered chain.
  The two sections exist for stable strip layout and presets.
- **Chain channels** follow the stem (1 or 2). Each effect declares what it supports:

| Effect declares | Mono stem | Stereo stem |
|---|---|---|
| either | runs mono | runs stereo |
| stereo only | mono is duplicated to L/R here, the rest of the chain runs stereo | runs as is |
| mono only | runs mono | two copies run, one per channel |

  An effect that takes mono and produces stereo (a stereo imager, a reverb) declares "stereo
  only": the chain widens by duplicating the mono signal before it, so no separate "mono in,
  stereo out" layout is needed.

- **Pan law follows the channel count at the fader:** mono → equal-power (√2 compensation,
  setting `mono_pan_compensation`, default on); stereo → balance, centre is a bit-exact
  pass-through. Mute and solo: solo overrides mute; both ramp.
- **Latency compensation:** effects report latency; other stems are delayed to stay aligned.
  Position telemetry reports what is being heard: the transport position minus the total
  latency (voice PDC + master + device buffer), clamped at zero.
- **Safety limiter:** transparent true-peak limiter, 4× oversampled measurement, ceiling −1 dBFS by
  default, switchable (setting `safety_limiter`, default on). `Db::from_linear(0.0)` is `Db(-120.0)`
  (the `FLOOR` constant): the loudness fallback path depends on this, matching v0.11.0.

## 3. Threads, queues and the real-time core

```
 main thread                 reader threads                 audio thread (device callback)
 Application ──messages──▶ lock-free queue ─────────────────▶ apply messages at block start
 GraphSpec ─diff/compile─▶ per-stem / master messages ──────▶ swap voice, chain or source, crossfade old→new
                              cache files ─▶ per-stem ring ─▶ pull frames ─▶ mix ─▶ output
 telemetry ◀── atomics (position, latency, DSP load) ◀───────
 poll + log ◀── atomic counters (xruns, underruns, leaks) ◀──
 replaced voices/chains/inputs ◀── retire queue (freed off the audio thread) ◀
```

- **Audio thread:** owns the schedule and the transport state; never allocates, locks, does I/O or
  logs (`assert_no_alloc` in tests and debug builds). It only increments atomic counters (xruns,
  underruns, leaked retire items); the engine's `poll` on the main thread reads them, logs
  (rate-limited) and turns them into events. This replaces the overview's "fixed-size event queue
  drained by a logger thread" for sub-project 1.
- **Reader threads:** a small pool fills one lock-free ring buffer per stem from the cache files,
  about 2 seconds ahead.
- **Compile:** `GraphSpec` becomes a flat `Schedule` on the main thread: nodes in processing order,
  all buffers preallocated for the maximum block size. A change arrives as per-stem and per-graph
  messages that apply at a block boundary with the E8 crossfade (preserving effect state and
  avoiding resets on unchanged stems); replaced objects return through the retire queue. A graph
  that does not compile (for example an invalid layout) is rejected before the swap.
- **Transport:** positions are frames at the project rate. Seek: fade out, reposition, readers
  refill, fade in; target under 50 ms from seek to sound on an SSD with 24 stems. If a ring is not
  filled in time, that stem plays silence, the underrun is counted, and nothing blocks. Loop:
  sample-accurate; readers prefetch across the loop point.
- **Determinism:** ramps, limiter state and delay lines are defined in frames, not in blocks, so
  output is identical for any block size (tested with block sizes 64 to 4096).
- **Default block size** 256 frames (setting); maximum block size 4096; a larger device buffer is processed in
  sub-blocks of at most that size.
- **Export** drives the same voices and master chain from a plain loop on a worker thread, faster
  than real time, without the safety limiter and the output resampler (finalising is a static
  gain, §4).

## 4. Source preparation, cache and export

**`PrepareSource`** is a plain function taking a `CancelToken` and a progress sink (the job runner of
sub-project 4 wraps it unchanged):

1. Decode with symphonia. 1 or 2 channels; more is a typed error, not a silent downmix.
2. Resample to the project rate with rubato's `SincFixedIn` (high-quality sinc), in chunks.
3. Write the cache file to a temporary name and rename when complete.

| Cache file part | Content |
|---|---|
| Header | magic, format version, project rate, channels, frame count, source content hash |
| Body | raw interleaved f32 little-endian frames |
| Name | content hash + project rate + decoder/resampler version |

Readers use positioned reads (`pread`), not memory mapping, so a truncated or replaced file gives a
read error instead of a crash. The same file imports instantly the second time; changing the
project rate or decoder version gives a new name, and old files are deletable cache. About 115 MB
for a 5-minute stereo stem at 48 kHz. Formats symphonia cannot decode (WMA, RA, AMR) are listed in
the sub-project's release notes; an optional FFmpeg transcode adapter can be added later without
touching the engine.

**`RenderMix`** takes a frame range (project or region), a format and the finalise mode:

- Formats: WAV 32-bit float and 24-bit PCM; no dithering in v1.
- Finalise: `loudness` or `peak`, as in v0.11.0 (defaults −23 LUFS integrated, −1 dBFS true-peak
  ceiling). `loudness` measures integrated loudness (`ebur128`) in a first pass and applies one
  static gain that targets the loudness and then clamps to the ceiling; there is no running
  limiter during export. `peak` applies one down-only static gain to the ceiling. The values
  arrive as parameters; the settings holding them belong to sub-project 4.
- The master and the export are always stereo. v0.11.0 kept an all-mono, centre-panned mix as a
  mono file and measured its loudness on one channel; the engine measures the same mix on two
  identical channels (+3 LU), so loudness finalising turns it down 3 dB more. This is an intended
  difference; no golden case covers it (see the golden fixtures README).
- Runs as a job: progress, cancel, temp-then-rename.

## 5. Devices, failures and diagnostics

| Topic | Behaviour |
|---|---|
| Linux backend | cpal ALSA (reaches PipeWire through the compatibility layer); JACK as an optional cargo feature, off by default |
| macOS backend | CoreAudio through cpal |
| Device choice | setting `audio.device` (name); default is the system default |
| Rate negotiation | project rate if supported; otherwise 48 kHz, then 44.1 kHz, then the device default, with the output resampler |
| Reader underrun | that stem outputs silence for the missing frames; counted; one rate-limited warning per second |
| Callback overrun (xrun) | counted and logged (rate-limited); no load shedding in v1; the DSP load is reported so the app shell (sub-project 4) can suggest a larger buffer |
| Device lost | stop, emit an event, fall back to the default device (the configured device name is kept) and resume at the same position |
| Invalid graph change | rejected before the swap; the running schedule is untouched |
| Device or project-rate change | the graph is rebuilt on the new output stream and resumes at the same position and transport state; playback pauses briefly |

Metrics: `audio.dsp_load`, `audio.xruns`, `audio.underruns`, buffer size, sample rate and a
resampling flag. The engine adapter exposes read-only telemetry (atomics); an application-layer
sampler reads it and calls the `Metrics` port, so the engine never knows OpenTelemetry and adapters
never depend on each other. `GetEngineHealth` returns DSP load, xruns, underruns, rate, buffer and
the resampling flag. Follow-ups outside sub-project 1 (no binary runs the engine yet, E1): the
`audio.callback.duration` histogram and a `profiling` cargo feature with `tracing-tracy` (off in
release builds), both added with the first composition root that plays audio.

## 6. Testing

| Area | Tests |
|---|---|
| `dsp` | pan law against the W3C `StereoPannerNode` formulas (stereo centre bit-exact); limiter never exceeds the ceiling on random input including inter-sample peaks; crossfade preserves level; ramps |
| Engine | identical output for block sizes 64, 128, 256, 1000, 4096; `assert_no_alloc`; seek and loop sample-exact on impulse-train fixtures; underrun path with a slow fake reader; source swap with no discontinuity above a threshold; channel table cases (mono, stereo, widening, dual mono) |
| Golden | engine renders match the v0.11.0 reference WAVs (pan, balance, loudness, loudness clamped) within a tolerance; every case sums to stereo (see the mono-centre note in §4) |
| `audio-files` | decode fixtures; resampling keeps frequency and length; atomic cache write (a failing writer leaves no file); unsupported channel layout is a typed error |
| Loudness | a known tone renders to the target LUFS within ±0.1 LU; true peak at or below the ceiling |
| Device | ignored real-device smoke test (`cargo test -- --ignored`): opens the default output, plays a tone for a second, checks the callback statistics |
| Stress | benchmark target (`harness = false`, paced in real time through the fake device; `criterion` cannot pace callbacks): 24 stereo stems, 3 effects each, 128-frame buffer at 48 kHz; target p99 callback time at most 50% of the budget and zero xruns in 60 s; reports only in CI, checked locally on a Linux machine and an Apple Silicon Mac |

## Order of work (tasks of the implementation plan)

0. Remove the Python implementation (with golden reference outputs).
1. `units` crate and the `arch-check` update.
2. `dsp` primitives: ramps, pan, crossfade, delay, effect trait.
3. `dsp` true-peak measurement, safety limiter and loudness.
4. Domain types: stem, mix state, slots, loop, `TimeMap`.
5. Application layer: engine and source ports, commands, handlers, router.
6. `audio-files`: decode, resample, cache, `PrepareSource`.
7. Engine core: compile, schedule and offline render, with the determinism tests.
8. Streams, prefetch readers and the live transport (play, pause, seek, loop).
9. Live graph changes: swap with crossfade, parameter ramps, stems added and removed.
10. Device backend (cpal), output resampler, fake backend, `NativeEngine`, health and the metrics
    sampler.
11. Export (`RenderMix`) with loudness finalising, and the stress benchmark.
