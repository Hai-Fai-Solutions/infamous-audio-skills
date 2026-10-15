# Audio Engine — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then work through
`README.md` (the index) task by task.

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
- Defaults: project rate chosen by the caller; block size 256 frames (a setting), maximum block
  4096; a larger device buffer is processed in sub-blocks of at most that size; seek and transport
  fades 5 ms; parameter ramps 5 ms; safety limiter on, ceiling −1 dBFS; slot limits 3 input, 8
  insert, 8 master.
- Pan law: mono → equal-power, gains `cos`/`sin` of `(pan+1)·π/4`, times √2 when
  `mono_pan_compensation` (default true), exactly `(1, 1)` at pan 0 when compensated; stereo →
  W3C balance, bit-exact pass-through at pan 0.
- Live-change crossfades: chain swaps use `Linear` (correlated signals); source swaps use
  `EqualPower` (unrelated signals); about 5–10 ms.
- Export finalise (`mix_render_mode`): `loudness` or `peak`, defaults −23.0 LUFS and −1.0 dBFS
  ceiling; a single static gain per export (no running limiter); the live safety limiter is
  disabled during export.
- Cache file: 32-byte header (`IAF1` magic), raw interleaved f32 little-endian body, written to a
  temporary name and renamed.
- Licences: only MIT/Apache/BSD/ISC/Zlib/CC0/Unicode and MPL-2.0 (unmodified); `cargo deny check`
  must pass after every dependency change. The code targets exactly these API lines, so write
  these requirements into the workspace `Cargo.toml` (wildcards are denied; Cargo picks the newest
  patch release): `rtrb = "0.3"`, `symphonia = "0.5"`, `rubato = "0.16"`, `cpal = "0.16"`,
  `ebur128 = "0.1"`, `hound = "3.5"`, `blake3 = "1"`, `assert_no_alloc = "1.1"`. Do **not** jump
  to a newer line: as of 2026-10 `rubato` 5, `symphonia` 0.6 and `cpal` 0.17/0.18 have different
  APIs (for example `cpal::SampleRate` became a plain `u32`), and `cpal` 0.15's `Stream` is not
  `Send`, which `AudioBackend: Send` requires. If a pinned line no longer resolves, make the
  smallest change that keeps the behaviour and record it in the report. API-touching code is
  isolated in `decode.rs`, `resample.rs`, `output_resampler.rs`, `loudness.rs`,
  `backend/cpal_backend.rs` and `ring.rs` for exactly this reason.
- Lints in edition 2024: `clippy::all` includes `collapsible_if`, which also fires on an `if let`
  nested in an `if`/`if let`; write such code as a let chain (`if a && let Some(x) = b { … }`).
  `clippy.toml` exempts `#[test]` functions and `#[cfg(test)]` modules from `unwrap_used`,
  `expect_used` and `panic`, but not helper functions of integration tests (`tests/*.rs`) or
  benches: such files start with an inner `#![allow(…)]` for exactly the lints they need, as
  `apps/cli/tests/cli.rs` does. `too_many_arguments` fires above 7 parameters.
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
  prepare_source.rs  render_mix.rs  health.rs    use cases and metrics sampler               (Tasks 6,10,11)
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

## Known follow-ups (not part of this plan)

- `audio.callback.duration` histogram (overview §3.3/§5) is not yet wired into `OtelMetrics`.
- `tracing-tracy` behind a `profiling` cargo feature (overview §3.3/§9) is not yet added.
- Export writes a stereo master even for an all-mono centre-panned mix (v0.11.0 wrote mono); no
  golden case covers that situation (see the golden fixtures README, Task 0).
