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
  generic floating-window path in v1 — no editor backend. The committed route is a whole-workspace
  pin to one immutable Vizia git revision plus one `allow-git` entry; it is left to the
  "Plugin GUIs" follow-up and is gated on a real compile and a live-host test.
- **Vizia comes from our fork, on a branch.** `vizia` and `vizia_core` are git dependencies on
  `Hai-Fai-Solutions/vizia`, branch `fix/arc-track-rendering`. The branch is the commit the
  crates.io `0.4.0` release was cut from plus two patches: `ArcTrack`'s centred mode passed the
  value's own absolute angle to `arc_to` where a *sweep* is expected, so the lower half of a
  bipolar dial drew a wildly wrong arc; and the background track was stroked with `useCenter`
  set, so its two radial edges showed as a wedge across the knob. The first patch and its six
  tests live in the fork's branch.
  Rules for touching it:
  - The branch is based on the **release** commit, not on upstream `main`, so `skia-bindings`
    stays at `0.93.1` and its prebuilt Skia still downloads. Upstream `main` pulls
    `skia-bindings 0.99.0`, whose feature set has no matching prebuilt release: the download
    404s and the whole of Skia is compiled from source, which the 45 minute CI budget would not
    survive. Moving to `main` is a separate, deliberate decision.
  - `Cargo.lock` records the exact commit, so a build is reproducible until someone runs
    `cargo update`. The manifest names the **branch** so the patch flows when the branch moves;
    pin `rev` instead if that should not be possible.
  - Every `vizia*` crate must come from the same source. Nothing else in the tree depends on
    Vizia, so Cargo unifies all nine of them onto the one git source by itself and no
    `[patch.crates-io]` line is needed. A second copy would break the widget types the app and
    the editors share, and `skia-bindings`' `links = "skia"` forbids it outright.
  - `deny.toml` allows the source explicitly (`[sources] allow-git`), and cargo fetches git
    dependencies with the git CLI (`[net] git-fetch-with-cli`) so a developer's own credential
    helpers and `url.*.insteadOf` rewrites apply. In CI the URL is plain HTTPS and anonymous.
  - The fork carries **only** the arc patch. The `modify_timer` busy-loop is *not* patched
    there: decision D3 chose a guard and a scheduler over a vendored fix, and the upstream
    report is still an unfiled draft.

## App shell

The desktop app is `apps/desktop` (binary `infamous-audio-desktop`), the command line is
`apps/cli` (binary `infamous-audio`). Design:
`docs/superpowers/specs/2026-10-18-app-shell-design.md`.

| Crate | Content |
|---|---|
| `adapters/storage` | the `.infamous` folders (incl. `cache/`), the `project.json` format, the atomic save, the lock and the autosave -> `ProjectRepository` |
| `adapters/settings` | `settings.toml` -> `SettingsRepository` |
| `adapters/jobs` | the worker pool -> `JobRunner` |
| `adapters/legacy-import` | the old Python projects -> `LegacyImporter` |
| `adapters/mcp` | the tool mapping, the stdio server and the status snapshot |
| `apps/desktop` | the Vizia app and the composition root (the view-model modules build and test without the `gui` feature) |

### The main thread

**The process main thread owns the `Application`, the `NativeEngine` (and with it every hosted
CLAP plugin instance) and the Vizia event loop.** Only job closures run on other threads: they
receive owned data and `Send` handles and return owned results through `JobRunner::poll`, which
the 30 Hz pump drains. The `Runtime` of the composition root is `!Send` on purpose (it holds an
`Rc`) and a compile-fail doc test pins that.

**No test can catch a violation** of this rule, so it is a hard rule: read
`apps/desktop/src/bootstrap.rs`, `apps/desktop/src/pump.rs` and
`crates/adapters/engine/src/clap/control.rs` before moving anything off the main thread.

### The data flow

```
UI event ─▶ Command ─▶ SessionHandler ─┬─ edits Project (domain, validated)
                                       ├─ pushes a History snapshot (state-changing commands)
                                       ├─ AudioEngine.load / forget_graph / set_mix / set_effect_param
                                       ├─ ProjectRepository (open, save, autosave)
                                       └─ JobRunner (import, export)
pump (30 Hz, main thread): JobRunner.poll ─▶ Command::JobUpdate ; EngineTelemetry ─▶ AppModel ;
                           NativeEngine.poll ─▶ events ; autosave timer ─▶ Command::Autosave ;
                           the status file and the autosave are armed, not written
writer thread: the status file and the autosave copy — the `fsync` may take seconds
```

A command that fails changes nothing: the edit is applied to a clone and committed after the
engine accepted it. The dirty flag is set by every state-changing command and cleared by
`SaveProject`, `OpenProject` and `NewProject`.

### The project folder

A project is a folder `Name.infamous/`:

```
Song.infamous/
  project.json      the project itself: format_version 2 (v1 is still read)
  project.lock      held while the project is open for writing
  audio/            the imported originals, copied in
  cache/            the decoded audio at the project rate, and the .peaks waveforms (derived)
  plugin-state/     the state of every effect, one file per slot
  exports/          the exported mixes and region exports
  autosave/         the layout above, only while unsaved work exists
```

`project.json` carries `format_version: 2` (sub-project 5 added `regions` and
`next_region_id`; a v1 file reads fine and is written back as v2). A file of a **newer**
format is refused before any
other field of it is read, with a typed error that names the version; a missing optional field
takes its default. Every path a project file names is resolved inside the folder: a `..`, an
absolute path or a symlink that leaves the folder is a typed error, and nothing outside is read
or written. The folders of the project — `audio/`, `cache/` and `autosave/` — are checked the
same way: a folder that points out of the project is refused, and a folder that is a symlink is
never followed, not even one that points inside the project. A folder that is not there yet is
created inside the project.

`cache/` is derived data: it may be deleted (the stems are decoded again in the background, the
waveforms are rebuilt from it) and
left out of a backup. Everything else belongs to the project, so **copying a project folder
carries its decoded audio along** — the copy opens instantly and is complete on its own.

The autosave is a folder and not a file, because the state of an effect lives in its own blob:
the autosave must carry the live state too, or a recovery would restore the mix of an older
project. On open, an autosave that is newer than `project.json` is offered for recovery; a save
replaces the project and deletes the autosave.

### Where files live

| What | Linux | macOS |
|---|---|---|
| settings | `~/.config/infamous-audio/settings.toml` | `~/Library/Application Support/infamous-audio/settings.toml` |
| logs | `~/.local/state/infamous-audio/logs` | `~/Library/Logs/infamous-audio` |
| status snapshot | `~/.local/state/infamous-audio/status.json` | `~/Library/Application Support/infamous-audio/status.json` |
| plugin crash ledger | `~/.config/infamous-audio/plugins-state.json` | `~/Library/Application Support/infamous-audio/plugins-state.json` |
| installed plugins | `~/.local/share/infamous-audio/plugins` | `~/Library/Application Support/infamous-audio/plugins` |

On Linux `XDG_CONFIG_HOME` and `XDG_STATE_HOME` override the config and the state folders and
`XDG_DATA_HOME` the folder of the installed plugins (only when they are absolute); macOS ignores
them and uses its own library folders. The app and the CLI share the plugin ledger and the
installed plugins, so a plugin the CLI installed is visible in the app.
The desktop app's `--data-dir` puts the app's **own** files (settings, logs, status snapshot)
below one folder instead (what the tests and the CI smoke test use); the plugin crash ledger
and the installed plugins stay where the platform says, because the CLI shares them with the
app — a plugin that was enabled must still be enabled after a restart, and both binaries must
see the same crash suspects. The bundled first-party plugins live next to the executable, in
`plugins/`.

## Waveform editor

Milestone "Edit it", first half (sub-project 5): every stem shows as a waveform, named
regions mark sections of the timeline, a region loops for practice and exports as a
mixdown or as stems. **The audio itself is never edited** — regions are markers over the
timeline. Design: `docs/superpowers/specs/2026-10-20-waveform-editor-design.md`; the
review: `docs/superpowers/reviews/2026-10-20-subproject-5-waveform-editor-review.md`.

### The waveform pipeline

```
stem ready (import / prepare / open)
  └─ peaks job (worker thread): PeakStore::peaks(cache_dir, key)
        ├─ file valid? load it : decode cache/<key> → PeakBuilder → write cache/<key>.peaks
        └─ Event::PeaksReady { key: CacheKey, peaks: Arc<PeakPyramid> }
pump (30 Hz): events → AppModel (waveforms keyed by CacheKey) → the lane's Waveform view
```

- A peaks job starts whenever a stem becomes ready — after an import, a prepare (reopen) —
  and builds only on job threads; it owns its store, folder and key, so nothing touches the
  audio thread. `Arc<PeakPyramid>` is immutable and crosses threads without a lock.
- `PeakStore::peaks` returns an owned `PeakPyramid`; the peaks job wraps it in the `Arc`
  that `Event::PeaksReady` hands to the UI, so downstream there are no locks and no copies.
  (Spec section 4's sentence "`PeakStore::load` returns `Arc<PeakPyramid>`" describes that
  end state; the port itself is named `peaks` and returns the owned pyramid — reconciled by
  the sub-project 5 review.)
- **The UI keys waveforms by `CacheKey`, not by `StemId`.** The waveform is a property of
  the decoded cache entry (the audio content at the project rate), not of the mixer slot:
  two stems that share a file share one cache entry and one peaks file, and one job
  (deduplicated by key). And because the key — not the slot — is the identity, an **undo
  that brings a stem back finds its waveform again** in the model, and a rebuilt project
  reloads from `cache/<key>.peaks` without decoding the audio. Keyed by `StemId`, every
  remove/undo or rebuild would show "preparing…" again, or worse, a stale waveform under a
  reused slot.
- A missing, truncated or foreign `.peaks` file is treated as **missing** and rebuilt in
  the background — never an error dialog (the header's lengths and counts are checked with
  checked arithmetic before anything is allocated; files over 64 MiB are refused).

### Regions

Regions are **project data that never reach the engine**: playback always follows the
mixer; a region's stem set selects stems for export only. Every region change is a
`Command` with undo, through the same clone-edit-commit path as the mixer (a failed
command leaves project, history, engine and dirty flag untouched). A drag is one gesture —
`BeginGesture … EndGesture` — and therefore **one undo step**; Esc mid-drag sends
`CancelGesture`, which restores the project from before the gesture and records nothing.
Region ids come from the project's counter, only ever grow, and are never reused. Regions
may overlap (sorted by start, then id); a region past the end of the project is kept, drawn
dimmed, and exports silence there. The region *selection* and the *viewport* are UI state
in the desktop `AppModel` — never saved, never undone.

### `ui-kit::timeline` versus `ui-kit::gui`

The timeline comes in the same split as the rest of the kit:

- `crates/ui-kit/src/timeline/` — the **headless** model: `Viewport` (zoom, scroll, fit,
  clamps), the level choice for the waveform, ruler tick steps, region hit testing and row
  stacking, the timeline's input state machines. Pure functions and values, tested without
  Vizia (`cargo test -p infamous-ui-kit --no-default-features`).
- `crates/ui-kit/src/gui/` — the Vizia **views**: `Waveform`, `Ruler`, `RegionBar`,
  `Playhead`, `TextField`, drawn from that model and tested with
  `infamous_ui_kit::gui::testing::Harness`.

The rule that keeps ui-kit reusable (spec W8, layer table above): **ui-kit takes frames,
slices and closures — plain keys, never domain types.** No `Region`, no `StemId`, no
`CacheKey`, no `PeakPyramid` crosses into the kit; the desktop app maps domain values to
frame ranges, `(i16, i16)` peak slices and plain string/u32 keys and back. Colours come
from theme tokens only (`--ui-wave`, `--ui-wave-dim`, the region palette
`--ui-region-0` … `--ui-region-7`).

### The project folder (sub-project 5 additions)

- `project.json` is **format 2**: it adds `regions` and `next_region_id`; v1 files still
  read (with no regions) and are written back as v2. A region that breaks a rule on load
  (end ≤ start, duplicate id, counter not above the ids) makes the file damaged, as for
  stems.
- `cache/` now also holds **`<key>.peaks`** files — derived data like the decoded audio
  beside them: safe to delete, rebuilt in the background, fine to leave out of a backup.
- `exports/` receives the **region exports** (`<project>-<region-slug>.wav`, plus
  `…-<stem-slug>.wav` for stem exports; a taken name gets `-2`, `-3`, … — names come from
  `ProjectRepository::export_path` only, a slug of user text, so an old project's names are
  data and never paths).
- Legacy import converts the old `regions.json` against `beats.json` (or the regions'
  anchor seconds) into regions in frames; a region with no tempo data at all is left behind
  with a report line.
