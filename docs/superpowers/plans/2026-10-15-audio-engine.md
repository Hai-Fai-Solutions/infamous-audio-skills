# Audio Engine (Sub-project 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove the Python implementation and build the native real-time audio engine as a tested
library: per-stem chains, mixer, master with safety limiter, transport with gapless loop and fast
seek, live structural changes, device backend with output resampler, source preparation (decode,
resample, f32 cache) and offline export with loudness finalising.

**Architecture:** Clean-architecture crates under the layer rules of the overview spec. Pure DSP in
`dsp`, domain values in `domain`/`units`, ports and use cases in `application`, and two adapters:
`adapters/audio-files` (symphonia, rubato, cache format, WAV output) and `adapters/engine`
(real-time core, prefetch readers, device backend). The real-time core never allocates, locks or
logs; everything crosses threads through lock-free queues.

**Tech Stack:** Rust 1.99 (edition 2024), `rtrb` (SPSC ring buffers), `symphonia` (decode),
`rubato` (resample), `cpal` (device), `ebur128` (loudness), `blake3` (content hash), `hound`
(WAV), `assert_no_alloc`, `proptest`, `criterion`, `tracing`.

**Spec:** `docs/superpowers/specs/2026-10-15-audio-engine-design.md` (all sections) and
`docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md` (sections 1, 3, 8). Read
the engine spec before starting.

## Phases (split from the former monolithic plan)

| Phase | Content | Tasks |
|---|---|---|
| 0 | [Remove the Python implementation and capture golden reference WAVs from v0.11.0.](./2026-10-15-audio-engine/phase-0-remove-python-and-golden-references.md) | Task 0 |
| 1 | [Add `crates/units` and rewrite `xtask arch-check`; DSP primitives: ramps, pan law, crossfade, delay, effect trait, true-peak limiter and loudness.](./2026-10-15-audio-engine/phase-1-units-and-dsp.md) | Tasks 1–3 |
| 2 | [Domain types (stems, mix state, slots, loop, time map, graph) and the application layer (ports, commands, engine handler, router).](./2026-10-15-audio-engine/phase-2-domain-and-application.md) | Tasks 4–5 |
| 3 | [Source preparation (`PrepareSource`), the f32 cache and the `audio-files` adapter (symphonia + rubato).](./2026-10-15-audio-engine/phase-3-source-preparation-and-audio-files.md) | Task 6 |
| 4 | [Engine core: chains, voices, master, offline renderer with golden tests; stream prefetch and the live transport (play, pause, seek, loop); live mix ramps, chain/source swaps and stem add/remove.](./2026-10-15-audio-engine/phase-4-engine-core.md) | Tasks 7–9 |
| 5 | [Device backend (cpal + fake), output resampler, `NativeEngine`, engine health and user-facing events.](./2026-10-15-audio-engine/phase-5-device-and-native-engine.md) | Task 10 |
| 6 | [Export with loudness finalising (`RenderMix`), WAV output, the golden export test, the stress benchmark and documentation.](./2026-10-15-audio-engine/phase-6-export-and-stress.md) | Task 11 |

Each phase document contains the full test-first task steps of the original plan. The global constraints, review focus and file structure below apply to every phase; the overarching spec is [`2026-10-15-audio-engine-design.md`](../specs/2026-10-15-audio-engine-design.md).

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests;
  `unsafe_code` forbidden; every public item documented).
- Layer rules (enforced by `cargo xtask arch-check`, amended by Task 1): `units` → nothing;
  `domain` → `units`; `dsp` → `units`; `mir` → `units`, `dsp`; `application` → `units`, `domain`,
  `dsp`, `mir`; `adapters/*` → `units`, `application`, `domain`, `dsp`, `mir` (never another
  adapter); `apps/*` → everything; `plugins/*` → `units`, `dsp`, `ui-kit`.
- Real-time rules: nothing in the audio callback (the `RealtimeCore::process` path and everything
  it calls) may allocate, lock, do I/O, log or call into OpenTelemetry. Cross-thread data moves
  only through `rtrb` queues and atomics.
- Channel model: stems have 1 or 2 channels; buses and master are stereo; internal blocks are
  planar `f32`; devices and cache files are interleaved `f32`.
- Defaults: project rate chosen by the caller; block size 256 frames, maximum block 4096; seek and
  transport fades 5 ms; parameter ramps 5 ms; safety limiter on, ceiling −1 dBFS; slot limits
  3 input, 8 insert, 8 master.
- Pan law: mono → equal-power, gains `cos`/`sin` of `(pan+1)·π/4`, times √2 when
  `mono_pan_compensation` (default true), exactly `(1, 1)` at pan 0 when compensated; stereo →
  W3C balance, bit-exact pass-through at pan 0.
- Export finalise (`mix_render_mode`): `loudness` or `peak`, defaults −23.0 LUFS and −1.0 dBFS
  ceiling; a single static gain per export (see Task 11); the live safety limiter is disabled
  during export.
- Cache file: 32-byte header (`IAF1` magic), raw interleaved f32 little-endian body, written to a
  temporary name and renamed.
- Licences: only MIT/Apache/BSD/ISC/Zlib/CC0/Unicode and MPL-2.0 (unmodified); `cargo deny check`
  must pass after every dependency change. Resolve each new external crate to its newest release
  with `cargo search <crate> --limit 1` and write the exact `major.minor` into the workspace
  `Cargo.toml` (wildcards are denied). The code below targets the APIs of `rtrb` 0.3, `symphonia`
  0.5, `rubato` 0.16, `cpal` 0.15–0.17, `ebur128` 0.1, `hound` 3, `blake3` 1; where a newer major
  renamed a method, make the smallest rename that keeps the behaviour and record it in the report.
  API-touching code is isolated in `decode.rs`, `resample.rs`, `loudness.rs`,
  `backend/cpal_backend.rs` and `ring.rs` for exactly this reason.
- Commits: Conventional Commits; the commitizen hook runs; never `--no-verify`; never commit to
  `main` or `design/rust-rewrite`; work on `feat/audio-engine`.

## Review Focus

1. **Corrupt, truncated or foreign cache file** → `open` returns a typed error or a short read,
   never a panic or an out-of-bounds read. Test: Task 6 `truncated_cache_file_is_an_error_or_short_read`.
2. **Stem shorter or longer than the project; seek beyond the end; loop region reaching past a
   source** → silence for missing frames, transport stops at the project end, nothing panics.
   Tests: Task 4 `loop_region_must_be_non_empty`, Task 8 `seek_beyond_end_clamps_and_stops`,
   `short_stem_plays_silence_after_its_end`.
3. **Device refuses the project rate, or disappears while playing** → negotiated fallback with the
   resampler, an error event, and no panic. Tests: Task 10 `rate_fallback_uses_the_resampler`,
   `device_loss_emits_an_event_and_recovers_on_the_default_device`,
   `a_failed_recovery_is_reported_not_panicked`.
4. **Digital silence everywhere** → loudness is `None`, finalise leaves gain at 1, the limiter and
   the renderer produce zeros, never NaN. Tests: Task 3 `silence_stays_silent`, Task 11
   `silent_mix_finalises_to_silence`.
5. **NaN or infinite samples in a decoded file** → replaced by zeros at import, so they never reach
   the graph. Test: Task 6 `non_finite_samples_are_zeroed`.

---

## File Structure

```
Cargo.toml                                       workspace members and deps                  (Tasks 1,2,4,5,6,7)
crates/units/{Cargo.toml,src/lib.rs}             Db, Hz, FrameCount, Seconds, SampleRate     (Task 1)
xtask/src/arch.rs                                Units layer + rules                         (Task 1)
crates/dsp/src/
  lib.rs                                         module wiring                               (Tasks 2,3)
  ramp.rs  pan.rs  crossfade.rs  delay.rs        primitives                                  (Task 2)
  effect.rs  effects.rs                          AudioEffect trait, Gain, LowPass            (Task 2)
  true_peak.rs  limiter.rs  loudness.rs          measurement and limiting                    (Task 3)
crates/domain/src/
  lib.rs  stem.rs  graph.rs  transport.rs        values and GraphSpec                        (Task 4)
crates/application/src/
  engine_ports.rs  source_ports.rs               AudioEngine, SourceOpener, … ports          (Task 5)
  engine_handler.rs  router.rs                   command handling                            (Task 5)
  prepare_source.rs  render_mix.rs  health.rs    use cases and metrics sampler               (Tasks 5,6,11)
  command.rs  event.rs  error.rs  ports.rs       extended                                    (Task 5)
crates/adapters/audio-files/src/
  lib.rs  cache.rs  decode.rs  resample.rs       cache format, decoder, resampler            (Task 6)
  wav.rs                                         WAV output                                  (Task 11)
crates/adapters/engine/src/
  lib.rs  planar.rs  registry.rs  chain.rs       building blocks                             (Task 7)
  input.rs  voice.rs  core.rs  compile.rs        inputs, voices, mixing core, graph compile  (Task 7)
  memory.rs  render.rs  testing.rs               memory sources, offline render, test helpers (Task 7)
  ring.rs  prefetch.rs  transport.rs  live.rs    streams, reader threads, transport          (Task 8)
  retire.rs  live_changes_tests.rs               retire queue, live-change tests             (Task 9)
  backend/{mod.rs,fake.rs,cpal_backend.rs}       device trait, fake, cpal                    (Task 10)
  output_resampler.rs  engine.rs                 device-rate conversion, NativeEngine        (Task 10)
  benches/stress.rs  tests/{golden.rs,device_smoke.rs}                                       (Tasks 7,10,11)
  tests/golden/                                  reference WAVs from v0.11.0                 (Task 0)
skills/                                          moved SKILL.md files                        (Task 0)
.cz.toml  mise.toml  .github/workflows/ci.yml    tooling                                     (Task 0)
```

---
