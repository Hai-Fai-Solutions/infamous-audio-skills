# Rust Architecture Overview — desktop app, realtime engine, own CLAP plugins

**Date:** 2026-10-15 · **Branch:** `design/rust-rewrite` · **Status:** draft (sub-project 0)

## Goal

Replace the Python implementation (CLI, FastAPI web UI, librosa analysis, PyTorch separation
helper) with a Rust desktop application that feels realtime: users hear every edit while they
make it and never wait on results. Effects are our own CLAP plugins that run inside the app and
in any CLAP-capable DAW.

This document is the umbrella spec. It fixes crate boundaries, dependency rules, the threading
model and the cross-cutting rules (logging, errors, testing, licensing) that every sub-project
spec builds on. Each sub-project gets its own spec → plan → implementation cycle.

## Why

- Effects render offline today (`OfflineAudioContext` + WASM in `player.js`, PyO3 on the
  server). Every parameter change means re-render, then listen. Browser WASM + Web Audio adds
  ~100 ms latency for live effects, so moving more code to WASM cannot fix it.
- Two runtimes (Python server, browser) duplicate audio code and split behavior between preview
  and export.
- Background research: knowledge-base-ai wiki, `rust-audio/desktop-audio-app-architecture`,
  `rust-audio/gui-frameworks`, `rust-audio/mir-and-offline-dsp`.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Full replacement of Python by Rust, including the CLI used by the Claude skills | One language, one engine for live playback and export |
| D2 | Hard rewrite in this repo: the Python implementation is not kept working during the rewrite. Reference outputs for golden tests are captured from the last Python release, tag `v0.11.0` | No effort spent keeping two implementations alive; the Python version stays available at its tag; existing CI, signing and history stay |
| D3 | Platforms: Linux and macOS, both must work; Windows later | Linux is the development platform; macOS for bandmates |
| D4 | GUI: Vizia (`0.4.0`, signal-based API; the lens-based wiki is outdated) | One component library for the app and the plugin editors; CSS theming with hot reload; built-in knob, slider and XY pad views. The crates.io release has only the winit backend; the baseview editor backend is unpublished (git-pinned fork), see sub-project 3 spec decision U2 |
| D5 | Effects are our own CLAP plugins, hosted by the app via `clack-host`. The plugin framework (nice-plug or nih-plug) is chosen in sub-project 2 | Same plugin in the app and in DAWs; install, uninstall, enable and disable per plugin |
| D6 | Single process; engine and command layer behind ports so the engine can move out of process later | Lowest latency and complexity now; crash isolation and remote control stay possible |
| D7 | Every user action is a `Command` through one entry point | Undo/redo, logging, and a later MCP control interface reuse the same path |
| D8 | Own fixed-topology audio graph behind the `AudioEngine` port | Our routing is static; avoids coupling to Firewheel's Bevy roadmap. Firewheel stays an adapter option |
| D9 | Diagnostics MCP server ships with the app shell (M1); full control via MCP later | AI-assisted debugging from the first usable version at low risk |
| D15 | Observability: `tracing` with OTel-named structured fields, command middleware, opt-in OTLP export; no Prometheus scrape endpoint; crash reports and usage statistics opt-in in sub-project 11 | Matches desktop audio practice (local diagnostics, opt-in reporting) while keeping traces and metrics available for development |
| D10 | New clean project format plus a one-time importer for old projects | No legacy format in the new design; old projects stay untouched |
| D11 | License: core and our plugins stay MIT; buy a license before accepting GPL; GPL only as a separately distributed, out-of-process add-on; `cargo-deny` blocks GPL crates in the core; MPL-2.0 allowed for unmodified dependencies | Keeps every distribution option open |
| D12 | Third-party CLAP plugins: host written generically from day one; enabled only behind an experimental setting (sandboxed scan, crash list) until out-of-process hosting exists | Keeps M1 focused; adding support later is a switch, not a rewrite |
| D13 | Plugin editors always open as floating windows, kept above the app with CLAP `set_transient()` | CLAP does not support embedding on Wayland; one behavior everywhere — **deferred**: no plugin editors are hosted for now (plugin SDK spec D14); if editors return, this is how they open. |
| D14 | Bevy is not used for the UI | Cannot render inside a DAW plugin window; breaking release every 3–4 months; ECS conflicts with the layered architecture |

## Non-goals

- A general DAW: no recording, no MIDI editing, no automation lanes, no arbitrary routing or
  sidechains in this program of work.
- VST3 hosting, Windows support, a hosted or browser version.
- Persisted undo history.

## 1. Crate layout and dependency rules

The Cargo workspace lives at the repo root. The Python code (`src/`) is not maintained during the
rewrite and is removed; the last Python version stays available as tag `v0.11.0`.

```
Cargo.toml                 workspace
crates/
  units/           unit newtypes (Db, Hz, FrameCount, Seconds, SampleRate); depends on nothing, usable by every layer
  domain/          pure model: Project, Stem, Region, TempoMap, Beat, MidiSong, EffectChain,
                   ParamValue; invariants. No I/O, no threads, no serde
  dsp/             realtime-safe algorithms: compressor, filters, gain/pan, loudness, peaks.
                   No allocation in process()
  mir/             analysis algorithms: onsets, beat tracking, pitch (pYIN), drum classification
  application/     use cases, command layer, undo history, ports (traits)
  adapters/
    engine/        cpal + audio graph (CLAP host added in sub-project 2) → AudioEngine, Telemetry
    storage/       project format (serde DTOs ↔ domain)               → ProjectRepository
    settings/      settings.toml                                      → SettingsRepository
    audio-files/   decode (symphonia), resample (rubato), write WAV   → AudioFiles
    stretch/       timestretch / Signalsmith                          → TimeStretcher
    separation/    demucs-rs                                          → StemSeparator
    plugins/       plugin folder scan, enable/disable, install        → PluginCatalog
    midi-files/    Standard MIDI File writing                         → MidiFiles
    jobs/          worker pool, GPU queue                             → JobRunner
    logging/       tracing subscriber, log files, log query           → LogStore
    legacy-import/ old Python projects → new format                   → ProjectImporter
    mcp/           diagnostics MCP server (later: control)
  ui-kit/          Vizia components and themes; knows nothing about the app
apps/
  desktop/         Vizia UI + composition root
  gallery/         ui-kit component gallery for visual review (composition root, dev tool)
  cli/             clap commands + composition root; no engine, no UI
plugins/
  compressor/      CLAP plugin: dsp + ui-kit + plugin framework
xtask/             arch-check and build helpers
```

Allowed dependencies (arrows point inward only):

| Crate | May depend on |
|---|---|
| `units` | nothing of ours |
| `domain` | `units` |
| `dsp` | `units` |
| `mir` | `units`, `dsp` |
| `application` | `units`, `domain`, `dsp`, `mir` |
| `adapters/*` | `units`, `application`, `domain`, `dsp`, `mir`, external libraries |
| `ui-kit` | nothing of ours (external `vizia_core` only; the windowing backend is chosen by `apps/*` and plugin editors) |
| `apps/*` | everything (composition roots) |
| `plugins/*` | `units`, `dsp`, `ui-kit`, plugin framework |

Enforcement: Cargo only prevents cycles, so `cargo xtask arch-check` reads `cargo metadata` in CI
and pre-commit and fails on any edge not in this table. It replaces `tests/test_architecture.py`.

The existing `rust/audiofx` crate is split: the algorithm moves to `dsp`, the preset analysis to
`mir`, the plugin to `plugins/compressor`. Its WASM and PyO3 bridges are not carried over.

## 2. Command layer, state and data flow

```
 UI (Vizia)                 Application (main thread)                Engine adapter
 knob drag ──Command──▶ execute(cmd)
                          ├─ validate against domain rules
                          ├─ apply Edit to Session
                          ├─ record Edit in UndoHistory
                          ├─ AudioEngine port: SetParam / ApplyGraph ──▶ lock-free queue ─▶ audio thread
                          └─ emit Events ──▶ UI updates its view model
 every frame ◀── Telemetry port (playhead, meters, DSP load; read-only) ◀── atomics
```

- **Commands:** a closed `enum Command` (`AddStem`, `SetParam`, `ToggleEffect`, `MoveRegion`,
  `StartAnalysis`, `Undo`, `Redo`, `SetLogSettings`, …). One entry point:
  `Application::execute(Command) -> Result<Vec<Event>, AppError>`.
- **Edits and undo:** every state-changing command yields an `Edit` with apply and revert.
  `BeginGesture` … `SetParam`* … `EndGesture` coalesce into one undo step, mirroring CLAP
  parameter gestures. History is in memory per session. The compressor's "change history"
  feature becomes this general undo.
- **State ownership:** the application owns the `Session` (domain `Project` plus transient state:
  selection, job status). It is single-threaded on the main thread; no locks in business logic.
- **UI:** displays and sends only. Its view model changes only from `Event`s.
- **Engine sync:** the application emits abstract engine messages (`SetParam`,
  `ApplyGraph(GraphSpec)`, `Transport`). Realtime mechanics are the adapter's concern.
- **Errors:** a failed command returns a typed `AppError` and changes nothing. Edits are atomic.

## 3. Logging and diagnostics

- `tracing` in `application`, adapters and apps. `domain`, `dsp`, `mir` and `ui-kit` do not log;
  they return errors.
- Every command and job runs in a span with an id (`command{id kind}`, `job{id kind}`) so a log
  line traces from a click through the application to the engine.
- The audio thread never logs. It increments atomic counters (xruns, callbacks over budget,
  underruns; later plugin errors) that the engine adapter polls on the main thread and logs
  rate-limited (amended by `2026-10-15-audio-engine-design.md` §3; a fixed-size record queue can
  replace the counters once records need more than a count). The engine reports DSP load (share
  of the callback budget used) continuously.
- Settings, changeable at runtime through `SetLogSettings` without restart:

| Setting | Default |
|---|---|
| enabled | on |
| global level | `info` |
| per-module levels | e.g. `engine=debug` |
| location | Linux `~/.local/state/infamous-audio/logs`, macOS `~/Library/Logs/infamous-audio` |
| rotation | daily, keep 7 files |
| format | JSON Lines to file, human-readable to console |

- Diagnostics use cases in `application`: `GetLogSettings`, `SetLogSettings`,
  `QueryLogs { since, level, target, text, command_id, limit }`, `EngineHealth` (DSP load, xrun
  count, sample rate, buffer size, loaded plugins). The UI, the CLI (`infamous-audio logs …`) and
  the MCP adapter expose these.
- The diagnostics MCP server (M1) exposes only these use cases. Control commands over MCP come
  later through the same command layer.
- Logs stay local; they contain paths and parameters, never audio data.

### 3.1 Command middleware

`Application::execute` runs every command through a chain of decorators around the command
handler. Each middleware is a small type in `application` with its own tests:

```
execute(cmd) → TracingMiddleware → MetricsMiddleware → … → CommandHandler
```

- `TracingMiddleware` opens the `command{id, kind}` span and records outcome and duration.
- `MetricsMiddleware` records `command.count` and `command.duration` by kind and outcome.
- Later middleware (MCP audit, usage counting) joins the same chain without touching handlers.
- Jobs get the same treatment through a decorator on the `JobRunner` port.

### 3.2 Structured log schema

Field names follow the OpenTelemetry semantic conventions so collectors ingest the JSON Lines
files without conversion. The schema is versioned (`log.schema_version`) and covered by a test.

| Field | Source |
|---|---|
| `timestamp`, `level`, `target`, `message` | every event |
| `trace_id`, `span_id` | span context |
| `command.id`, `command.kind`, `job.id`, `job.kind` | middleware |
| `session.id`, `service.name`, `service.version`, `os.type` | set once at startup |

### 3.3 Metrics and OpenTelemetry export

- Metrics from day one: `command.count`, `command.duration`; from sub-project 1 on:
  `audio.dsp_load`, `audio.xruns`, `audio.callback.duration` (histogram); later: `job.duration`,
  `job.failures`, `cache.hits`, `cache.misses`, `plugin.load_failures`.
- The audio thread only increments atomics; a metrics thread samples them. The same values feed
  `EngineHealth` and the MCP server.
- Export: an opt-in OTLP layer (`tracing-opentelemetry`, `opentelemetry-otlp` over HTTP/protobuf)
  added in the composition root. Settings `otel.enabled` (default off), `otel.endpoint` (default
  `http://localhost:4318`), `otel.signals` (traces, metrics, logs). No data leaves the machine
  unless configured.
- Development stack: `docker compose` with `grafana/otel-lgtm` (Grafana, Tempo, Loki, Prometheus).
- Prometheus is not a direct target; it can receive the same metrics over OTLP.
- Profiling the audio callback: `tracing-tracy` behind a `profiling` cargo feature, off in
  release builds.

### 3.4 Crash reports and usage statistics (sub-project 11, M5)

- Crash reports: opt-in per crash with a preview of the full report, self-hosted Sentry, minidumps
  including native crashes.
- Usage statistics: separate opt-in consent (GDPR), aggregated counts only (command kinds, plugins
  used, session length; no file names, paths, project names or audio), a "what would be sent"
  view, self-hosted backend behind a `UsageReporter` port, fed by a `UsageMiddleware`.

## 4. Audio engine and realtime model

```
 per stem:  StreamReader ─▶ Warp (live stretch) ─▶ Insert chain (CLAP) ─▶ Gain/Pan ─┐
 per stem:  …                                                                     ├─▶ Master ─▶ Limiter ─▶ cpal
```

- **Graph:** own fixed topology (D8). Graph changes compile a new schedule off the audio thread,
  swap it in through a lock-free message, and free the old one off the audio thread.
- **Sources:** on import each stem is decoded once (symphonia), resampled to the project rate
  (`rubato`) and stored as a raw f32 cache file; peaks come from the same pass. Reader threads
  prefetch from the cache into ring buffers; the audio thread only reads ring buffers.
- **CLAP hosting** (moved to sub-project 2, see `2026-10-15-audio-engine-design.md`): lifecycle on the main thread, `process()` on the audio thread; parameter
  changes as CLAP events delivered at the start of the next block (block-granular, plugin SDK spec D10); state through the CLAP state extension; latency
  compensation across stems when a plugin reports latency. The host is generic (D12).
- **Live warp:** a stretch node per stem (`timestretch` realtime engine) follows the tempo map.
- **Export:** the same graph rendered faster than realtime as a job without a device, so export
  matches what the user heard.
- **Realtime rules:** no allocation, locks, I/O or logging in the callback. `assert_no_alloc`
  enforces this in debug builds and tests.
- **Devices:** device, buffer size and sample rate are settings (default 256 samples at
  48 kHz). macOS uses CoreAudio; Linux uses ALSA (reaches PipeWire through its compatibility
  layer) or JACK. On device loss, playback stops, an event is emitted and the engine falls back
  to the default device.

## 5. Background jobs, caching and live previews

Every expensive function splits into a cached expensive stage and an instant cheap stage:

| Function | Expensive stage (background, cached) | Cheap stage (instant) |
|---|---|---|
| Import | decode, resample, f32 cache, peaks | – |
| Tempo | beat tracking, tempo curve | target BPM, grid, tempo map |
| Drums → MIDI | onset detection, hit features | thresholds, kit mapping, quantize |
| Bass → MIDI | pitch tracking (pYIN) | note segmentation, quantize |
| Separation | demucs inference (GPU) | – |
| Warp | high-quality offline render for export | live stretch in the engine |
| Export | offline render of the engine graph | – |

- **`JobRunner` port:** `submit(JobSpec) -> JobId`, `cancel(JobId)`; `JobProgress`,
  `JobFinished` and `JobFailed` events on the main thread. Adapter: CPU pool of cores − 1
  low-priority threads; GPU jobs serialized in one queue.
- **Cache:** results in the project's `cache/`, keyed by hash of input content, algorithm id,
  algorithm version and parameters. A version bump invalidates old results. Writes go to a
  temporary file, then rename.
- **No waiting:** separation keeps the original mix playing and fades stems in when ready; tempo
  markers appear progressively per chunk; parameter changes cancel and restart the running cheap
  stage of the same kind (debounced); cancellation is cooperative per chunk.
- **Results through commands:** a finished job becomes an `Edit` (for example, "add separated
  stems"), so it is undoable and logged under its job span.
- **No transition adapters:** a function that has not been ported yet is simply unavailable until
  its sub-project lands; nothing calls back into Python.

## 6. Plugins

- **Identity:** our plugins are standard CLAP plugins (`com.hai-fai.infamous.<name>`), one crate
  each under `plugins/`.
- **Trust:** first-party plugins are verified by SHA-256 against a manifest (the manifest is unsigned until distribution, sub-project 10; see the trust notes in
  `crates/adapters/plugins/src/manifest.rs`). Third-party CLAP plugins: experimental setting only (D12),
  scanned in a helper process, with a crash list that asks before reloading a plugin that was
  active during a crash.
- **Catalog states:** Available → Installed → Enabled/Disabled; uninstall returns to Available.
  Disabled hides the plugin and does not load it. Per-stem bypass is a mixer function.
  First-party plugins ship with the app; remote install is sub-project 10. Enable and disable
  exist from M1.
- **Locations:** app-managed folder (Linux `~/.local/share/infamous-audio/plugins`, macOS
  `~/Library/Application Support/infamous-audio/plugins`); optional link into `~/.clap` or
  `~/Library/Audio/Plug-Ins/CLAP` for DAW use (the link into the DAW folders is not implemented; it belongs to distribution).
- **Editors:** plugin GUIs are not hosted (plugin SDK spec D14). The app drives plugin parameters through
  its own generic panel built from CLAP parameter metadata with `ui-kit` controls; the same metadata serves
  automation and MCP. Plugin-specific displays (gain-reduction meter, curves) are app UI. A plugin editor
  for use inside a DAW is a separate, later decision.
- **Missing plugins:** a project keeps plugin id, version and state; a missing or disabled plugin
  leaves a placeholder slot that keeps its state and passes audio through. Uninstalling a plugin
  used by an open project warns.
- **Compatibility:** each plugin reads state saved by its older versions; tests include state
  fixtures from earlier releases.
- **Robustness:** plugins catch errors at the CLAP boundary and fall back to pass-through; the
  `process()` path is fuzz-tested.

## 7. Project format, settings and legacy import

```
MySong.infamous/
  project.json       versioned model (format_version)
  project.lock       single-writer lock
  audio/             imported originals (copied)
  plugin-state/      CLAP state per effect slot (<slot-id>.bin)
  cache/             derived data keyed by content hash; deletable
  exports/           user exports
```

- The domain does not know JSON; the storage adapter maps DTOs to domain types.
- Atomic saves (temporary file, then rename); autosave a few seconds after changes to
  `project.autosave.json`; crash recovery offered on next start.
- Format migrations: `format_version` plus a chain of migration functions; a fixture project per
  historical version.
- `project.lock` prevents two writers (app instances, or app and CLI); the CLI may read a locked
  project.
- Global settings in TOML (Linux `~/.config/infamous-audio/settings.toml`, macOS
  `~/Library/Application Support/infamous-audio/settings.toml`) behind `SettingsRepository`,
  changed through commands.
- Legacy import: `ProjectImporter` reads a project under `~/.infamous-audio/projects/` (stems,
  beats JSON, separation records, project settings), creates a new `.infamous` project and never
  modifies the old one. Anything not carried over is listed in an import report shown in the app
  and logged. The field mapping is specified in sub-project 4.

## 8. Testing and code quality

| Layer | Tests |
|---|---|
| `domain`, `application` | Test-first unit tests; application tested through commands and events with in-memory fakes for every port |
| `dsp` | Unit and property tests (`proptest`): no NaN or infinity, bounded output, bypass identity, identical output for any block size |
| `mir` | Golden tests against reference outputs captured from the Python implementation at tag `v0.11.0` (beat and onset F-measure, pitch cent error) on short committed clips and synthetic signals |
| `engine` | Device-less render tests; `assert_no_alloc`; stress test (24 stems, several plugins, 128-sample buffer) with `criterion` timing against the callback budget |
| `plugins/*` | `clap-validator` in CI, state fixtures from older versions, fuzz test of `process()` |
| `ui-kit` | Headless core (value mapping, step snapping, gestures, meter ballistics, theme tokens) tested without Vizia via `--no-default-features`; CSS contract tests (no literal colours in widget stylesheets); `apps/gallery` for visual review in every theme; no pixel goldens in CI (non-gating screenshot artifact only) |
| adapters | Integration tests on real files in temporary directories |
| `apps/cli` | End-to-end tests on fixture projects |
| `apps/desktop` | Startup smoke test on Linux under X11 (Xvfb) and headless Wayland (`weston --backend=headless`); deeper UI tests later via MCP diagnostics |

Code rules:

- Unit newtypes (`Db`, `Hz`, `Seconds`, `FrameCount`, `SampleRate`) instead of bare numbers.
- No `unwrap`/`expect` outside tests (clippy lint). Library crates use `thiserror`; only `apps/*`
  use `anyhow`.
- Ports injected through constructors; no global state; concrete adapters created only in
  composition roots.
- Small focused modules; doc comments on public API; clippy with warnings as errors; `rustfmt`.
- CI and pre-commit: `xtask arch-check`, `cargo-deny` (licenses, duplicates), `cargo-audit`, plus
  the existing hooks.

## 9. Transition, CI, release and milestones

- **Branches:** `design/rust-rewrite` holds specs; each sub-project uses a feature branch merged
  to `main` by PR.
- **Hard rewrite:** the Python implementation is not kept working. Python code, its CI jobs, hooks
  and packaging can be removed at any point once no Rust work needs them. Golden reference outputs
  are generated by a one-off script run against a checkout of tag `v0.11.0`, so deleting the Python
  code does not block the golden tests.
- **Versioning:** one repo version; commitizen also updates the workspace `Cargo.toml`.
- **CI:** Rust jobs on `ubuntu-latest` and `macos-latest` (fmt, clippy, tests, arch-check, deny,
  audit, clap-validator, stress test reporting only). The UI jobs need Linux GL and fontconfig
  packages plus Xvfb; the first Skia build downloads a prebuilt Skia (about 3.5 GB), so the cargo
  cache matters. Python jobs are removed together with the Python
  code.
- **Release:** Linux AppImage; macOS signed and notarized `.dmg` with every bundled `.clap` signed;
  Rust CLI binaries on GitHub Releases. Requires a paid Apple Developer account and signing
  secrets in GitHub.

| Milestone | Sub-projects | Old feature it replaces |
|---|---|---|
| M1 "Hear it" | 0 architecture, 1 engine, 2 plugin SDK + compressor, 3 ui-kit, 4 app shell (import, mixer, live compressor, logging, diagnostics MCP, legacy import) | – |
| M2 "Edit it" | 5 waveform editor, 6 tempo + live warp | web UI, WASM bridge, FastAPI |
| M3 "Script it" | 7 transcription, 9 Rust CLI + skills | Python CLI, librosa, Rubber Band dependency |
| M4 "Split it" | 8 separation (demucs-rs) | PyTorch separation helper |
| M5 "Share it" | 10 plugin distribution, third-party CLAP (experimental), 11 crash reports and usage statistics | – |

## 10. Licensing

| Component | Status | Path |
|---|---|---|
| Vizia, timestretch, Signalsmith wrappers, demucs-rs, CLAP, clack, rubato, symphonia | MIT or Apache | use |
| VST3 export | SDK MIT since VST 3.8 (Oct 2025); MIT/Apache `vst3` crate; nih-plug's `vst3-sys` is GPLv3 | VST3 export only after the plugin framework uses the MIT bindings; CLAP only until then |
| Rubber Band | GPL or commercial (£590 with attribution) | not needed if `timestretch` or Signalsmith quality suffices; buy before any GPL use |
| aubio | GPL; no public commercial license | not used; beat tracking is our own port of the librosa algorithm |
| ASIO | GPLv3 or Steinberg proprietary | Windows only; later |
| MPL-2.0 dependencies (e.g. option-ext) | file-level copyleft | allowed when unmodified (user decision 2026-10-15) |

## 11. Platform risks (Linux)

- CLAP cannot embed plugin windows on Wayland ("embed is currently not supported, use floating
  windows", `clap/ext/gui.h`). Covered by D13.
- Wayland clients cannot position their windows; plugin editors stay above the app via
  `set_transient()`, but the compositor chooses their position.
- baseview, the Vizia plugin-editor backend (not on crates.io, see D4), is believed to be X11-only on Linux; editors then
  run through XWayland and may look blurry with fractional scaling. Verification task in
  sub-project 3: confirm baseview's Wayland status and test editors on GNOME and KDE under
  Wayland with fractional scaling. The generic `ui-kit` panel is the fallback.
- The app window itself uses winit with native Wayland support; audio (PipeWire, ALSA, JACK) is
  unaffected by the display server.

## Sub-project index

| # | Sub-project | Depends on | Milestone |
|---|---|---|---|
| 0 | Architecture overview (this document) | – | M1 |
| 1 | Audio engine (starts by removing the Python implementation); see `2026-10-15-audio-engine-design.md` | 0 | M1 |
| 2 | Plugin SDK + compressor + CLAP host | 0, 1 | M1 |
| 3 | ui-kit | 0 | M1 |
| 4 | App shell | 1, 2, 3 | M1 |
| 5 | Waveform editor | 3, 4 | M2 |
| 6 | Tempo + live warp | 1 | M2 |
| 7 | Transcription | 6 | M3 |
| 8 | Stem separation | 4 | M4 |
| 9 | Rust CLI + skills | 6, 7 | M3 |
| 10 | Plugin distribution | 2, 4 | M5 |
| 11 | Crash reports and usage statistics | 4 | M5 |

The implementation plan for sub-project 0 covers the workspace skeleton: crates with the dependency
rules, `xtask arch-check`, `cargo-deny`, lint configuration, the CI matrix, the logging adapter and
the command-layer skeleton with its middleware chain (tracing, metrics) and in-memory fakes, and the
opt-in OTLP layer. Each further sub-project gets its own spec.
