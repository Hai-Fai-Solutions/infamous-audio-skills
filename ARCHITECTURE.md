# Architecture

The Rust rewrite lives in a Cargo workspace at the repo root and replaces the Python
implementation (hard rewrite; the last Python version is tag `v0.11.0`). Design: `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md`.

| Crate | Layer | May depend on |
|---|---|---|
| `crates/domain` | domain | nothing of ours |
| `crates/dsp` | realtime DSP | nothing of ours |
| `crates/mir` | analysis | `dsp` |
| `crates/application` | use cases, commands, middleware, ports | `domain`, `dsp`, `mir` |
| `crates/ui-kit` | reusable Vizia components, themes, parameter binding | nothing of ours |
| `apps/gallery` | widget gallery (composition root) | like `apps/*`: everything (additionally exercises `ui-kit`) |
| `crates/adapters/*` | port implementations | `application`, `domain`, `dsp`, `mir` |
| `crates/plugin-sdk` | plugin SDK | `units`, `dsp` |
| `apps/*` | composition roots | everything |
| `plugins/*` | plugin | `units`, `dsp`, `ui-kit`, `plugin-sdk` |

`ui-kit` has a headless core (value mapping, input state machines, binding trait, theme data) and,
behind the default `gui` feature, the Vizia views. It never logs and never touches the audio
thread; hosts and applications implement its `ParamBinding` trait. `plugins/*` and `apps/*` may
depend on it; nothing else may.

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

**The app's Vizia window runs on the process main thread too.** macOS requires it, and the app shell
must not move the window to a worker thread (ui-kit spec, section 6). A *plugin editor* is different:
its GUI thread is the host's thread, and it is not the process main thread — nothing in `ui-kit`
assumes otherwise, because the kit depends on `vizia_core` only and never starts a backend.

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

## UI kit

`crates/ui-kit` provides the Vizia widgets for the app and the plugin editors: `Dial` (free-running
or stepped), `labeled_slider`, `Meter`, `Toggle`/`Toggle::bypass`, `Selector`, layout helpers and a
generated `param_panel`. Design: `docs/superpowers/specs/2026-10-16-ui-kit-design.md`.

- **Binding.** A widget drives a `ParamBinding` through a `Controller`. The host implements the
  trait: a plugin forwards to its framework's parameter setter (`begin_gesture`, `set_normalized`,
  `end_gesture`), the app sends `BeginGesture`/`SetParam`/`EndGesture` commands (spec section 3,
  parameter binding; the app-side adapter is sub-project 4 — the commands are not in
  `crates/application` yet).
  Everything runs on
  the GUI thread; implementations must not block. Pass an error handler to the `Controller` and log
  with the fields `ui.widget`, `ui.param.id`, `ui.gesture`, `ui.value.normalized`, `ui.theme`,
  `error.type`; `ui-kit` itself never logs. The handler receives a `BindingFailure { param_id,
  widget, phase, error }`, so the parameter id, the widget name and the gesture phase travel with
  the failure.
- **The binding is read-your-writes.** `normalized()` must return the value last passed to
  `set_normalized` (or the host's own value, if the host moved it since) without waiting for a
  round trip; a binding backed by a command queue keeps an optimistic local copy. Hosts and
  applications check this in their own tests with `ui_kit::binding::conformance::check`. The kit
  defends against a lagging host as well: the widgets ignore host values for 250 ms after a
  gesture ends, unless the host value equals the value the widget last wrote.
- **Meters** read a wait-free `MeterSource` (atomics published by the engine or plugin).
- **Window setup.** In the build closure of the window: `gui::install(cx, ThemeId::Dark, user_css)`
  then `gui::start_sync(cx)`. `install` returns `Result<(), ThemeError>` — a user stylesheet that
  cannot be read or parsed is reported, not swallowed — and it puts the `ui-surface` class on the
  window root itself, so the composition root does not have to. Themes switch with
  `ThemeEvent::Select` (emit to the `ThemeManager` that `install` creates); a user CSS file
  overrides tokens (`.ui-theme-dark { --ui-accent: ... }`).
- **One timer per window.** `start_sync` installs the window's single Vizia timer; a second
  `add_timer`+`start_timer` busy-loops one core at 100 % *before the window is created* (a verified
  defect in `vizia_core 0.4.0`'s `modify_timer`, reproduced by a headless probe). So: **never start
  a timer of your own — schedule periodic work through `gui::Ticker`** (`Ticker::every`,
  `Ticker::after`, `Ticker::cancel`), which runs on the sync tick. `start_sync` is idempotent, so
  calling it twice is harmless. The upstream defect is written up in
  `docs/upstream/vizia-modify-timer.md` as a **draft that has not been filed** — no issue has been
  opened upstream; until the user files it, the rule stands.
- **Headless core.** `cargo test -p infamous-ui-kit --no-default-features` (`mise run ui-kit-headless`)
  builds and tests everything except the views, without Vizia or Skia. The `gui` feature is on by
  default; a consumer with `default-features = false` gets only the headless core.
- **Editors in plugins.** See `docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md`.
- **Plugin editors are floating windows in v1.** Decision U2 was taken on 2026-10-19 after the
  editor spike: `vizia_baseview` is not on crates.io, and mixing the registry Vizia with a git
  Vizia in one workspace is impossible (`skia-bindings` has `links = "skia"`), so plugins keep the
  generic floating-window path in v1 — no editor backend, no git dependency, no `deny.toml`
  exception. The committed route is a whole-workspace pin to one immutable Vizia git revision with
  a single `[patch.crates-io] vizia_core` line plus one `allow-git` entry; it is left to the
  "Plugin GUIs" follow-up and is gated on a real compile and a live-host test.
