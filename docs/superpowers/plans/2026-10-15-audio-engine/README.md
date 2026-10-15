# Audio Engine (Sub-project 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Each task is a self-contained file; read [`shared-constraints.md`](shared-constraints.md) first, then one task file at a time.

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

## Task index

| Task | Content | File |
|---|---|---|
| 0 | Remove the Python implementation and capture golden reference WAVs from v0.11.0 | [task-00-remove-python-and-golden-references.md](task-00-remove-python-and-golden-references.md) |
| 1 | `crates/units` and rewrite `xtask arch-check` | [task-01-units-and-dsp.md](task-01-units-and-dsp.md) |
| 2 | DSP primitives: ramps, pan law, crossfade, delay, effect trait | [task-02-dsp-primitives.md](task-02-dsp-primitives.md) |
| 3 | True-peak measurement, safety limiter and loudness | [task-03-limiter-and-loudness.md](task-03-limiter-and-loudness.md) |
| 4 | Domain types (stems, mix state, slots, loop, time map, graph) | [task-04-domain-and-application.md](task-04-domain-and-application.md) |
| 5 | Application layer (ports, commands, engine handler, router) | [task-05-application-layer.md](task-05-application-layer.md) |
| 6 | Source preparation (`PrepareSource`), the f32 cache and the `audio-files` adapter | [task-06-source-preparation-and-audio-files.md](task-06-source-preparation-and-audio-files.md) |
| 7 | Engine core: chains, voices, master, offline renderer with golden tests | [task-07-engine-core.md](task-07-engine-core.md) |
| 8 | Stream prefetch and the live transport (play, pause, seek, loop) | [task-08-live-transport.md](task-08-live-transport.md) |
| 9 | Live mix ramps, chain/source swaps and stem add/remove | [task-09-live-changes.md](task-09-live-changes.md) |
| 10 | Device backend (cpal + fake), output resampler, `NativeEngine`, engine health | [task-10-device-and-native-engine.md](task-10-device-and-native-engine.md) |
| 11 | Export with loudness finalising (`RenderMix`), WAV output, golden export test, stress benchmark | [task-11-export-and-stress.md](task-11-export-and-stress.md) |

Each task file contains the full test-first task steps. The global constraints, review focus and
file structure live in [`shared-constraints.md`](shared-constraints.md); the overarching spec is
[`2026-10-15-audio-engine-design.md`](../specs/2026-10-15-audio-engine-design.md).

## Cross-review

See [REVIEW.md](REVIEW.md) for the cross-review of the spec against this plan, including the
decisions taken and the remaining follow-ups.
