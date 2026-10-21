# App Shell — Vizia desktop app, projects, undo, jobs, diagnostics MCP (sub-project 4)

**Date:** 2026-10-18 · **Branch:** `design/rust-rewrite` · **Status:** implemented; see the review
**Depends on:** sub-project 1 (engine, merged), 2 (plugin SDK and CLAP host, merged), 3 (`ui-kit`,
planned in `plans/2026-10-16-ui-kit/`, **must be merged before this plan starts**)
**Plan:** `plans/2026-10-18-app-shell/`

## Goal

The first thing a user can *hear*: a desktop app (`apps/desktop`, binary `infamous-audio-desktop`)
that opens or creates a project, imports audio files as stems without waiting, plays them through the
mixer with live meters, hosts the first-party compressor as an insert effect with live parameter
changes, undoes and redoes edits, saves and recovers projects, imports old Python projects, and
exposes diagnostics to AI tools through an MCP server. Linux and macOS.

## Scope

In: project storage and settings; undo/redo; background jobs (import, export); mixer and transport UI;
effect rack with a generic parameter panel; plugin manager UI; legacy project importer with report;
diagnostics MCP server; startup smoke tests.

Out (named so nobody builds them by accident):

- **Plugin editor windows** (overview D13). The compressor ships no Vizia editor; hosting one needs a
  CLAP `gui` extension host and the sub-project 3 editor spike result. The generic parameter panel is
  the only parameter UI in this sub-project. Follow-up spec.
- Waveform display and region editing (sub-project 5), tempo/warp (6), separation (8).
- Control commands over MCP (overview D9: diagnostics only in M1).
- Packaging (AppImage, signed `.dmg`): sub-projects 10 and release work.
- Audio device *listing*; the device is a settings-file value (`audio.device`), default = system device.
- A dropdown or text entry widget (ui-kit U15, U16): the UI uses segmented selectors and sliders.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| S1 | **One open project; `Project` is the single source of truth, `GraphSpec` is derived.** `LoadGraph(GraphSpec)` stays for the CLI and tests and becomes `Project::from_graph` (an unsaved, anonymous project) | One state, not two. The mix commands of sub-project 1 keep working unchanged |
| S2 | **Undo = snapshots of `Project`.** `History` keeps up to 200 `Project` clones (`EffectState` is an `Arc`, so clones are cheap); `BeginGesture`…`EndGesture` push one snapshot; the engine is re-synced by `load` (diffed, ramped) | The domain is small and plain data. Per-edit reverse operations are more code and more bugs for no gain at this size |
| S3 | **Undo history is in memory and not persisted** (overview non-goal). Opening or closing a project clears it. Jobs that finish become an edit (`AddStem`) and are undoable | Matches the overview, section 5 |
| S4 | **Everything the user does is a `Command`** (overview D7), including the ones new in this sub-project. Job results re-enter as `Command::JobUpdate`. The UI never calls a port | One path for undo, logging, tests and later MCP control |
| S5 | **The application runs on the process main thread** with the engine and the Vizia event loop (CLAP main-thread rule from sub-project 2, ui-kit section 6). Workers only run jobs and talk back through a channel that the 30 Hz pump drains | Hard rule, no test can catch a violation |
| S6 | **Project = folder `Name.infamous/`** as in overview section 7: `project.json` (`format_version: 1`), `project.lock`, `audio/`, `plugin-state/<slot>.bin`, `cache/`, `exports/`. Audio is copied into `audio/` by the import job (never referenced in place) | Projects stay valid when the original file moves; one folder to back up |
| S7 | **Plugin state lives in `plugin-state/<slot-id>.bin`**, not inside `project.json` | Binary blobs, large, and must survive a hand-edited JSON. `project.json` stores the effect kind (which contains the plugin id), the bypass flag and the parameter map. A plugin version is not stored in v1 (`EffectSlot` has no such field; plugins read older state themselves, sub-project 2). The file name is the slot id, and a slot id is handed out once in a session (see section 2), so a state file is never inherited by another effect. The state that is written is the **live** state of the plugin: the state of a plugin is a snapshot of a running process, so an undo restores the live state and not a historical one |
| S8 | **Saves are atomic** (temp file then rename; when the write fails the temporary file is removed and the old `project.json` stays). Autosave writes an `autosave/` folder with the project's own layout (json and plugin-state blobs) 5 s after the last change; on open, a newer autosave offers recovery. A save deletes it | Overview section 7 |
| S9 | **The lock is `std::fs::File::lock`** on `project.lock` (stable since Rust 1.89), held for the open project's lifetime. A second writer gets a typed `Locked` error; `read_only` open skips the lock | No new dependency; released by the OS on crash |
| S10 | **Settings = TOML** (`settings.toml`, overview section 7) behind `SettingsRepository`, changed through `SetSettings`. Unknown keys are kept and ignored; invalid values fall back to the default with a warning event | A hand-edited file must never stop the app from starting |
| S11 | **Jobs** run on a pool of `cores − 1` (min 1) threads; `JobRunner::submit(JobSpec) -> JobId`, `cancel`, `poll` (non-blocking). A job is a closure plus a label and a kind; progress and completion come back as `JobEvent`s | Overview section 5. Closed `JobSpec` is rejected: separation and tempo add job kinds later, and the adapter must not change for each |
| S12 | **Import never blocks.** `ImportStems(paths)` submits one job per file and returns at once; the job copies the file into `audio/`, hashes it and runs `PrepareSource`; a stem appears in the mixer when its job finishes. Opening a project re-prepares stems whose cache is missing the same way | "Users never wait" |
| S13 | **Meters and playhead come from `EngineTelemetry`** (read-only snapshot, atomics in the engine), polled by the pump at 30 Hz. The engine adapter gains per-stem and master peak values; the audio thread only does relaxed atomic max-stores | ui-kit section 6; sub-project 1 telemetry design |
| S14 | **Diagnostics MCP is a stdio server inside the CLI** (`infamous-audio mcp`), not a socket in the app. It reads what is on disk: the log files, the settings, the plugin catalog, and a **status snapshot** `status.json` that the running app rewrites atomically once per second (engine health, project name, stem count, open jobs). Tools: `logs_query`, `logs_info`, `plugins_list`, `engine_health`, `app_status`. All read-only | No listening port, no auth to design, works while the app crashes (the last snapshot and the logs remain). Control over MCP later, through a socket, in its own spec |
| S15 | **MCP on the official Rust SDK `rmcp`** (3.5.x at planning time; features `server`, `transport-io`; runs on a small `tokio` current-thread runtime in the CLI). The tool layer (`ToolSet`, Task 23) is SDK-free; a thin `ServerHandler` forwards `tools/list` and `tools/call` to it, and tool calls reach the `Application` through a channel to the main thread (the `Application` is not `Send`) | The control commands planned for later (sessions, streaming, a socket/HTTP transport) are what the SDK is for; adopting it now means the later spec only adds a transport. The seam keeps all behaviour tests SDK-independent |
| S16 | **Legacy import is a one-way copy**: `~/.infamous-audio/projects/<name>/` → new `.infamous`. It carries the audio files in the root of the old project, nothing else (`warped/` renders are derived from them and the tempo sub-project recreates them); every other artifact is listed in the `ImportReport` with the reason (tempo data waits for sub-project 6, MIDI and separation records for 7 and 8). The old project is never modified | The old mix state was kept in the browser, not on disk, so there is no mixer state to carry |
| S17 | **UI state is a headless `AppModel`** updated only from `Event`s (and from pump snapshots). Views read it through Vizia signals; every view's logic is unit-tested without a window (`--no-default-features`) | Same split as ui-kit: logic headless, thin views |
| S18 | **Windowing:** `vizia` with the winit backend in `apps/desktop` only (ui-kit U2). Native file dialogs through `rfd` (MIT/Apache-2.0); on Linux the portal backend (xdg-desktop-portal), no GTK dependency | Wayland-friendly; one dependency for open/save/choose-folder |
| S20 | **Per-project source cache** in `Name.infamous/cache/` (overview sections 5 and 7), so a copied or moved project opens instantly with its decoded audio. `cache/` is derived data: safe to delete, rebuilt in the background, and may be excluded from backups. The engine takes one `SourceOpener` at construction, so a `SwitchableSourceStore` (audio-files adapter) points at the open project's `cache/`; the session switches it through the `CacheLocation` port on open and close | Chosen by the user: easier to copy and move. Cost: about 115 MB per 5-minute stereo stem at 48 kHz inside the project folder. Cache file names (content hash, rate, decoder/resampler versions) make stale entries harmless |
| S19 | **New commands** (additions to `Command`): `NewProject`, `OpenProject`, `OpenRecovered`, `SaveProject`, `CloseProject`, `ImportStems`, `RemoveStem`, `RenameStem`, `JobUpdate`, `CancelJob`, `AddEffect`, `RemoveEffect`, `MoveEffect`, `SetEffectBypass`, `SetEffectParam`, `BeginGesture`, `EndGesture`, `Undo`, `Redo`, `ExportMix`, `GetSettings`, `SetSettings`, `ImportLegacyProject`, `Autosave`. `CommandTarget::Engine` is renamed `Session` | Closed enum, overview section 2 |

## 1. Crate layout

```
crates/domain/src/
  project.rs  project_name.rs  chain_edit.rs  settings.rs    Project, ProjectName, slot editing, AppSettings
crates/application/src/
  session/{mod,mix,effects,lifecycle,import,export}.rs        SessionHandler (was EngineHandler)
  history.rs  job_ports.rs  storage_ports.rs  settings_ports.rs  telemetry_ports.rs  legacy_ports.rs
  settings_handler.rs
crates/adapters/
  storage/        .infamous folders (incl. cache/), DTOs, atomic save, lock, autosave -> ProjectRepository
  settings/       settings.toml                                                -> SettingsRepository
  jobs/           worker pool                                                  -> JobRunner
  legacy-import/  old Python projects                                          -> LegacyImporter
  mcp/            tool mapping + stdio server + status snapshot
  audio-files/    + StemPreparer (PrepareSource wrapper)
  engine/         + peak telemetry                                             -> EngineTelemetry
apps/desktop/     Vizia app + composition root (headless view-model modules behind --no-default-features)
apps/cli/         + `mcp` subcommand
```

Dependency rules are unchanged: `adapters/*` never depend on each other, only on `application`, `domain`
and external crates (`arch-check` enforces it). `apps/desktop` and `apps/cli` wire them.

## 2. The session and its commands

```
UI event ─▶ Command ─▶ SessionHandler ─┬─ edits Project (domain, validated)
                                       ├─ pushes a History snapshot (state-changing commands)
                                       ├─ AudioEngine.load / set_mix / set_effect_param
                                       ├─ ProjectRepository (open, save, autosave)
                                       └─ JobRunner (import, export)
pump (30 Hz, main thread): JobRunner.poll ─▶ Command::JobUpdate ; EngineTelemetry ─▶ AppModel ;
                           NativeEngine.poll ─▶ events ; autosave timer ─▶ Command::Autosave ;
                           status.json writer
```

- A command that fails changes nothing: edits are applied to a clone and committed after the engine
  accepted them (as `EngineHandler::update_mix` does today).
- Dirty flag: set by every state-changing command, cleared by `SaveProject`/`OpenProject`/`NewProject`.
  `Event::DirtyChanged(bool)` carries it.
- Slot ids and stem ids come from counters stored in the project (`next_stem_id`, `next_slot_id`) so ids
  are never reused after a removal and survive save/load. The counters of a session are monotonic: an
  undo restores an older snapshot of the project, but it never lowers the counters, so an id that was
  handed out once is never handed out again (the state of a plugin lives in `plugin-state/<slot-id>.bin`,
  so a reused id would hand one effect the state file of another).
- A plugin slot whose plugin is missing or disabled keeps `plugin id`, `version`, params and state and
  passes audio through (sub-project 2 D4); the rack shows it as "missing" with its id.

## 3. Project file format v1

```json
{
  "format_version": 1,
  "app_version": "0.11.0",
  "name": "MySong",
  "sample_rate": 48000,
  "mono_pan_compensation": true,
  "next_stem_id": 3, "next_slot_id": 5,
  "loop": { "start": 0, "end": 480000 },
  "master": { "safety_limiter": true, "ceiling_db": -1.0, "slots": [] },
  "stems": [{
    "id": 1, "name": "kick", "audio": "audio/kick.wav", "content_hash": "…",
    "mix": { "trim_db": 0.0, "fader_db": -3.0, "pan": 0.0, "mute": false, "solo": false, "polarity_inverted": false },
    "input_slots": [], "insert_slots": [{
      "id": 4, "kind": "clap:com.hai-fai.infamous.compressor", "bypassed": false,
      "params": { "Threshold": 0.6 }, "state_file": "plugin-state/4.bin"
    }]
  }]
}
```

Unknown `format_version` greater than 1 is a typed error that names the version and the app that wrote
it. Missing optional fields take defaults. `loop` frames are at `sample_rate`.

A plugin's parameter values are stored **in the plugin's own units as the engine reports them**: for a
CLAP plugin that is the *normalized* value the host sees (0…1), because nice_plug reports every
parameter to the host normalized and keeps the plain value (for example `-18.0 dB`) in the
parameter's text. The file therefore holds `0.6` for a Threshold of `-18.0 dB` in a −60…0 dB range.

The project folder holds that file and everything that belongs to it:

```
Song.infamous/
  project.json      the file above
  project.lock      held while the project is open for writing
  audio/            the imported originals
  cache/            the decoded audio at the project rate (derived, safe to delete)
  plugin-state/     the state of every effect, one file per slot
  exports/          the exported mixes
  autosave/         the layout above, only while unsaved work exists
```

The autosave is a folder and not a single file, because the state of an effect lives in its own
blob: the autosave must carry the live state too, or a recovery would restore the mix of an older
project. On open, an autosave that is newer than `project.json` is offered for recovery; a save
replaces the project and deletes the autosave.

Every path a project file names is resolved inside the folder the file lives in: a `..`, an
absolute path or a symlink that leaves the folder is a typed error that names the offending name,
and nothing outside the folder is read or written. A file of a newer format is refused before any
other field of it is read; a damaged file is refused with the name of the file, and nothing is
changed.

## 4. UI

One window, three regions, dark theme by default (`--light` and a settings toggle):

```
┌ toolbar: New Open Save | Import Export | Undo Redo | Plugins ⚙ ───────────────┐
│ transport: ◀◀ ▶/⏸  position  [seek slider]  loop on/off          dsp 12 % ●  │
├───────────────────────────────────────────────────────────────────────────────┤
│ mixer: one strip per stem (name, meter, fader, pan, mute, solo, M ▾ effects)  │
│        master strip (limiter toggle, meter)                                   │
├───────────────────────────────────────────────────────────────────────────────┤
│ rack panel (selected stem): effect slots, add effect, bypass, remove,         │
│                             generic parameter panel of the selected slot      │
└ status bar: job progress, last error, project name + dirty marker ────────────┘
```

Secondary screens (modal panels inside the window, not new OS windows): plugin manager, project
dialogs (new, open, recents, crash recovery), legacy import (path chooser, report), settings.

Keyboard: Space play/pause, Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z redo, Ctrl/Cmd+S save, Ctrl/Cmd+O open,
Ctrl/Cmd+I import.

## 5. Failure behaviour

| Situation | Behaviour |
|---|---|
| Import of an unsupported or corrupt file | the job fails; status bar shows the file name and reason; the copy in `audio/` is removed; the project is unchanged |
| Project folder locked by another instance | open fails with `Locked`; UI offers "open read-only" |
| `project.json` unreadable / newer format | typed error with the path; nothing is changed; autosave file is never overwritten by a failed open |
| Disk full during save | the temp file is removed, the old `project.json` stays, the dirty flag stays set |
| Crash during work | next open of that project finds an `autosave/` folder newer than `project.json` and offers recovery or discard |
| Missing cache | rebuilt by background jobs; stems appear as they finish |
| Missing plugin | placeholder slot, "missing" badge, state kept (sub-project 2 D4) |
| Device lost | engine events (sub-project 1) become a status bar message; playback continues on the default device |
| Close with unsaved changes | confirm dialog: Save, Discard, Cancel |
| Autosave fails | warning event + status bar message, retried at the next change; never blocks editing |

## 6. Testing

| Area | Tests |
|---|---|
| domain | unit tests: name validation, id counters, slot limits, `graph()` skips unprepared stems, `from_graph` round trip |
| application | through commands and events with fakes: undo/redo/gesture coalescing, failed command changes nothing, lifecycle with `FakeProjectRepository`, jobs with `FakeJobRunner`, settings |
| storage | real temp dirs: round trip, atomic save under a failing writer, lock contention, autosave and recovery, newer-format rejection, path traversal in stem names |
| settings | round trip, unknown keys kept, invalid values fall back |
| jobs | ordering, cancel before and during a run, progress, panic in a job becomes `Failed` |
| legacy-import | fixture old project (committed, small) → project + report; old project unchanged (hash check) |
| mcp | tool mapping unit tests; a stdio end-to-end test spawning the CLI |
| engine | peak telemetry on a rendered tone; `assert_no_alloc` still green |
| desktop | headless: `AppModel`, `Pump`, bindings; startup smoke test under Xvfb and headless Wayland (`--smoke-test` closes after 2 s) with the fake audio backend |

## 7. Order of work

Phases A (0–1 preparation) · B (2–5 domain) · C (6–14 application) · D (15–16 engine) ·
E (17–24 adapters, MCP) · F (25–36 desktop) · G (37 docs and review). The plan README has the
task table and the dependency notes.

## Decisions needing the user

1. **MCP shape (S14).** Diagnostics reads files plus a status snapshot instead of talking to the running
   app. Alternative: a local socket in the app. This plan takes the file approach because it needs no
   port, no auth and survives a crash.
2. **Plugin editor windows are out (scope).** Confirm they get their own sub-project spec.
3. **`rmcp` pulls in `tokio` (S15)** for the CLI's `mcp` subcommand only; Task 1 checks both licences and the dependency count before anything depends on them.
