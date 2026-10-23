# Sub-project 5 — API inventory

**Base:** `feat/waveform-editor` at `97626b9a30f6020ff958cb204db885ada5e00ee6` (the sub-project-4
merge commit `97626b9 merge(app-shell): sub-project 4 …`; an ancestor of `design/rust-rewrite`;
advanced by this task's own merge to `a45ce1c` — first parent is `97626b9`, code unchanged).
`design/rust-rewrite` has since advanced to `2ce2bdf` — a docs-only merge (specs and plans of
sub-projects 6a/6b; `git diff --stat 97626b9..design/rust-rewrite` touches only `docs/`), so the
code base is identical. ·
**Vizia:** `a644494ae705b9db50b23633b412909128318693`
(`Cargo.lock`, `git+…/vizia.git?branch=fix/arc-track-rendering#a644494…`), checked out at
`/home/chris/.cargo/git/checkouts/vizia-4de81f89b8828daf/a644494/`.
Gate on the untouched base: `mise run rs-check` → exit 0; `mise run desktop-headless` → exit 0
(both re-run to completion, exit 0).

Everything below is what the named file says, with `path:line`. Where a line is a doc comment and not
the trait, both are given.

## 1. Vizia custom drawing

- `View::draw` — the real trait method is
  `fn draw(&self, cx: &mut DrawContext, canvas: &Canvas)` at
  `crates/vizia_core/src/view.rs:256` (the `impl ViewHandler for T` forwarder is `view.rs:291`).
  Note: the **doc-comment example** above it says `&mut Canvas`
  (`view.rs:243`), which is wrong; the trait takes `&Canvas`.
- The path and paint types are `vg::Path` and `vg::Paint`, which are the `skia_safe` types:
  `pub mod vg { pub use skia_safe::*; }` at `crates/vizia_core/src/lib.rs:47-49`, so `vg::Path`
  *is* `skia_safe::Path` and `vg::Paint` *is* `skia_safe::Paint`. `Canvas` is re-exported directly:
  `pub use skia_safe::Canvas;` at `crates/vizia_core/src/lib.rs:98`. The `vizia` facade re-exports
  everything: `pub use vizia_core::*;` at `/home/chris/.cargo/git/checkouts/vizia-4de81f89b8828daf/a644494/src/lib.rs:10`
  and `prelude` at `:12-13`, so app code writes `vizia::prelude::*` and `vizia::vg`.
- The CSS-resolved getters, all on `DrawContext` (`crates/vizia_core/src/context/draw.rs:56`):
  - `bounds()` → `BoundingBox`, `draw.rs:97`.
  - `scale_factor()` → `f32` (`self.style.dpi_factor`), `draw.rs:115`.
  - `background_color()` → `Color`, `draw.rs:368`.
  - `border_color()` → `Color`, `draw.rs:379`.
  - `font_color()` → `Color`, `draw.rs:417`.
  Each colour getter resolves through the style system — e.g. `background_color()` does
  `self.style.background_color.get_resolved(self.current, &self.style.custom_color_props)`
  (`draw.rs:369-375`) — so a token set in CSS (`var(--ui-wave)`) reaches the drawing.
  Related getters a waveform needs: `border_width()` `draw.rs:215`, `corner_*_radius()` `draw.rs:259-300`,
  `outline_color()` `draw.rs:226`, `text_wrap()` `draw.rs:428`, `font_size()` `draw.rs:174`.
- Redraw after data changes: `DrawContext::needs_redraw(&mut self)` at `draw.rs:102`, which inserts
  `self.current` into the parent window's `redraw_list` (`draw.rs:103-107`).

## 2. Vizia pointer and wheel input

- `WindowEvent::MouseScroll(f32, f32)` — `crates/vizia_core/src/window/window_event.rs:60`.
  Units: `vizia_winit` passes `winit::event::MouseScrollDelta::LineDelta(x, y)` straight through as
  lines, and converts `PixelDelta(pos)` to `MouseScroll(pos.x / 20.0, pos.y / 20.0)`
  (`crates/vizia_winit/src/application.rs:683-696`). Sign is pass-through (winit's delta is not
  negated); the scroll view then flips it itself
  (`crates/vizia_core/src/views/scrollview.rs:416-437`). `MouseScroll` is delivered to
  `cx.hovered` (`crates/vizia_core/src/events/event_manager.rs:416-417`).
- Modifiers are read inside `event` with `EventContext::modifiers(&self) -> &Modifiers`
  (`crates/vizia_core/src/context/event.rs:235`). `Modifiers` is a bitflags struct
  (`crates/vizia_input/src/modifiers.rs:6-12`) with accessors `shift()` `:15`, `alt()` `:19`,
  `ctrl()` `:23`, and `logo()` `:27` (the Cmd/Super key is named `logo`, **not** `cmd`/`meta`).
- Mouse buttons: `WindowEvent::MouseDown(MouseButton)` `window_event.rs:44`,
  `WindowEvent::MouseUp(MouseButton)` `:46`. They carry **no coordinates**; the cursor is read from
  `EventContext::mouse() -> &MouseState<Entity>` (`event.rs:240`), whose `cursor_x`/`cursor_y` are
  `f32` physical pixels (`crates/vizia_input/src/mouse.rs:69-71`).
  `WindowEvent::MouseMove(x, y)` `window_event.rs:58` is fed from winit `CursorMoved { position }`
  as `position.x as f32, position.y as f32` (`application.rs:671-675`) — i.e. **window-absolute**
  cursor position, not view-relative. `event_manager` stores it in `cx.mouse.cursor_x/y`
  (`event_manager.rs:260-265`).
- Drag capture: `EventContext::capture(&mut self)` `event.rs:426` sets `*self.captured = self.current`;
  `EventContext::release(&mut self)` `event.rs:431` clears it if it still points at the current view.
  Double click is `WindowEvent::MouseDoubleClick(MouseButton)` `window_event.rs:40` (synthesised by
  the manager; triple is `MouseTripleClick` `:42`). `Textbox` itself calls `cx.capture()` on press
  and `cx.release()` on mouse-up (`views/textbox.rs:1060,1110`).
- Test routing: `infamous_ui_kit::gui::testing::Harness::route(&mut self, event: WindowEvent)`
  (`crates/ui-kit/src/gui/testing.rs:140`). It **does** deliver `MouseScroll`: for
  `MouseDown`/`MouseUp`/`MouseScroll` it first injects a synthetic `MouseMove` at the current cursor
  so the manager's hover system picks the target, then emits the event from the window root
  (`testing.rs:141-160`). Helpers: `set_cursor` `:116`, `set_bounds` `:123`, `press_at` `:164`,
  `release` `:170`, `move_to` `:175`, `click_at` `:181`, `set_shift` `:107`, `set_scale_factor` `:128`.
  `route` takes the event **by value** and runs the loop to quiet.

## 3. Vizia `Textbox`

- `Textbox::new(cx: &mut Context, value: R) -> Handle<Self>` at
  `crates/vizia_core/src/views/textbox.rs:118`, where `R: Res<T>` and
  `T: Clone + ToStringLocalized + FromStr` (`textbox.rs:94-98`). A signal is a `Res<T>`, so the
  app's `Textbox::new(cx, signals.draft_name)` is the normal use. `new_multiline` is `:148`.
- `on_submit` is `Handle::on_submit<F: Fn(&mut EventContext, T, bool) + Send + Sync>(self, …)` at
  `textbox.rs:820-825`; the callback receives `(cx, parsed_value, enter: bool)`. The second argument
  is the parsed `T`, **not** a `String`, and `cx` comes first. It fires on Enter for a single-line
  box or when the box loses focus (`textbox.rs:64-66, 816-819, 1547-1556`).
- `on_blur` is `Fn(&mut EventContext)` (`textbox.rs:828-833`), fired from `TextEvent::Blur`
  (`textbox.rs:1538-1545`). `on_cancel` is `Fn(&mut EventContext)` (`textbox.rs:836-841`), the
  Escape path. `on_edit` is `Fn(&mut EventContext, String)` (`textbox.rs:809-814`).
- Focus visibility: the box calls `cx.focus_with_visibility(false)` on press (`textbox.rs:1059`),
  which emits `WindowEvent::FocusOut` to the old focus and `FocusIn` to the new one and
  `FocusVisibility` to both (`context/event.rs:456-471`). `FocusIn` → `TextEvent::StartEdit`
  (`textbox.rs:1087-1093`), `FocusOut` → `TextEvent::EndEdit` (`textbox.rs:1095-1097`). The rest of
  the app can read `EventContext::focused(&self) -> Entity` (`event.rs:551`).
- The use already in `apps/desktop/src/ui/projects.rs:69-74`:
  ```rust
  Textbox::new(cx, signals.draft_name)
      .class("project-field")
      .placeholder("Project name")
      .on_edit(|cx, text| {
          cx.emit(ShellEvent::DraftName(text));
      });
  ```

## 4. The desktop shell as built by sub-project 4

- `apps/desktop/src/ui/mod.rs:276` `fn build_tree(cx: &mut Context, signals: &Signals, ui: &Ui) -> (Entity, Entity)`.
  The three shell regions are one `gui::row` (`ui/mod.rs:288-293`):
  ```rust
  gui::row(cx, move |cx| {
      capture_transport.set(transport::build(cx, signals, ui.clone()).entity());
      mixer::build(cx, signals, ui.clone()).class("shell-region");
      rack::build(cx, signals, ui.clone()).class("shell-region");
  })
  .class("shell-regions");
  ```
  `gui::row` is `infamous_ui_kit::gui::row` (`crates/ui-kit/src/gui/layout.rs:24`). The toolbar sits
  above (`ui/mod.rs:287`) and the status bar below (`:294`); the overlays are built after
  (`plugins`/`projects`/`legacy`/`settings`, `:302-305`).
- Mixer strip name label: `apps/desktop/src/ui/mixer.rs:86-89` —
  `let label = Label::new(cx, name.clone()).class("strip-name");` and
  `label.on_press(move |cx| { cx.emit(ShellEvent::SelectStem(id)); });`. Clicking the name selects
  the stem (`StripKey.name` is `strip.name`, `mixer.rs:77`).
- **No `M ▾` rack selector exists in sub-project 4.** `grep -rn "▾"` over `apps/desktop/src/` finds
  nothing, and there is no control that picks the rack. The rack is always one of the three shell
  regions (`ui/mod.rs:291`), and its chain is the selected stem or the master
  (`crate::rack::rack_target`, used at `ui/mod.rs:446`). The `M ▾` effects selector is a
  **Task 19** feature (see `docs/superpowers/plans/2026-10-20-waveform-editor/task-19-bottom-tabs.md:140`),
  not part of the shell sub-project 4 built.
- `model::AppModel` — the struct is `AppModel` in `apps/desktop/src/model/mod.rs`. The arm a new
  event must join is `pub fn apply(&mut self, event: &Event)` at `model/mod.rs:135` (a big
  `match event` over `Event::*`, ending with `self.refresh_strips()` at `:328`). The project rebuild
  is `fn rebuild(&mut self, project: &Project)` at `model/mod.rs:412`, called from the
  `ProjectOpened`/`ProjectChanged` arms (`:149`, `:151`).
- Telemetry: `apps/desktop/src/pump.rs:131-132` reads
  `let snapshot = self.runtime.telemetry.snapshot();` then `self.model.apply_telemetry(&snapshot);`.
  `AppModel::apply_telemetry(&mut self, snapshot: &TelemetrySnapshot)` is `model/mod.rs:368`. The
  playhead field is `EngineHealth::position: FrameCount` (`crates/application/src/engine_ports.rs:32-33`),
  copied to `model.transport.position` at `model/mod.rs:371`. `TelemetrySnapshot { health, master,
  stems }` is `crates/application/src/telemetry_ports.rs:42-49`.
- `apps/desktop/src/shortcuts.rs`: the key table is `pub fn action_for(chord: Chord, model: &AppModel)
  -> Option<UiAction>` at `shortcuts.rs:92` (Task 21 changed the signature: the sub-project-4 base
  this inventory first described still took a third `editing_text: bool`), a `match` over
  `(chord.code, chord.ctrl_or_cmd, chord.shift)` at `:96` producing `UiAction`
  (`shortcuts.rs:48-70`). A key event reaches a `UiAction` through `Chord`
  (`shortcuts.rs:37-44`; `ctrl_or_cmd` is Ctrl on Linux, Cmd on macOS, `:41`) and then
  `UiAction::Run(Command)` is sent to the pump. While `model.text_focus` is true `action_for` returns
  `None` (`shortcuts.rs:93-95`) — the hook for "typing a name must not play the song" (review focus
  7). The window keeps that flag in step with the field's focus report and clears it itself when the
  focused field disappears (round-3 review): see `Root::release_stale_text_focus`.

## 5. The old v0.11.0 files (read with `git show v0.11.0:<path>`)

All line numbers below are in the `v0.11.0` blob.

- `regions.json` fields and types — `v0.11.0:src/infamous_audio/ui/regions.py`:
  `Region(BaseModel)` at `:35` with `id: str` `:36`, `name: str` `:37`, `color: str` `:38`,
  `start_beat: float` `:39`, `end_beat: float` `:40`, `loop: bool` `:41`, `stems: list[str]` `:42`,
  `anchor_start_seconds: float | None = None` `:43`, `anchor_end_seconds: float | None = None` `:44`,
  `beats_fingerprint: str = ""` `:45`. `RegionInput` (the write form) is `:26-32`. The file is
  **one JSON array** of `Region` objects: `_save` does
  `json.dumps([r.model_dump() for r in regions], indent=2)` (`regions.py:158-160`).
- It lives at the **project root**, named `regions.json` — `Project.regions_path()` returns
  `self.path / "regions.json"` (`v0.11.0:src/infamous_audio/ui/projects.py:175-176`). (`regions_dir()`
  at `projects.py:171-172` is a different thing: the `regions/` folder of exported WAVs.)
- A region's `stems` entries are the **file name with extension** (e.g. `drums.wav`).
  `waveform_routes.py:580` builds a lane with `stem=item.stem.name`; `item.stem` is a `Path`
  (`v0.11.0:src/infamous_audio/ui/waveform_routes.py:277-281`, `class SourceFile: stem: Path`),
  whose value comes from `project.stems()` returning file paths
  (`v0.11.0:src/infamous_audio/ui/projects.py:213-218`). `Path::name` is the final component with
  extension, so the lane's `stem` is `drums.wav`, not `drums`.
- `beats.json` keys — `v0.11.0:src/infamous_audio/adapters/audio/beats_json.py:16-22`: `files`,
  `sample_rate`, `duration`, `median_bpm`, and `beats = [round(float(time), 5) for time in
  beats.times]` (seconds, 5 decimals).
- The "original" source used the **raw `beats` of `beats.json`**, not `smooth_beats(...))`:
  `_beats(project)` reads `raw["beats"]` directly (`v0.11.0:src/infamous_audio/ui/waveform_routes.py:375-385`);
  `_source_beats` returns the beats unchanged when there is no warped `bpm`
  (`waveform_routes.py:388-393`); the page data's `beats` field is
  `beats=[float(b) for b in timeline]` with `timeline = _source_beats(beats, files)`
  (`waveform_routes.py:594, 602`). `smooth_beats` exists
  (`v0.11.0:src/infamous_audio/domain/beats.py:50`) but is **not** used anywhere in
  `waveform_routes.py`. The client's `beatToSeconds` linearly interpolates over `state.beats`
  (`v0.11.0:src/infamous_audio/ui/static/waveform.js:281-288`) with no smoothing.
- `PALETTE` — `v0.11.0:src/infamous_audio/ui/regions.py:14-23`, eight hex colours in order:
  `#e57373`, `#64b5f6`, `#81c784`, `#ffb74d`, `#ba68c8`, `#4db6ac`, `#f06292`, `#a1887f`.

## 6. Names this plan uses (verified against the code)

### `infamous_application` (exports at `crates/application/src/lib.rs`)

- `JobKind`, `JobOutput`, `JobSpec`, `ExportJob`, `MixExporter` — `lib.rs:49-50`.
- `RenderMixRequest` — `lib.rs:63`. `RenderRequest` — `lib.rs:42`.
- `LegacyPlan` — `lib.rs:52`.
- `ProjectRepository` — `lib.rs:75`.
- `SessionHandler` — `lib.rs:67` (`pub use session::SessionHandler`). Its methods exist but are
  **crate-internal, `pub(super)`**, not public: `snapshot` `crates/application/src/session/mod.rs:224`,
  `commit_edit` `:233`, `apply_project` `crates/application/src/session/history.rs:72`,
  `project_changed` `crates/application/src/session/effects.rs:35`, `start`
  `crates/application/src/session/import.rs:85`, `runner` `:77`. External crates cannot call them.
- `History` — exists but is **`pub(crate)`, not exported** (`crates/application/src/history.rs:7`;
  no `pub use history`). Its `begin_gesture`/`end_gesture`/`in_gesture` are `pub(crate)`
  (`history.rs:34,41,28`). `SessionHandler` has `begin_gesture`/`end_gesture`
  (`crates/application/src/session/history.rs:12,20`, also `pub(super)`) but **no `in_gesture`**;
  `in_gesture` is only on the crate-private `History`.
- Fakes: `FakeJobRunner::run_next(&self) -> Option<JobEvent>` `crates/application/src/fakes.rs:1311`;
  `FakeMixExporter::jobs(&self) -> Vec<ExportJob>` `:1451`. `FakeProjectRepository::calls()`
  `:858`; `cache_dir` is the trait method, declared at `crates/application/src/storage_ports.rs:132`
  (trait `ProjectRepository` `:94`), implemented on the fake at `fakes.rs:948` (the inherent
  accessor is **`cache_dir_calls()`** `:865`; calling the trait method `cache_dir` on the fake also
  logs a call).

### Other crates

- `infamous_dsp::FinalizeMode`, `finalize_gain` — exported at `crates/dsp/src/lib.rs:26`.
- `infamous_adapter_engine::OfflineEngine::render` — `OfflineEngine` is exported
  (`crates/adapters/engine/src/lib.rs:45`); `render` is the `OfflineRenderer` trait method
  `fn render(&self, request: &RenderRequest<'_>, sink: &mut dyn RenderSink, cancel: &CancelToken,
  progress: &mut dyn FnMut(FrameCount)) -> Result<FrameCount, PortError>`
  — the trait `OfflineRenderer` is `crates/application/src/engine_ports.rs:185-194` (exported at
  `crates/application/src/lib.rs:42`, identical signature), implemented on `OfflineEngine` at
  `crates/adapters/engine/src/render.rs:33-40`.
  `Voice::restart(start, loop_region)` names a **real method**
  (`crates/adapters/engine/src/voice.rs:146`, `fn restart(&mut self, start: u64, loop_region:
  Option<(u64, u64)>)`, in `impl Voice` `voice.rs:69`), but the types are all **`pub(crate)` and
  unreachable from other crates**: `Voice` (`voice.rs:32`, not in the `lib.rs` re-exports,
  `lib.rs:35-46`), `StemInput` (`input.rs:8`, `mod input;` is private, `lib.rs:14`), `DirectInput`
  (`input.rs:54`, trait impl `input.rs:79`, `restart` impl `input.rs:121`). The only public
  offline-render entry is `OfflineEngine::render`; at this base `RenderRequest` has no loop
  region (`crates/application/src/engine_ports.rs:172-182`, only `spec`/`start`/`end`/
  `block_frames`) — the loop lives on `Project::loop_region()`
  (`crates/domain/src/project.rs:439`, field `:66`) and the live engine's `set_loop`
  (`crates/application/src/engine_ports.rs:125-126`); Task 4 must add it to the offline render.
- `infamous_adapter_storage::format::FORMAT_VERSION` — `crates/adapters/storage/src/format.rs:18`
  (`= 1`). `convert::check_supported` `crates/adapters/storage/src/convert.rs:96`, `convert::to_file`
  `:141`, `convert::from_file` `:246`.
- `infamous_adapter_audio_files::FileSourceCache` — `crates/adapters/audio-files/src/cache.rs:114`.
  A cache entry is `<key>.f32` (doc at `cache.rs:112`); the peak file would sit next to it as
  `<key>.peaks` — **plan convention, not a read fact**: `grep '\.peaks'` over `crates/` and
  `apps/` finds nothing; the file is to be created in Task 12.

## Plan corrections

Each line below is a change made to `task-00-repo-and-api-inventory.md` in this commit (one per
contradiction), because the code disagrees with the task file.

- **Step 2 — integration branch.** The task file said `git switch -c feat/waveform-editor
  design/rust-rewrite`, then (after the orchestrator's pre-correction) that `feat/waveform-editor`
  must equal `design/rust-rewrite` at `97626b9`. Reality: `feat/waveform-editor` exists at
  `97626b9a…` (the sub-project-4 merge), while `design/rust-rewrite` has since advanced to `2ce2bdf`
  with docs-only commits (`git diff --stat 97626b9..design/rust-rewrite` touches only `docs/`;
  `97626b9` is the merge's first parent). Fixed the Expected text to the real refs; the gate ran
  green on `97626b9`.
- **Step 3 §4 — "where M ▾ selects the rack".** No such control exists in sub-project 4
  (`grep -rn "▾" apps/desktop/src/` is empty); the rack is always the third shell region
  (`ui/mod.rs:291`). The `M ▾` effects selector is a Task 19 feature
  (`task-19-bottom-tabs.md:140`). Fixed the line to record the real state.
- **Step 3 §3 — `on_submit(text, enter: bool)`.** The real callback is
  `Fn(&mut EventContext, T, bool)` (`textbox.rs:820-825`): `cx` first, and the value is the parsed
  `T`, not a `String`. Fixed the line to the real signature.
- **Step 3 §6 — `Voice::restart(start, loop_region)`.** The method does exist with that signature
  (`crates/adapters/engine/src/voice.rs:146`), but `Voice` (`voice.rs:32`), `StemInput`
  (`input.rs:8`) and `DirectInput` (`input.rs:54`) are all `pub(crate)` and unreachable from other
  crates; the only public entry is `OfflineEngine::render`. Fixed the line to say so.
- **Step 3 §6 — `FakeProjectRepository::{cache_dir, calls}`.** The fake's cache-dir accessor is
  `cache_dir_calls()` (`fakes.rs:865`); `cache_dir` is the trait method, declared at
  `crates/application/src/storage_ports.rs:132` (trait `:94`), implemented on the fake at
  `fakes.rs:948` — the inherent accessor is `cache_dir_calls()`, and calling the trait method
  `cache_dir` on the fake also logs a call. Fixed.
- **Step 3 §6 — `History::{begin_gesture, end_gesture, in_gesture}`.** `History` exists but is
  `pub(crate)`, not exported, and its methods are `pub(crate)`; `SessionHandler::begin_gesture`/
  `end_gesture` are `pub(super)` and `SessionHandler` has no `in_gesture`. Fixed to the real names
  and visibility. (Same for the `SessionHandler::{…}` list above, all `pub(super)`.)
