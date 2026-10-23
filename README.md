# infamous-audio

A native audio workstation for band recordings: tempo alignment, stem separation and
audio-to-MIDI, built around a real-time engine in Rust. Work in progress (hard rewrite of the
Python version).

- Design: `docs/superpowers/specs/`
- Plans: `docs/superpowers/plans/`
- Last Python version: tag `v0.11.0`

## Development

```sh
mise install            # toolchain and tools
mise run rs-check       # fmt, clippy, tests, architecture rules, licence policy
infamous-audio logs settings   # (cargo run -p infamous-cli -- logs settings)
```

The Claude Code skills in `skills/` still describe the v0.11.0 commands and are updated in
sub-project 9.

## Run the desktop app

```sh
cargo run -p infamous-desktop                          # the real audio device
cargo run -p infamous-desktop -- --fake-audio         # a silent fake device (no sound card)
cargo run -p infamous-desktop -- --data-dir /tmp/ia    # keep the app's own files below one folder
```

The window opens in the dark theme; `--light` starts in the light theme, `--project <folder>`
opens a project at start.

Keyboard: Space play/pause, Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z redo, Ctrl/Cmd+S save,
Ctrl/Cmd+O open, Ctrl/Cmd+I import, Ctrl/Cmd+N new, Ctrl/Cmd+E export, Ctrl/Cmd+, settings.

## Projects

A project is a folder `Name.infamous/`:

```
Song.infamous/
  project.json      the project itself: format_version 2 (old v1 files still open)
  project.lock      held while the project is open for writing
  audio/            the imported originals, copied in
  cache/            the decoded audio at the project rate, and the .peaks waveforms (derived)
  plugin-state/     the state of every effect, one file per slot
  exports/          the exported mixes and region exports
  autosave/         the unsaved work, only while it exists
```

- **Import** copies the files into `audio/`, so the project stays valid when the original moves
  away. The copy and the decode run as a background job: the stem appears in the mixer when
  its job finishes.
- **Save** writes `project.json` atomically (a temporary file and a rename). A failed save
  keeps the old file and leaves the project dirty.
- **Autosave** writes the `autosave/` folder five seconds after the last change. After a crash
  the next open of that project finds an autosave that is newer than `project.json` and offers
  to recover it; saving deletes the autosave.
- **A second instance** on the same project gets a "locked" error and may open it read-only.
- `cache/` is derived data: it may be deleted (the stems are decoded again in the
  background, the waveforms are rebuilt from them) and left out of a backup. Copying a
  project folder carries its decoded audio along.

## Waveforms and regions

The bottom area of the window has two tabs — **Editor** and **Rack** — and the Editor tab
is the one that opens. It shows the time ruler, the region bar, one waveform lane per stem
and the playhead. The mixer stays on top; the editor zooms and scrolls on its own.

**Regions** are markers over the timeline — named, coloured spans. They never change the
audio; they mark sections to practise, loop and export.

- **Create** one by dragging on empty space in the region bar; **move** it by dragging its
  body; **resize** it by dragging its left or right edge. Every drag is one undo step, and
  **Esc** cancels a drag mid-way, exactly as it was.
- **Click** a region to select it and jump to its start; **double-click** it to loop it
  (the same as the ⟲ button in the region strip); **Delete** removes the selected region.
- Dragging on the ruler sets a free loop range; clicking the ruler seeks. The wheel scrolls
  the timeline, Ctrl/Cmd+wheel zooms around the pointer, **Fit** shows everything, and
  **Follow** pages the view when the playhead leaves it.
- The **region strip** below the lanes edits the selected region: its name, its colour,
  the ⟲ loop button (which sets the transport loop for practice), the stems its export
  renders (nothing ticked means all stems), **Export…** and delete.
- **Export a region** as one **Mixdown** or as one file per **Stems**, repeated 1–16
  times — the repetitions render in one continuous take, so effect tails carry across the
  joins like a played loop. The file format can be chosen in the dialog; finalise mode,
  loudness target and ceiling stay your export settings. Files land in the project's
  `exports/` folder; a name that is taken gets `-2`, `-3`, …
- **Rename a stem** by double-clicking its name — in the lane header or on the mixer
  strip. Enter commits, Esc cancels.

Waveforms come from small peak files the app keeps in the project's `cache/` folder
(`cache/<key>.peaks`). They are derived data: deleting `cache/` is safe, the waveforms are
rebuilt in the background the next time the project opens.

*(How this is verified: the whole flow — import, peaks, region create/rename/move, loop,
export with repetitions, save/reopen — is driven through the real adapters by the headless
walk test `a_region_is_marked_looped_exported_and_survives_a_reopen`
(`apps/desktop/tests/headless.rs`); the gesture wiring is covered by the `gui-tests`
suites; and the window itself was looked at on a live Wayland session in both themes
(Tasks 19–21) and re-checked once in Task 22 — Editor tab the default, clean exit on
Wayland, dark theme. No
pointer-injection tool exists in the review environment, so no manual click-through of the
drags happened — what a hand could not click was verified through those test suites.)*

## Plugins

The **Plugins** screen of the toolbar lists every plugin the catalogue knows, with its status:

- **Install** and **Uninstall** a plugin that ships with the app (the first-party Infamous
  Compressor). The uninstall asks a second time.
- **Enable** and **Disable** an installed plugin. A plugin that was active when the app last
  crashed stays disabled until it is enabled again ("Enable anyway").
- **Rescan** looks in the plugin folders again.

Third-party CLAP plugins are **experimental**: they are loaded only when the switch in
*Settings → Plugins* is on, or when the app is started with `--allow-third-party`. A plugin
that is missing keeps its slot: the rack shows it as "missing" and the project still saves.

## Importing old projects

The Python version (tag `v0.11.0`) kept its projects in `~/.infamous-audio/projects/<name>/`.
**More… → Import old project…** in the toolbar opens the import screen: choose the old folder,
choose where the new `.infamous` folder goes, pick the sample rate and start.

The import is a one-way copy: the audio is carried over (from `stems/` and from the root of the
old folder), and everything else is listed in the import report with the reason it was left
behind — the tempo data waits for the tempo sub-project, the MIDI and separation records for
theirs. **Regions come along**: the old `regions.json` is converted against `beats.json`
(when it holds real beat times) or against each region's saved anchor times, into regions in
frames; a region with no tempo data at all is left behind with the reason in the report.
The old project is never modified.

## Diagnostics for AI tools (MCP)

The command line speaks the Model Context Protocol over stdio and serves **read-only**
diagnostics. The `infamous-audio` binary has to be on the `PATH`
(`cargo install --path apps/cli` puts it there):

```sh
# Claude Code
claude mcp add infamous-audio -- infamous-audio mcp
# generic stdio configuration
{ "command": "infamous-audio", "args": ["mcp"] }
```

| Tool | What it answers |
|---|---|
| `logs_query` | the stored log records, filtered by level, time, target, text or command id |
| `logs_info` | where the logs are written and at which level |
| `plugins_list` | the known CLAP plugins with their status |
| `engine_health` | DSP load, xruns, underruns, sample rate and buffer size |
| `app_status` | whether the app is running, which project is open, unsaved changes and running jobs |

The tools read the log files and the `status.json` that the running app rewrites once per
second, so they work while the app is closed or has crashed: `app_status` then reports
`running: false`. The server reads the platform's own log folder and status file;
`--log-dir` and `--status-file` point it elsewhere (for an app that was started with
`--data-dir`).

Example prompt: "Why did the audio drop out five minutes ago?" — `logs_query` with
`since_minutes: 5` answers it from the log files, `engine_health` from the last snapshot.
