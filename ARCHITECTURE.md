# Architecture

The Rust rewrite lives in a Cargo workspace at the repo root and replaces the Python
implementation (hard rewrite; the last Python version is tag `v0.11.0`). Design: `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md`.

| Crate | Layer | May depend on |
|---|---|---|
| `crates/domain` | domain | nothing of ours |
| `crates/dsp` | realtime DSP | nothing of ours |
| `crates/mir` | analysis | `dsp` |
| `crates/application` | use cases, commands, middleware, ports | `domain`, `dsp`, `mir` |
| `crates/adapters/*` | port implementations | `application`, `domain`, `dsp`, `mir` |
| `crates/plugin-sdk` | plugin SDK | `units`, `dsp` |
| `apps/*` | composition roots | everything |

`cargo xtask arch-check` enforces the table in CI; `cargo deny check` enforces the licence
policy (no GPL).

`crates/plugin-sdk` is one-way: only `plugins/*` and `apps/*` may depend on it. The host never
does — it reaches plugins through CLAP alone, which is what keeps a first-party plugin and a
third-party plugin indistinguishable to the engine.

**The plugin main thread is the process main thread.** CLAP requires every lifecycle call
(`PluginInstance::new`, activate, deactivate, destroy, `on_main_thread`) on one thread, and
`ClapControl` is `!Send` to make that visible. `NativeEngine` must therefore be created, polled and
dropped on the process main thread; the app shell must not move it onto a worker. No test can catch a
violation, so it is a hard rule.

Every action is a `Command` executed by `Application::execute` through a middleware chain
(`TracingMiddleware`, `MetricsMiddleware`). Logs are JSON Lines files with OpenTelemetry field
names:

```sh
infamous-audio logs query --level warn            # readable
infamous-audio logs query --command-id 12 --json  # for scripts and AI tools
infamous-audio logs settings
```

Default log directory: `~/.local/state/infamous-audio/logs` (Linux),
`~/Library/Logs/infamous-audio` (macOS). OTLP export is off unless `--otel-endpoint` is given;
`mise run observability-up` starts a local Grafana stack for it.

Checks: `mise run rs-check`.

## Audio engine

```
source → warp → trim → input slots (≤3) → insert slots (≤8) → fader → pan → master bus
master bus → master chain (≤8) → safety limiter (switchable) → output resampler (if needed) → device
```

| Crate | Content |
|---|---|
| `units` | `Db`, `Hz`, `Seconds`, `FrameCount`, `SampleRate` |
| `dsp` | ramps, pan law, crossfade, delay, `AudioEffect`, true-peak limiter, loudness |
| `domain` | `GraphSpec`, `StemSpec`, `StemMix`, `EffectSlot`, `LoopRegion`, `TimeMap` |
| `application` | `AudioEngine` and source ports, engine commands, `PrepareSource`, `RenderMix` |
| `adapters/audio-files` | symphonia decode, rubato resample, f32 cache, WAV output |
| `adapters/engine` | real-time core, prefetch readers, transport, device backend, `NativeEngine` |

Real-time rules: nothing in the audio callback allocates, locks, logs or does I/O; control data
moves through lock-free queues, retired objects are freed on the main thread. Playback and export
share one graph; output is identical for every block size (tested for 64 to 4096 frames). Export finalises with
one static gain (`mix_render_mode`), as v0.11.0 did, and runs without the safety limiter.

Checks: `mise run rs-check`; stress run: `mise run rs-bench`; real device:
`cargo test -p infamous-adapter-engine --test device_smoke -- --ignored`.
