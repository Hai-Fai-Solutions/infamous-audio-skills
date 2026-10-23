# Task 20 — `desktop`: the Editor tab

> Task 20 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and sections 1, 2 and 4 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 15, 16, 19 · **Can run in parallel with:** none · **Shared files:** **D** (`ui/mod.rs`, `ui/state.rs`, `assets/shell.css`)

Fills the Editor panel (spec section 6): a header with zoom −, +, Fit, Follow and the lane height
(S, M, L); then the ruler, the region bar and one lane per stem — name on the left, waveform on the
right — with the playhead over all of them. The lanes scroll vertically; the timeline zooms and
scrolls on its own. All decisions are headless functions in `editor.rs`; the views wire them.

Interactions (spec section 6, gestures of Task 16):

| Input | Result |
|---|---|
| `TimelineEvent` from ruler or region bar | `Gesture::from(event)` → `EditorState::commands_for` → `Ui::send` each; after an `AddRegion` the editor notes the new id (`model.selected_region`) |
| `RegionClicked(key)` | also `model.select_region(Some(key))` |
| click on a waveform | `Seek(frame)` |
| wheel | horizontal scroll |
| Shift + wheel | the lanes scroll vertically (passed on) |
| Ctrl/Cmd + wheel | zoom around the pointer, ×1.25 per notch |
| − / + / Fit | `zoom_at(centre, 1/1.5)`, `zoom_at(centre, 1.5)`, `fit()` |
| Follow | toggles `EditorState.follow` |
| S / M / L | `LaneHeight::{Compact, Normal, Tall}` |
| drag on a lane's bottom edge (4 px) | `LaneHeight::Custom(px)` for all lanes |

**Files:**
- Create: `apps/desktop/src/ui/editor.rs`
- Modify: `apps/desktop/src/editor.rs` (`WheelAction`, `wheel_action`, `LaneView`, `lane_views`)
- Modify: `apps/desktop/src/ui/bottom.rs` (the Editor branch calls `ui::editor::build`)
- Modify: `apps/desktop/src/ui/state.rs` (signals: `viewport`, `lanes`, `region_labels`, `playhead`, `loop_range`, `lane_px`, `follow`)
- Modify: `apps/desktop/src/ui/mod.rs` (`ShellEvent::Editor(EditorMsg)`; the Root handles `TimelineEvent`; the heartbeat calls `EditorState::sync` and writes the editor signals)
- Modify: `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: Tasks 15–16 (`Waveform`, `WaveState`, `Ruler`, `RegionBar`, `Playhead`, `TimelineEvent`, `RegionLabel`), Task 18 (`EditorState`, `Gesture`, `Waveform` adapter, `region_labels`, `LaneHeight`).
- Produces:
  - `editor::WheelAction::{ScrollX(f32), Zoom { at_px: f32, factor: f64 }, PassOn}` and
    `wheel_action(dx: f32, dy: f32, ctrl_or_cmd: bool, shift: bool, at_px: f32) -> WheelAction`
    (pixels per notch: the inventory's unit; one notch scrolls 60 logical px)
  - `editor::LaneView { pub stem: StemId, pub name: String, pub audible: bool, pub wave: LaneWave }` with
    `LaneWave::{Preparing, Ready(Arc<PeakPyramid>), Failed}` (the headless twin of `WaveState`)
  - `editor::lane_views(model: &AppModel) -> Vec<LaneView>` — every stem in order (W12); `Ready` when
    `model.waveforms` has the stem's key, `Failed` when the key failed or the stem is unavailable,
    `Preparing` otherwise; `audible` from `StemMix::audible(any_solo)`
  - `ShellEvent::Editor(EditorMsg)` with `EditorMsg::{ZoomIn, ZoomOut, Fit, ToggleFollow, Lane(LaneHeight), Wheel { dx, dy, at_px }, Width(f32), SeekAt(f32)}`

- **Review note (round 10) — CLOSED by Task 20.** Task 18's headless pieces were
  **unwired** — `Gesture::try_from`, `EditorState::commands_for`, `EditorState::note_event`,
  `region_labels`, `Waveform`, `AppModel::waveforms` and `StemView::cache_key` had
  **no non-test caller**. Closed by the Root `TimelineEvent` handler in
  `apps/desktop/src/ui/mod.rs` (`event.map(|timeline: &gui::TimelineEvent, …)`) and the
  heartbeat's editor block in `Shell::refresh`: `Gesture::try_from` (the handler),
  `commands_for` (the handler), `note_event` (the handler, after an `AddRegion`),
  `region_labels` (the heartbeat), `editor::Waveform` (`ui/editor.rs`'s `wave_state`),
  `AppModel::waveforms` and `StemView::cache_key` (`editor.rs`'s `wave_of`, which the
  heartbeat reaches through `lane_views`). All seven now have real non-test callers —
  each appears outside `#[cfg(test)]` code (grep evidence in the task report). The
  round-4 note's first half ("TimelineEvent → Command is unwired by design this
  round; Task 18 owns `TryFrom<TimelineEvent>`, Task 20 owns the Root handler") is
  **closed with it**: the handler landed, and
  `RegionGestureCancel → Gesture::Cancel → Command::CancelGesture` runs through it
  (pinned end to end by `a_cancelled_drag_through_the_root_records_no_undo_step`).
- **Review note (round 11) — CLOSED by Task 20.** The list above was **still open** at
  round 11; the same Root handler and heartbeat block closed it (the symbol-by-symbol
  wiring is in the round-10 note directly above).
- **Review note (round 10) — CLOSED by Task 20.** "a cancelled drag records no undo
  step" was proven in **two halves only**: `apps/desktop/src/editor.rs` (the
  `a_cancelled_timeline_event_becomes_a_cancelled_gesture_command` test) proved
  `TimelineEvent → [BeginGesture, CancelGesture]`, and
  `crates/application/src/session/regions.rs` (the
  `a_cancelled_gesture_restores_the_project_and_records_nothing` test) proved the
  history side — **nothing tested the glue**. Closed by
  `ui/mod.rs`'s gui test `a_cancelled_drag_through_the_root_records_no_undo_step`:
  it drives a real pump through the Root's `TimelineEvent` handler — a committed
  drag is one undo step (the contrast), the same drag cancelled mid-way leaves
  `model.history` and `model.regions` **equal by value** to what they were before.
- **Review note (round 11) — CLOSED by Task 20.** The `M ▾` → Rack chain was **untested
  in both directions** (finding 2): round 11 pinned the first hop only
  (`ui/mixer.rs`'s `pressing_the_effects_opener_picks_the_stem`), the rest
  (`SelectStem → stem_selected() → heartbeat → bottom_tab signal → Binding → Rack tab`)
  was **disconnected pieces**. Closed by
  `ui/mod.rs`'s gui test `picking_a_stem_opens_the_rack_tab_through_the_heartbeat`:
  after `ShellEvent::SelectStem` it asserts `ui.editor().tab == BottomTab::Rack`,
  then builds the real `Shell` around the rooted model, runs `Shell::refresh`, and
  asserts `signals.bottom_tab.get() == BottomTab::Rack` — the heartbeat write the
  bottom area's `Binding` reads is pinned end to end.
- **Review note (round 11) — CLOSED by Task 20 (decision recorded).** Clicking a stem's
  **name** in the mixer also switches to the Rack tab (finding 3); spec W5 only
  mandates the switch for `M ▾`. **Decision: keep the shared behaviour** — see
  "clicking a stem's name also switches to the Rack tab (round-11 review note,
  finding 3): keep the shared behaviour" in *Decisions and plan corrections* below:
  in v1 the rack always shows the *selected* stem's chain, so selecting for mixing
  and selecting for effects are the same intent; the gestures should diverge when
  inline strip-name editing lands (Task 21's area), where a name click must open the
  field instead. No code change; recorded per the note's request.

- [x] **Step 1: Write the failing tests**

`apps/desktop/src/editor.rs` tests:

```rust
    #[test]
    fn the_wheel_scrolls_shift_passes_on_and_ctrl_zooms() {
        assert_eq!(wheel_action(0.0, -1.0, false, false, 10.0), WheelAction::ScrollX(60.0));
        assert_eq!(wheel_action(0.0, 1.0, false, false, 10.0), WheelAction::ScrollX(-60.0));
        assert_eq!(wheel_action(0.0, 1.0, false, true, 10.0), WheelAction::PassOn);
        assert_eq!(wheel_action(0.0, 1.0, true, false, 10.0), WheelAction::Zoom { at_px: 10.0, factor: 1.25 });
        assert_eq!(wheel_action(0.0, -1.0, true, false, 10.0), WheelAction::Zoom { at_px: 10.0, factor: 0.8 });
        assert_eq!(wheel_action(2.0, 0.0, false, false, 10.0), WheelAction::ScrollX(120.0), "a sideways wheel scrolls too");
    }

    #[test]
    fn every_stem_has_a_lane_with_its_waveform_state() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project_with_two_stems())));
        let key = m.stems[0].cache_key.clone().unwrap();
        m.apply(&Event::PeaksReady { key, peaks: Arc::new(infamous_dsp::PeakBuilder::new(1).finish()) });
        let lanes = lane_views(&m);
        assert_eq!(lanes.len(), 2);
        assert!(matches!(lanes[0].wave, LaneWave::Ready(_)));
        assert!(matches!(lanes[1].wave, LaneWave::Preparing));
    }

    #[test]
    fn a_muted_stem_has_a_dim_lane_and_solo_dims_the_others() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project_with_two_stems())));
        m.stems[1].mix.mute = true;
        assert_eq!(lane_views(&m).iter().map(|l| l.audible).collect::<Vec<_>>(), vec![true, false]);
        m.stems[1].mix.mute = false;
        m.stems[0].mix.solo = true;
        assert_eq!(lane_views(&m).iter().map(|l| l.audible).collect::<Vec<_>>(), vec![true, false]);
    }
```

Add the fixture `project_with_two_stems()` to the test module: a `Project` with stems `kick`
(prepared, key `k1`) and `bass` (prepared, key `k2`).

- [x] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-desktop --no-default-features editor::`
Expected: FAIL to compile — `wheel_action`, `lane_views`, `LaneWave` not found.

- [x] **Step 3: Implement the headless part**

```rust
/// What a wheel notch does in the editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelAction {
    /// Scroll the timeline by this many logical pixels.
    ScrollX(f32),
    /// Zoom around a pixel.
    Zoom {
        /// Where the pointer is.
        at_px: f32,
        /// Above 1 zooms in.
        factor: f64,
    },
    /// Not the timeline's: the lanes scroll vertically.
    PassOn,
}

/// Logical pixels one wheel notch scrolls.
const NOTCH_PX: f32 = 60.0;
/// The zoom of one notch.
const NOTCH_ZOOM: f64 = 1.25;

/// The action of a wheel event (`dy` > 0 is "up", one unit per notch).
pub fn wheel_action(dx: f32, dy: f32, ctrl_or_cmd: bool, shift: bool, at_px: f32) -> WheelAction {
    if shift {
        return WheelAction::PassOn;
    }
    if ctrl_or_cmd {
        let factor = if dy > 0.0 { NOTCH_ZOOM } else { 1.0 / NOTCH_ZOOM };
        return WheelAction::Zoom { at_px, factor };
    }
    let amount = if dx.abs() > dy.abs() { dx } else { -dy };
    WheelAction::ScrollX(amount * NOTCH_PX)
}
```

(If the inventory says Vizia reports the wheel in pixels rather than lines, divide by the pixel
size of a line it records, so one notch is still one unit. `1.0 / 1.25 == 0.8` exactly in `f64`.)

`lane_views` per the **Interfaces** block (`any_solo = model.stems.iter().any(|s| s.mix.solo)`).

- [x] **Step 4: Implement the views**

`ui/editor.rs` `build(cx, signals, ui)`:

```rust
VStack::new(cx, move |cx| {
    header(cx, signals);                          // − + Fit · Follow · S M L, each emitting ShellEvent::Editor(…)
    Ruler::new(cx, signals.viewport, rate, signals.loop_range).class("editor-ruler");
    RegionBar::new(cx, signals.viewport, signals.region_labels).class("editor-regions");
    ZStack::new(cx, move |cx| {
        ScrollView::new(cx, move |cx| {
            Binding::new(cx, signals.lanes, move |cx| {
                for lane in signals.lanes.get() {
                    lane_row(cx, lane, signals);  // header label + Waveform, height = signals.lane_px
                }
            });
        })
        .class("editor-lanes");
        Playhead::new(cx, signals.viewport, signals.playhead).class("editor-playhead");
    });
})
.class("editor-panel")
```

- `rate` is the project rate from the model (the ruler is rebuilt when it changes; a `Binding` on a
  rate signal).
- `lane_row`: an `HStack` with a 120 px `Label` (class `lane-name`, toggled `inaudible`) and a
  `Waveform` whose state signal is derived from the lane (`LaneWave` → `WaveState`, using the
  `editor::Waveform` adapter as the `PeakLevels`), class `inaudible` when not audible; a 4 px
  `lane-grip` element at the bottom whose drag emits `EditorMsg::Lane(LaneHeight::Custom(px))`.
- The waveform column's `GeometryChanged` reports its logical width as `EditorMsg::Width(w)`;
  a click on a waveform emits `EditorMsg::SeekAt(x)`.
- The panel's `event` maps `MouseScroll` through `wheel_action` (modifiers from `cx.modifiers()`)
  and emits `EditorMsg::Wheel`; on `PassOn` it does not consume the event, so the `ScrollView` scrolls.

Root (`ui/mod.rs`):

```rust
            ShellEvent::Editor(msg) => self.editor_msg(msg),
```

and a `TimelineEvent` handler:

```rust
        event.map(|timeline: &TimelineEvent, _| {
            if let TimelineEvent::RegionClicked(key) = timeline {
                self.ui.select_region(RegionId(*key));
            }
            let Ok(gesture) = Gesture::try_from(timeline.clone()) else { return };
            let commands = self.ui.editor().commands_for(gesture, &self.ui.model());
            for command in commands {
                let adds = matches!(command, Command::AddRegion { .. });
                if self.ui.send(command) && adds
                    && let Some(id) = self.ui.model().selected_region
                {
                    self.ui.editor().note_event(&Event::RegionAdded(id));
                }
            }
        });
```

(`Gesture::try_from` is Task 18's `TryFrom`; `LoopPreview` is `Err` and needs nothing here, the
ruler draws it. `Ui::model()` stands for the read access `state.rs` already offers — use its real
name.)

`editor_msg` applies the message to `self.ui.editor()` (zoom at the centre `width / 2`, `fit`,
`follow`, lane, wheel, width — the width goes into the next `sync`), `SeekAt(x)` sends
`Command::Seek(FrameCount(viewport.frame_at(x)))`.

Heartbeat (`Shell::refresh`): `ui.editor().sync(&model, width)`, then write `viewport`, `lanes`
(`lane_views`), `region_labels`, `playhead` (`model.transport.position`), `loop_range`, `lane_px`,
`follow`.

`shell.css` (tokens only):

```css
.editor-panel { background-color: var(--ui-panel); }
.editor-header { height: 26px; }
.lane-name { width: 120px; color: var(--ui-text); }
.lane-name.inaudible { color: var(--ui-text-dim); }
.lane-grip { height: 4px; background-color: var(--ui-track); }
.editor-playhead { position-type: absolute; left: 120px; }
```

- [x] **Step 5: Run the tests and walk through it**

Run: `cargo test -p infamous-desktop --no-default-features && cargo test -p infamous-desktop --test css_contract && cargo build -p infamous-desktop`
Expected: PASS and a GUI build.

Manual walkthrough (results into your report, with one screenshot in each theme):
`cargo run -p infamous-desktop -- --fake-audio`; create a project; import three WAVs → three lanes
show "preparing…", then waveforms; play → the playhead moves, Follow pages; Ctrl+wheel zooms around
the pointer; the wheel scrolls; Shift+wheel scrolls the lanes; drag on the region bar → a region;
drag it, resize both edges, Esc mid-drag → it jumps back and Undo does not see the drag; click a
region → playhead jumps to it; double-click → the transport loop is that region; drag on the
ruler → a loop; mute a stem → its lane dims; S/M/L and the lane grip change all lane heights;
remove a stem and Undo → its lane comes back with its waveform at once; 900×600 and 1920×1080.

- [x] **Step 6: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): the Editor tab — waveform lanes, ruler, region bar and playhead with zoom and follow"
```

## Decisions and plan corrections (Task 20, as built)

**Decision — clicking a stem's name also switches to the Rack tab (round-11 review
note, finding 3): keep the shared behaviour.** The `strip-name` label and the `M ▾`
button both emit `ShellEvent::SelectStem`, and the root's arm opens the Rack tab
(`EditorState::stem_selected`, spec W5). Spec W5 mandates the tab switch only for
`M ▾`, but in v1 the rack always shows the *selected* stem's chain, so selecting a
stem for mixing and selecting it for effects are the same intent with the same
result; giving `M ▾` its own event would change shipped, round-11-pinned behaviour
(`ui/mixer.rs`'s `pressing_the_effects_opener_picks_the_stem`) for no functional
gain. The user can click the Editor tab back in one click. Revisit together with
inline editing of the mixer strip names (spec §6: "the mixer strip names become
editable the same way"), where a name click must open the field — that is the point
where the two gestures should diverge (name click = select + edit, `M ▾` = select +
open Rack).

**Wheel handler placement (plan §Step 4 said the panel's `event`).** The wheel is
handled by a small `LaneArea` view *inside* the scroll view, not by the panel:
Vizia's `ScrollView` consumes the bubbling `MouseScroll` of any axis it has overflow
on before an ancestor panel could see it, so a panel-level handler never sees the
wheel of overflowing lanes. The shift case is converted to `ScrollEvent::ScrollY`
there as well, because this Vizia revision swaps the axes of a shifted wheel (which
over a vertically-scrolling, horizontally-exact lanes area does nothing).

**`Ui::model()` in the snippet does not exist.** The read access `state.rs` offers is
`Ui::with_model(|model| …)`; the Root `TimelineEvent` handler uses it.

**Ruler/region-bar alignment.** The plan's build snippet put the ruler and the region
bar at the panel's full width while the viewport's width is the *waveform column's*
(width minus the 120 px name column). As built, `.editor-ruler` and `.editor-regions`
take the same `margin-left: 120px` the playhead takes as `left`, so ruler, region
bar, waveforms and playhead share one origin (the task file's CSS block only
mentioned the playhead).

**`was_fitted` on a width change (round-10 warning): fixed.** `EditorState::sync`
now re-evaluates fittedness when the window width changes, not only when the total
does — a fitted view keeps fitting when the window narrows, while a user's own zoom
survives (test `a_fitted_view_keeps_fitting_when_the_window_narrows`).

**ui-kit gained `TextFieldModifiers::on_cancel`.** The spec gesture "double-click
name → `TextField`" needs the field to *close* on Esc; the field only cancels its
draft on Esc and stays open. The callback is a small, documented, additive edge in
the same trait that carries `on_commit` (test `escape_runs_the_cancel_callback_and_a_commit_still_works`).

**Keyboard `Delete`** is wired through the shortcut table (`shortcuts.rs`, the same
headless path as every other key): `(Delete, no modifiers)` with
`model.selected_region` → `Command::RemoveRegion`; no selection → no action (tests
`delete_with_a_region_selected_removes_it_and_without_one_does_nothing`,
`the_table_binds_exactly_the_documented_chords`).

**Headless-harness limitation (recorded honestly).** In the window-less harness a
`TextField` built *inside a `Binding`* (the rename field is opened by a signal)
accepts focus and receives events but never enters its edit mode, so keystrokes do
not commit — on the box focused, the events delivered straight to it, and the same
field built directly at the root committing fine with the identical sequence. The
commit test therefore drives the **production** `rename_commit` closure on a
directly-built field; the double-click test pins that the field opens and takes the
keyboard focus; the Escape test pins the cancel closure. The full cycle on a plain
field is ui-kit's `text_field` suite.

**Manual walkthrough (as run, Wayland/niri, `--fake-audio --project <folder>`).**
A 10 s three-stem project (kick/snare/bass WAVs, regions Intro 0–2 s and Chorus
2–5 s, bass muted) was opened directly via `--project`; dark and light screenshots
were captured (niri `screenshot-window`). Observed and correct: the Editor tab
renders the toolbar (−, +, Fit, Follow on, S/M/L with M active), the ruler with
rate-derived second labels over the full 10 s, the region bar with both regions and
their labels, one lane per stem in project order, real waveforms from the peaks
cache (kick/snare transients, bass continuous), the muted bass lane dimmed **both
its name and its waveform**, and the playhead offset past the 120 px name column.
No log errors. **Not testable here (honestly):** every interaction — the app's
window receives *no* injected keyboard events in this session (`wtype` delivers to
kitty, verified, but Space/Ctrl+N produce pixel-identical app screenshots), and no
pointer-injection tool exists (no ydotool/xdotool; `wtype` is keyboard-only), so
wheel/zoom/scroll, region drag/resize/Esc-cancel, waveform seek, clicks, drags,
renames and window-resize checks could not be exercised by hand; they rest on the
headless/gui-harness suites. Two incidental pre-existing observations: the opened
project is marked dirty ("Song *") without any edit, and both the unsaved-changes
dialog and the autosave-recovery dialog are mouse-only (no Escape binding).

> **Review note (round 12)** — `EditorState::note_event`'s `Event::ProjectClosed` arm
> (close the open gesture when the project goes away) has **no production caller**:
> the window only calls `note_event` for `Event::RegionAdded` (the create-drag chain in
> `Root`'s `TimelineEvent` handler), and no code pumps the application's other events
> into the editor state — a project closed mid-drag therefore still leaves
> `in_gesture`/`creating` behind, exactly the leak the arm was written for. Recorded
> rather than wired: forwarding the pumped `AppEvent`s into `note_event` is a window
> plumbing change (the pump discards events after applying them) that deserves its own
> task with its own test; the arm itself is exercised headlessly by
> `a_closed_project_forgets_the_open_gesture`.
