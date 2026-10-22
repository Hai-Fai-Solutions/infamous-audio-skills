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

- **Review note (round 10):** Task 18's headless pieces are **still unwired** —
  `Gesture::try_from`, `EditorState::commands_for`, `EditorState::note_event`, `region_labels`,
  `Waveform`, `AppModel::waveforms` and `StemView.cache_key` have **no non-test caller**; the
  Root `TimelineEvent` handler below (the snippet at the `TimelineEvent` handler section) is what
  finally wires them. The round-4 note's first half ("TimelineEvent → Command is unwired by
  design this round; Task 18 owns `TryFrom<TimelineEvent>`, Task 20 owns the Root handler")
  stays visible here until that handler lands.
- **Review note (round 11):** the round-10 list above is **still open** — `Gesture::try_from`,
  `commands_for`, `note_event`, `region_labels`, `Waveform`, `AppModel::waveforms` and
  `StemView::cache_key` still have **zero non-test callers**; Task 20's Root handler is what
  wires them.
- **Review note (round 10):** "a cancelled drag records no undo step" is currently proven in
  **two halves only**: `apps/desktop/src/editor.rs` (the `a_cancelled_timeline_event_becomes_a_cancelled_gesture_command`
  test) proves `TimelineEvent → [BeginGesture, CancelGesture]`, and
  `crates/application/src/session/regions.rs` (the `a_cancelled_gesture_restores_the_project_and_records_nothing`
  test) proves the history side — but **nothing tests the glue** between them. Task 20 must add
  an end-to-end `TimelineEvent → history` assertion (a real cancel through the Root handler
  leaves the undo history unchanged).
- **Review note (round 11):** the `M ▾` → Rack chain is **untested in both directions** (finding 2).
  Round 11 pinned the first hop only (`ui/mixer.rs`'s `pressing_the_effects_opener_picks_the_stem`
  proves the button emits `ShellEvent::SelectStem`), but the rest of the chain
  `SelectStem → stem_selected() → heartbeat → bottom_tab signal → Binding → Rack tab` is covered
  as **disconnected pieces**: breaking any of these three one-liners keeps every round-11 test green —
  `ui/mod.rs:823-829` (`SelectStem` arm's `stem_selected()`, `ShowTab` arm's `show()`), and
  `ui/mod.rs:528` (`set_if_changed(&self.signals.bottom_tab, self.ui.editor().tab)`).
  Task 20 should add at least a `Shell::refresh`-writes-`bottom_tab` assertion after
  `ui.editor().stem_selected()`, so the root glue is pinned end to end.
- **Review note (round 11):** clicking a stem's **name** in the mixer also switches to the Rack
  tab (finding 3): the `strip-name` label's press and the `M ▾` button share the same
  `ShellEvent::SelectStem` arm, so selecting a stem for mixing yanks the user out of the Editor
  tab. Spec W5 only mandates the tab switch for `M ▾`, and this plan sanctioned the shared
  behaviour — but no test pins either variant. Task 20 should **record the decision**: keep as-is
  (both switch) vs give `M ▾` a distinct event that selects *and* opens the Rack while a plain
  name click only selects.

- [ ] **Step 1: Write the failing tests**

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

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-desktop --no-default-features editor::`
Expected: FAIL to compile — `wheel_action`, `lane_views`, `LaneWave` not found.

- [ ] **Step 3: Implement the headless part**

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

- [ ] **Step 4: Implement the views**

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

- [ ] **Step 5: Run the tests and walk through it**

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

- [ ] **Step 6: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): the Editor tab — waveform lanes, ruler, region bar and playhead with zoom and follow"
```
