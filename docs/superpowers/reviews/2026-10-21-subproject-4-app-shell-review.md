# Sub-project 4 (app shell) — review

**Date:** 2026-10-21 · **Branch:** `feat/app-shell` · **Scope:** `design/rust-rewrite..feat/app-shell`
**Reviewers:** four independent reviewers (fresh context, none of them wrote the code under review) —
correctness and safety, real time and threads, the user interface, and the diagnostics MCP server —
plus the orchestrator's own pass.
**Plan:** `plans/2026-10-18-app-shell/` · **Spec:** `specs/2026-10-18-app-shell-design.md`

**Verdict:** the sub-project is implemented and every blocking finding is fixed. Six blocking defects
were found; all six are fixed with regression tests. Fourteen should-fix findings are fixed or
recorded as follow-ups below. The remaining notes are either improvements or defects that live
outside this repository (the Vizia fork).

---

## 1. What was reviewed

The branch adds the app shell: a desktop application (`apps/desktop`), the `Project` model and the
session handler in the application layer, five new adapters (storage, settings, jobs, legacy-import,
mcp) and the diagnostics MCP server. The diff is ~42,500 lines across 153 files.

The review was split into four scopes, each given the branch diff, `shared-constraints.md` and the
spec:

| Scope | Focus | Review focus items |
|---|---|---|
| A — correctness and safety | the data path: the project folder, the settings file, the jobs, the import, the lifecycle | 1–8 |
| B — real time and threads | the main-thread rule, the audio thread, the pump, the job pool, the graph diff | 9 |
| C — the user interface | the app was driven and the walkthrough was performed | the whole UI |
| D — the diagnostics MCP server | the protocol, the read-only guarantee, the hostile inputs | 10 |

The reviewers wrote their own probes (a scratch crate outside the repository, throwaway scripts, a
private dbus session with a stub file-chooser portal, XTEST pointer injection under X11) rather than
reading the code alone.

## 2. Blocking findings — all fixed

### A1 — Two concurrent imports of the same file name corrupt each other's audio — **fixed** (`72fc7a2`)

*Where:* `crates/adapters/audio-files/src/importer.rs` (`copy_atomically`, `safe_audio_name`).
*What happens:* the temporary file name was derived from the target name only (`<name>.importing`),
and "is this name taken?" (`.exists()`) was not atomic with the copy. Two jobs that picked the same
name wrote into the same temporary inode: the first `rename` published it, the second failed with
`ENOENT`, and the loser's error path then ran `remove_file` on the target — **deleting the winner's
published file**. The project recorded the first stem with the first stem's content hash, while the
file on disk held the second import's bytes, so the cache key no longer matched its content.
*Trigger:* `ImportStems(vec!["/a/kick.wav", "/b/kick.wav"])` — the pool runs `cores−1` workers, so
they run concurrently. Reproduced 20/20 times.
*Fix:* the name is now *reserved* with a claim file created `create_new` (`O_EXCL`), the temporary
name carries the pid and a counter, and the error path only removes a file whose device and inode
still match the one this import published.

### A2 — A symlinked `audio/`, `cache/` or `autosave/` folder lets the app write outside the project — **fixed** (`e54f1b1`)

*Where:* `crates/adapters/storage/src/repository.rs` (`audio_dir`, `cache_dir`, the autosave path).
*What happens:* the containment check (`resolve_inside`) was applied to *file* names, never to the
three *directories* the adapter hands out. A project whose `audio/` was a symlink to `/tmp/elsewhere`
had its imported audio written outside the project folder, and the project referenced
`audio/kick.wav`, which resolved through the link. The autosave was checked against *itself* as the
root, so it could not catch the escape either.
*Trigger:* `rm -r Song.infamous/audio && ln -s /tmp/elsewhere Song.infamous/audio`, then import.
*Fix:* the three directories go through the same containment check as the file paths; a directory that
leaves the project is refused with `StorageError::Escapes`; the autosave is checked against the
project root. The importer refuses a symlinked folder itself and surfaces the refusal as a failed
import naming the file.

### B1 — Opening a second project keeps the first project's plugin instances — **fixed** (`2535e81`)

*Where:* `crates/adapters/engine/src/engine.rs` (`same_slot`), `crates/application/src/session/lifecycle.rs`
(`install`).
*What happens:* a plugin slot counts as "the same chain" when its id, kind and bypass flag match (its
values are ignored, by design — Task 16). Slot and stem ids are per-project counters that all start
at 1, so two projects collide by default, and the engine was never told that the running graph belongs
to a *different* project. Opening project B therefore kept project A's **running** CLAP instance: B
played with A's parameter values and A's plugin state, the rack showed A's values, and the next save
wrote A's state into B.
*Trigger:* open A, add a compressor, change a parameter, save; open B with a compressor.
*Fix:* the `AudioEngine` port gained `forget_graph`, which drops the running chains (destroying the
old instances on the main thread) while keeping the device open; the session calls it before loading
a different project. Undo, redo and live parameter edits are untouched, so Task 16's rule still holds.

### C1 — The settings panel's Apply and Cancel cannot be clicked — **fixed** (`a669b22`)

*Where:* `apps/desktop/src/ui/settings.rs`, `apps/desktop/assets/shell.css`.
*What happens:* the Apply/Cancel row is drawn at the bottom of the panel, but the **hit test**
resolved the click to the overflowing content of the scroll area above it — clicking "Apply" pressed
"Choose folder…" and opened the file chooser. No `SetSettings` command was ever sent, so a setting
could not be persisted from the UI.
*Trigger:* `Ctrl+,` → toggle a setting (the panel scrolls) → click Apply.
*Fix:* the scrim of a modal panel is no longer a pointer target while the panel is closed; the rule
lives in the stylesheet (hidden and click-through until `panel-scrim-open`).

### C2 — After using Import, its action is re-run by every later click and keystroke — **fixed** (`8869d72`)

*Where:* `apps/desktop/src/ui/mod.rs` (`run_action` → `import_stems`), the focus handling.
*What happens:* the Import button kept the keyboard focus after the chooser returned, so every later
click (even on *New* or *Export*) and every Space press **re-ran the import**: the chooser opened
again and the files were imported again — in one session the project grew from 4 to 47 stems, and the
other toolbar buttons stopped working entirely.
*Trigger:* Import → pick files → then click *New* or press Space.
*Fix:* the keyboard belongs to the focused widget; a dialog takes it with it and gives it back
afterwards.

### C3 — The rack offers no effects, so no plugin can be added — **fixed** (`e0f669d`, `f5ec37c`)

*Where:* `apps/desktop/src/ui/rack.rs` (the rack header), `apps/desktop/src/ui/mod.rs`.
*What happens:* the model only learned the catalogue's plugins when the **plugin manager** was
opened, so the rack header showed only "Master" — there was no "+ Infamous Compressor" button, and
`AddEffect` could never be sent. The milestone's headline feature was unreachable through the UI
even though the command path worked (the headless test drives the commands directly).
*Trigger:* install and enable the compressor, close the plugin manager, look at the rack.
*Fix:* two defects, both found by running the app. **The app never asked the catalogue** — the
model learned the plugins only when the plugin manager was opened, so the rack offered nothing on any
fresh start; the app now asks at start-up. And **the window was never redrawn** when the heartbeat
changed the views: Vizia only draws when something is in the window's redraw list, and the heartbeat
never asked for one, so the new state stayed invisible until the user clicked something. The header's
rule now lives in the headless module (`crate::rack::rack_header`), so the window and the tests read
the same thing.

## 3. Should-fix findings — fixed or recorded

| # | Finding | Where | Status |
|---|---|---|---|
| A3 | The audio of a removed stem was deleted while an undo (or a crash recovery) could still bring that stem back — a failed open deleted the file while the history still held the stem. | `session/import.rs` (`forget_removed_audio`) | **fixed** (`15a94a5`) — the stale audio is deleted only after the open/create succeeded and the history was cleared. |
| A4 | "Discard" left the autosave in the folder, so the discarded work was offered for recovery again on every later open. | `session/lifecycle.rs`, `storage/repository.rs` | **fixed** (`3ecb084`) — a new `ProjectRepository::discard_autosave` and `Command::DiscardAutosave`; the session discards on discard, the desktop's "Keep saved version" does the same. |
| A5 | A read-only open of the folder that is already open released the app's own write lock. | `storage/repository.rs` (`open`) | **fixed** (`0570ba4`) — a read-only open of the open folder keeps that folder's lock (a separate flag records that it may not be written); a read-only open of ANOTHER folder takes no lock, as before. |
| A6 | A read-only open created `cache/` in the project folder, and failed outright when the folder could not be written. | `storage/repository.rs` (`cache_dir`), `session/lifecycle.rs` (`install`) | **fixed** (`f6e7977`) — a read-only project gets no cache and the open never fails on a cache error. See follow-up **F11** for the consequence. |
| A7 | The recovery offer was decided by an mtime comparison, so an autosave written in the same timestamp tick as the save was silently never offered. | `storage/repository.rs` (`newer_autosave`) | **fixed** (`9337052`) — the offer is decided by content (the json and the plugin-state blobs). |
| A8 | The state blobs were read before the format limits were checked, so a crafted `project.json` could make the app read gigabytes before it refused. | `storage/convert.rs` (`from_file`) | **fixed** (`06b7636`) — the DTO's counts and ids are validated in one cheap pass before a blob is loaded. |
| B2 | The job pool could hang the process at exit: the worker checked the shutdown flag and *then* waited, and `Drop` notified without holding the lock, so the wake-up could be lost. | `adapters/jobs/src/runner.rs` | **fixed** (`2be226c`) — `Drop` takes the queue lock before setting the flag and notifying. |
| B3 | The 30 Hz tick did blocking file I/O (an `fsync` for the autosave and for the status snapshot), so a slow disk froze the window. | `apps/desktop/src/pump.rs` | **fixed** (`89a19b3`) — the tick only arms the writes; a writer thread does them. |
| B4 | The 30 Hz tick could block on the engine: the device recovery opened the audio device and rebuilt plugin instances inside the tick. | `adapters/engine/src/engine.rs` (`poll`) | **fixed** (`cebd4fa`) — `poll` reports the loss and arms the recovery; a `Command::RecoverDevice` carries it out, still on the main thread. |
| C4 | The mixer fader ignored the pointer: a drag did nothing and a click set an inverted value. | `crates/ui-kit/src/gui/slider.rs`, `apps/desktop/src/ui/mixer.rs` | **fixed** (`ff1f538`) — the slider's fill and thumb were hoverable, so the pointer landed on the thumb and the track never saw the press; they are no longer hoverable and the slider answers only the events addressed to it. |
| C5 | The mixer did not scroll: with 51 stems only 3 were visible and the strips overlapped the master strip. | `apps/desktop/src/ui/mixer.rs` | **fixed** (`802baff`) — the strips live in a `ScrollView` that scrolls sideways, the master strip stands beside it and is always in sight. |
| C6 | Space played the transport while a name was being typed in a text field. | `apps/desktop/src/ui/mod.rs` | **fixed** (`8869d72`, with C2). |
| C7 | The app burned a third of a core with a project open. | the 30 Hz heartbeat, the mixer rebuild | **fixed** (`c313cca`) — the heartbeat writes a signal only when its value really changed. The idle window went from 62 % to 3.5 % of a core, and a 51-stem project from ~100 % to 23 % (the rest is Vizia delivering the 30 Hz sync tick to the mixer's views; the tick's own work is 0.3 ms). |
| C8 | Toolbar buttons lost clicks when they were rebuilt: the press and the release landed on two different views, so *New*, *Export* and *Import* needed a second click. | `apps/desktop/src/ui/toolbar.rs` | **fixed** (`7daad94`) — the buttons are built once and *bind* the answer. |
| C9 | A plugin that was enabled was off again after a restart. | `apps/desktop/src/paths.rs` (`Paths::under`) | **fixed** (`17eb9de`) — the `--data-dir` sandbox moved the **shared** plugin crash ledger into the app's own directory, so the app and the CLI wrote two different ledgers. The sandbox now moves only the app's own files. |
| C10 | The legacy-import panel's "Choose old project…" button was not clickable (the hit test landed on the next button). | `apps/desktop/src/ui/legacy.rs` | **fixed** (`a669b22`, with C1 — the same scrim, not the row geometry). |
| D1 | A `status.json` dated in the future made the diagnostics server claim the app was running. | `adapters/mcp/src/status.rs` (`read_status`) | **fixed** (`99997cc`) — a snapshot more than a second ahead of the clock is not believed; the tools say why. |

## 4. Notes (recorded, not fixed here)

* **A9** — `PrepareError::Empty` and `Cancelled` do not carry the file name (the UI shows it from the
  job label, but a message-only consumer does not). **Fixed** (`2da5cb5`): the two errors now carry
  the file, and every error that leaves the importer names its file.
* **A10** — a settings *section* with the wrong type (`audio = 5`) is ignored silently, with no
  warning; the spec says an invalid value falls back with a warning. **Fixed** (`fa05f96`): the
  section falls back to its defaults and the warning names the section.
* **A11** — an import job that is still running when the project is closed keeps writing into the old
  folder; the result is dropped (correct) but the copy is not cleaned up.
* **A12** — the open project's folder is not re-validated on write: replacing the folder with a
  symlink while it is open makes the next save write through it (the classic check/use split; it
  needs write access to the parent folder).
* **B5** — the legacy import scans the old project on the main thread (a big folder freezes the
  window); the scan should be a job.
* **B6** — nothing in the UI ever sends `Command::CancelJob`, so a long import can only be waited out.
* **B7** — two `debug_assert!` messages on the audio path evaluate their message expression in debug
  builds (an allocation in the failure case). **Fixed** (`cc0829d`): the assertion stays, the
  message is only built in the failing branch, and the audio thread is allocation-free in debug
  builds too.
* **B8** — the meter cell of a removed stem keeps its tag (harmless: the model drops it).
* **C11** — the light theme's dim tokens and section headings are barely legible, because the CSS
  custom properties are not re-resolved when the root class changes. **This is in the Vizia fork**
  (`crates/vizia_core`), which the ui-kit consumes — it cannot be fixed from this repository. See
  follow-up **F12**.
* **C12** — a debug build prints the whole view tree to stdout when the user types "i" (Vizia's
  `KeyI` debug aid). The release build is unaffected; the CI stdout check should use a release build
  or ignore it.
* **C13** — clicking a stem's name did not switch the rack to that stem; the click landed on the
  overlapping master strip, so it could not be reproduced before the mixer was fixed (C5).
* **D2** — if the client closes its read end of stdout, the server drops the reply and stays alive
  until stdin closes; it should end when the output breaks. **Fixed** (`f54cd94`).
* **D3** — closing stdin before the `initialize` handshake exits 1 with an error; a client that only
  probes the binary sees a failure. **Fixed** (`ebf20e2`): a peer that left is a client that left.
* **D4** — the "read-only" server writes its own log file into the app's log directory (no app state
  is touched, but the server's own records show up in `logs_query`).
* **D5** — a request that is JSON but cannot be deserialised (invalid UTF-8, or nested 2000 deep) is
  dropped without any answer, because serde_json classifies those as syntax errors. **Fixed**
  (`b78330f`): such a line is answered with `-32700`; only a line that is not JSON at all stays
  silent, as the plan requires.
* **D6** — the scan helper is spawned at start-up even if the client never asks about plugins, and
  the catalogue is a start-up snapshot (no rescan is exposed).
* **D7** — a crash during the status write leaves a `status.json.tmp-<pid>` file behind.
* **D8** — "running" is a 5-second freshness guess with no pid check.

### Findings of the orchestrator's own pass

* **O1** — the spec's `project.json` example shows a plain value (`"Threshold": -18.0`), but the
  implementation stores the value the engine reports, which for a CLAP plugin is the **normalized**
  one (nice_plug reports every parameter to the host as `[0, 1]` and puts the plain value in the
  parameter's text). The file is therefore correct but not as readable as the spec's example
  suggests. **Fixed** — the spec's example now holds `0.6` and says so in a sentence; follow-up F2
  still covers the display of the plain value.
* **O2** — the api-inventory does not list the public API the review's fixes added
  (`AudioEngine::forget_graph`, `ProjectRepository::discard_autosave`, `Command::DiscardAutosave`,
  the new `remove_audio` signature, `StatusReading::Future`). **Fixed** — the inventory's
  `AudioEngine` row and its correction 17 now carry them (follow-up F13).

## 5. What the review confirmed works

The reviewers probed these behaviours and could not break them, and the tests named in
`shared-constraints.md` exist and pass:

* a failed save keeps the old `project.json` byte for byte, removes the temporary file and leaves
  the project dirty;
* a `format_version` of 99 or 0 is refused with a typed error naming the version and the app that
  wrote it, before any other file is read; truncated JSON names the file;
* `..`, absolute paths and symlinks in the audio and state-file positions are refused; a symlinked
  `project.json` is refused; two instances on one project give the second a typed `Locked` and a
  reader is still welcome;
* a drag is one undo step, and undo and redo leave the engine's graph equal to `Project::graph()`;
* a missing plugin keeps its state byte for byte through a save;
* a corrupt settings file is moved aside (never deleted), a file that is a directory is left alone and
  reported, a wrong type in one key becomes a warning with the default, unknown keys are kept, and
  the app always starts with the defaults;
* the main-thread rule holds: nothing non-`Send` crosses into a worker, there is no `unsafe`, no raw
  pointer and no leaked box, and the export builds its own `OfflineEngine` inside the job;
* the audio-thread rule holds: every meter cell is preallocated, the audio thread only does relaxed
  atomic operations, and the `assert_no_alloc` guard still covers the new path;
* the job runner's `poll` is non-blocking, a panicking job is caught and the worker survives;
* the MCP server is strictly read-only (the tool layer can construct only `QueryLogs`,
  `GetLogSettings` and `ListPlugins`), stdout carries only JSON-RPC, the status write is atomic
  (2,000 writes against 20,000 concurrent reads: no torn read), and the catalogue is opened
  read-only — the crash ledger is byte-for-byte identical after a run.

## 6. Known follow-ups

| # | Follow-up | Why not now |
|---|---|---|
| F1 | Plugin editor windows (floating, `set_transient`, overview D13) | needs the CLAP `gui` extension host and a Vizia plugin editor; own spec |
| F2 | Show the plugin's own value text (`-18.0 dB`) in the generic panel | ui-kit formats cannot take a host-supplied string |
| F3 | Real per-slot bypass without rebuilding the stem's chain | needs an engine message and a port method |
| F4 | Orphaned files in `audio/` after Undo of an import or removal of a stem | undo needs the file; clean up on save/close later |
| F5 | Audio device list in settings | needs `AudioBackend` enumeration |
| F6 | Control commands over MCP (a socket in the app) | own spec (overview D9) |
| F7 | Stem rename UI, input-slot UI, polarity switch | no text-entry widget in ui-kit v1 (U16); input slots unused so far |
| F8 | Windows | overview D3 |
| F9 | Packaging (AppImage, signed dmg) | sub-project 10 / release work |
| F10 | Waveforms and regions | sub-project 5 |
| F11 | A read-only project cannot be played: its decoded audio lives in the project's own `cache/`, which a reader may not write, so it has no cache at all | playing a read-only project needs a cache **outside** the project folder — a change of the port's contract, and the plan's "a read-only project can be played and mixed in memory" cannot hold while the cache is inside the folder |
| F12 | The light theme's dim tokens are not re-resolved when the theme changes | the bug is in the Vizia fork (`crates/vizia_core`), which is a separate repository; the ui-kit's own contrast contract stays green |
| F13 | The api-inventory does not list the API the review's fixes added (`forget_graph`, `discard_autosave`, `Command::DiscardAutosave`, the new `remove_audio` signature) | **done** — the inventory's `AudioEngine` row and correction 17 now carry them |
| F14 | A read-only open of the folder that is already open releases the app's write lock (A5) | **done** — the read-only open of the open folder keeps that folder's lock (`0570ba4`) |

## 7. How to re-check this

```sh
mise run rs-check          # the whole workspace: fmt, clippy, tests, arch-check, licences, ui-kit headless
mise run desktop-headless  # the desktop crate without the GUI, plus the dependency guard
mise run desktop-smoke-x11
mise run desktop-smoke-wayland
```

The headless end-to-end test that proves the milestone is
`apps/desktop/tests/compressor.rs`: it packages the first-party compressor the way `cargo xtask dist`
does and drives list → install → enable → add as an effect → read the real parameters → change one →
undo the gesture, on the fake audio backend.
