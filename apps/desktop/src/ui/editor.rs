//! The Editor tab: the toolbar, the ruler, the region bar and one lane per stem
//! (spec section 6).
//!
//! The panel is thin, exactly like the rest of the window: every decision is a headless
//! function in [`crate::editor`], and the views only read the signals the heartbeat
//! writes and hand their input back as [`EditorMsg`]s and `TimelineEvent`s for the
//! window's root to route.
//!
//! The timeline's own width is the **waveform column** — the lane area's width minus
//! the name column ([`LANE_NAME_PX`]) — so the ruler, the region bar and the playhead
//! all line up with the waveforms: the ruler and the region bar take the same 120 px
//! left margin, and the playhead is offset by it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use infamous_domain::StemId;
use infamous_ui_kit::gui::{
    Playhead, RegionBar, Ruler, TextField, TextFieldModifiers, WaveState, Waveform,
};
use vizia::prelude::*;

use crate::editor::{LaneHeight, LaneView, LaneWave, NOTCH_PX, wheel_action};

use super::ShellEvent;
use super::region_strip;
use super::state::Signals;
use super::widgets::{focus_open_field, rename_commit};

/// What the Editor tab's own controls ask the window for.
///
/// The root turns these into editor state changes and commands; the panel itself
/// holds no app handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EditorMsg {
    /// Zoom in by one step at the middle of the view (the `+` button).
    ZoomIn,
    /// Zoom out by one step at the middle of the view (the `−` button).
    ZoomOut,
    /// Show the whole project (the `Fit` button).
    Fit,
    /// Follow on ↔ off (the `Follow` button).
    ToggleFollow,
    /// Give every lane this height (the S, M, L buttons and the lane grip's drag).
    Lane(LaneHeight),
    /// One wheel event over the timeline; the window decides scroll or zoom from it
    /// (the modifiers are the window's to read).
    Wheel {
        /// Horizontal wheel movement, one unit per notch.
        dx: f32,
        /// Vertical wheel movement, one unit per notch; `dy` > 0 is "up".
        dy: f32,
        /// Where the pointer is, in logical px on the timeline.
        at_px: f32,
    },
    /// The lanes area laid out this width: the waveform column's logical width, which
    /// becomes the viewport's.
    Width(f32),
    /// A click on a waveform: put the playhead at this timeline x.
    SeekAt(f32),
}

/// The zoom step of the toolbar's `−` and `+` buttons; the wheel's notch is the
/// [`crate::editor`] module's own.
pub const ZOOM_STEP: f64 = 1.5;

/// The logical px of the lane name column: the timeline (waveforms, ruler, region bar,
/// playhead) starts after it. Kept in step with `.lane-name { width: 120px }` in
/// `assets/shell.css`.
pub const LANE_NAME_PX: f32 = 120.0;

/// The panel around the Editor tab: toolbar, ruler, region bar, lanes and region strip.
///
/// It exists so a wheel over any part of the panel that does not already consume the
/// event scrolls or zooms the timeline, while the region strip below the lanes swallows
/// its own wheels so they never become timeline scrolls (follow-up G10).
pub struct EditorPanel;

impl View for EditorPanel {
    fn element(&self) -> Option<&'static str> {
        Some("editor-panel-wrap")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event: &WindowEvent, meta| {
            if let WindowEvent::MouseScroll(dx, dy) = window_event {
                let ctrl_or_cmd = if cfg!(target_os = "macos") {
                    cx.modifiers().logo()
                } else {
                    cx.modifiers().ctrl()
                };
                let shift = cx.modifiers().shift();
                let scale = f64::from(cx.scale_factor());
                // The timeline starts after the lane name column: the same offset the
                // lanes area uses.
                let at_px = (f64::from(cx.mouse().cursor_x - cx.bounds().x) / scale
                    - f64::from(LANE_NAME_PX)) as f32;
                match wheel_action(*dx, *dy, ctrl_or_cmd, shift, at_px) {
                    crate::editor::WheelAction::PassOn => {
                        // The vertical lane scroll is intentionally left to the lanes
                        // area: this fallback covers the rest of the panel.
                    }
                    _ => {
                        cx.emit(ShellEvent::Editor(EditorMsg::Wheel {
                            dx: *dx,
                            dy: *dy,
                            at_px,
                        }));
                        meta.consume();
                    }
                }
            }
        });
    }
}

/// Builds the Editor tab's panel: the toolbar, the ruler, the region bar and the
/// lanes with the playhead over them.
///
/// `_ui` is passed for parity with the other panels: everything the editor asks for
/// goes out as a `ShellEvent` the window's root handles, so the panel holds no app
/// handle itself.
pub fn build(cx: &mut Context, signals: Signals, _ui: super::state::Ui) -> Handle<'_, EditorPanel> {
    // Which stem's lane name is being renamed (double-click), if any.
    let renaming: Signal<Option<StemId>> = Signal::new(None);
    EditorPanel
        .build(cx, move |cx| {
            VStack::new(cx, move |cx| {
                header(cx, signals);
                // The ruler is rebuilt when the project's rate changes: its labels are
                // seconds, and only the rate turns frames into them. (This vizia rev cannot
                // zip two signals into one binding, so the bindings nest.)
                let ruler_viewport = signals.viewport;
                let ruler_loop = signals.loop_range;
                Binding::new(cx, signals.rate, move |cx| {
                    Ruler::new(cx, ruler_viewport, signals.rate.get(), ruler_loop)
                        .class("editor-ruler");
                });
                RegionBar::new(cx, signals.viewport, signals.region_labels).class("editor-regions");
                ZStack::new(cx, move |cx| {
                    // The lanes scroll vertically; the wheel belongs to the lanes area *inside*
                    // the scroll view, because a scroll view consumes the bubbling wheel of an
                    // overflowing axis before any ancestor could see it. The scroll view's
                    // entity is needed for the vertical wheel's arithmetic and is only known
                    // after the build, so it is handed over through a cell.
                    let scroll_slot = Rc::new(Cell::new(Entity::null()));
                    let for_area = Rc::clone(&scroll_slot);
                    let scroll = ScrollView::new(cx, move |cx| {
                        LaneArea::new(cx, for_area, signals, renaming);
                    })
                    .class("editor-lanes");
                    scroll_slot.set(scroll.entity());
                    // The playhead over all the lanes, at the timeline's own x.
                    Playhead::new(cx, signals.viewport, signals.playhead).class("editor-playhead");
                })
                .class("editor-lanes-wrap");
                // The strip under the lanes: the selected region's own controls (spec
                // section 6). It is bound to the selection, so without one there is no strip.
                region_strip::build(cx, signals);
            })
            .class("editor-panel");
        })
        .class("editor-panel-wrap")
}

/// The toolbar: zoom `−`, `+`, `Fit`, the `Follow` switch and the lane heights S, M, L.
fn header(cx: &mut Context, signals: Signals) {
    HStack::new(cx, move |cx| {
        tool(cx, "−", EditorMsg::ZoomOut);
        tool(cx, "+", EditorMsg::ZoomIn);
        tool(cx, "Fit", EditorMsg::Fit);
        // The Follow button shows whether it is on (the same memo pattern the bottom
        // area's tab buttons use).
        let on = Memo::new(move |_| signals.follow.get());
        Button::new(cx, move |cx| {
            cx.toggle_class("active", on);
            Label::new(cx, "Follow")
        })
        .class("editor-tool")
        .on_press(|cx| cx.emit(ShellEvent::Editor(EditorMsg::ToggleFollow)));
        for (title, lane) in [
            ("S", LaneHeight::Compact),
            ("M", LaneHeight::Normal),
            ("L", LaneHeight::Tall),
        ] {
            let wanted = lane.px();
            let active = Memo::new(move |_| (signals.lane_px.get() - wanted).abs() < 0.5);
            Button::new(cx, move |cx| {
                cx.toggle_class("active", active);
                Label::new(cx, title)
            })
            .class("editor-tool")
            .on_press(move |cx| cx.emit(ShellEvent::Editor(EditorMsg::Lane(lane))));
        }
    })
    .class("editor-header");
}

/// One toolbar button that asks for `msg`.
fn tool(cx: &mut Context, title: &'static str, msg: EditorMsg) {
    Button::new(cx, move |cx| Label::new(cx, title))
        .class("editor-tool")
        .on_press(move |cx| cx.emit(ShellEvent::Editor(msg)));
}

/// The progress step a shifted wheel asks the scroll view for: one notch is
/// [`NOTCH_PX`] logical px of the `inner - outer` overflow, positive scrolls towards
/// the later lanes (`dy` > 0 is "up"); `None` when the lanes do not overflow (or the
/// harness has laid nothing out), for there is nothing to scroll.
fn vertical_step(dy: f32, inner: f64, outer: f64, scale: f64) -> Option<f32> {
    let negative = inner - outer;
    (negative > 0.0).then(|| (-f64::from(dy) * f64::from(NOTCH_PX) * scale / negative) as f32)
}

/// Emitted upward by a grip when it is grabbed: the lanes area takes the drag from
/// here (see [`LaneGrip`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GripGrab;

/// The lanes inside the scroll view: one row per stem, the wheel, and the width the
/// ruler and the playhead follow.
struct LaneArea {
    /// The scroll view the lanes live in, for the vertical wheel's arithmetic.
    container: Rc<Cell<Entity>>,
    /// The height all lanes share, for the grip drag's start point.
    lane_px: Signal<f32>,
    /// The grip drag in progress as `(lane_px at the grab, cursor y in physical px)`;
    /// `None` while no drag is open. The grip itself is rebuilt mid-drag (a height
    /// change rebuilds the rows), so the drag — anchor *and* capture — lives here, on
    /// the area the rebuild never touches (round-12 review: a drag held by the grip
    /// died after one step, because Vizia clears the capture when the captured entity
    /// is removed).
    grip: Cell<Option<(f32, f32)>>,
}

impl LaneArea {
    /// The lanes column inside the scroll view at `container`.
    fn new(
        cx: &mut Context,
        container: Rc<Cell<Entity>>,
        signals: Signals,
        renaming: Signal<Option<StemId>>,
    ) -> Handle<'_, Self> {
        Self {
            container,
            lane_px: signals.lane_px,
            grip: Cell::new(None),
        }
        .build(cx, move |cx| {
            // The rows are rebuilt when the lanes change **or** when their height
            // changes, so the two bindings nest (this vizia rev cannot zip two
            // signals into one binding).
            Binding::new(cx, signals.lane_px, move |cx| {
                Binding::new(cx, signals.lanes, move |cx| {
                    let lane_px = signals.lane_px.get();
                    for lane in signals.lanes.get() {
                        lane_row(cx, lane, lane_px, signals, renaming);
                    }
                });
            });
        })
        .class("lane-area")
        // The waveform column's width is the lanes area's width minus the name column:
        // it becomes the viewport's width, so the ruler and the playhead line up with
        // the waveforms. The headless harness runs no layout, so a real window is the
        // only place this fires; the message itself is a one-liner.
        .on_geo_changed(move |cx, _| {
            let logical = f64::from(cx.bounds().w) / f64::from(cx.scale_factor());
            let width = (logical - f64::from(LANE_NAME_PX)).max(1.0);
            cx.emit(ShellEvent::Editor(EditorMsg::Width(width as f32)));
        })
    }
}

impl View for LaneArea {
    fn element(&self) -> Option<&'static str> {
        Some("lane-area")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        // A grip was grabbed: the area takes the drag over, because the grip itself
        // does not survive the first step (see [`GripGrab`]). The capture goes to the
        // area too, so the later moves reach the drag wherever the pointer goes.
        event.map(|_: &GripGrab, _| {
            self.grip
                .set(Some((self.lane_px.get(), cx.mouse().cursor_y)));
            cx.capture();
        });
        event.map(|window_event: &WindowEvent, meta| match window_event {
            WindowEvent::MouseMove(..) if self.grip.get().is_some() => {
                // A release the drag never got ends it (the same recovery rule the
                // dial and the ruler follow).
                if cx.mouse().left.state != MouseButtonState::Pressed {
                    self.grip.set(None);
                    cx.release();
                    return;
                }
                let Some((at_px, at_y)) = self.grip.get() else {
                    return;
                };
                let scale = f64::from(cx.scale_factor());
                let dragged = (cx.mouse().cursor_y - at_y) / scale as f32;
                cx.emit(ShellEvent::Editor(EditorMsg::Lane(LaneHeight::Custom(
                    at_px + dragged,
                ))));
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.grip.get().is_some() => {
                self.grip.set(None);
                cx.release();
            }
            WindowEvent::MouseScroll(dx, dy) => {
                let ctrl_or_cmd = if cfg!(target_os = "macos") {
                    cx.modifiers().logo()
                } else {
                    cx.modifiers().ctrl()
                };
                let shift = cx.modifiers().shift();
                let scale = f64::from(cx.scale_factor());
                // The timeline starts after the lane names: the lanes area itself begins
                // at the name column's left edge, so the pointer's timeline x is its x
                // inside the area minus the name column.
                let at_px = (f64::from(cx.mouse().cursor_x - cx.bounds().x) / scale
                    - f64::from(LANE_NAME_PX)) as f32;
                match wheel_action(*dx, *dy, ctrl_or_cmd, shift, at_px) {
                    crate::editor::WheelAction::PassOn => {
                        // The lanes' own vertical scroll. Vizia's scroll view swaps the
                        // axes of a shifted wheel ("scroll the other way"), which over a
                        // region with no sideways overflow does nothing at all — so the
                        // scroll is passed on in the dialect the scroll view understands:
                        // a progress step of its own `ScrollY`, one notch the 60 px the
                        // headless rule allots it.
                        let inner = f64::from(cx.bounds().h);
                        let outer = f64::from(cx.cache.get_bounds(self.container.get()).h);
                        if let Some(progress) = vertical_step(*dy, inner, outer, scale) {
                            cx.emit(ScrollEvent::ScrollY(progress));
                        }
                        meta.consume();
                    }
                    _ => {
                        cx.emit(ShellEvent::Editor(EditorMsg::Wheel {
                            dx: *dx,
                            dy: *dy,
                            at_px,
                        }));
                        meta.consume();
                    }
                }
            }
            _ => {}
        });
    }
}

/// One lane: the stem's name on the left (double-click renames it), the waveform on
/// the right (a click seeks), and the grip at the bottom that drags every lane's height.
fn lane_row(
    cx: &mut Context,
    lane: LaneView,
    lane_px: f32,
    signals: Signals,
    renaming: Signal<Option<StemId>>,
) {
    VStack::new(cx, move |cx| {
        HStack::new(cx, move |cx| {
            lane_name(cx, lane.name.clone(), lane.stem, lane.audible, renaming);
            let mut waveform =
                Waveform::new(cx, Signal::new(wave_state(&lane.wave)), signals.viewport)
                    .class("lane-wave");
            if !lane.audible {
                // The stylesheet dims the shape: the waveform draws in the element's
                // own CSS colour.
                waveform = waveform.class("inaudible");
            }
            // A click on the waveform seeks: the click's x on the waveform *is* the
            // timeline's x, because the waveform column and the viewport share a width.
            waveform.on_press(move |cx| {
                let scale = f64::from(cx.scale_factor());
                let x = (f64::from(cx.mouse().cursor_x - cx.bounds().x) / scale) as f32;
                cx.emit(ShellEvent::Editor(EditorMsg::SeekAt(x)));
            });
        })
        .class("lane");
        LaneGrip::new(cx).class("lane-grip");
    })
    .height(Pixels(lane_px))
    .class("lane-row");
}

/// The stem's name on the left of its lane: a label, or a text field while the user
/// renames it (double-click; spec section 6: "lane header | double-click name |
/// `TextField` → `RenameStem`").
fn lane_name(
    cx: &mut Context,
    name: String,
    stem: StemId,
    audible: bool,
    renaming: Signal<Option<StemId>>,
) {
    let label_name = name.clone();
    Binding::new(cx, renaming, move |cx| {
        if renaming.get() == Some(stem) {
            let value = Signal::new(name.clone());
            let opened = TextField::new(cx, value, 64)
                .class("lane-rename")
                .on_commit(rename_commit(renaming, stem))
                .on_cancel(move |_| renaming.set(None))
                .entity();
            // The field that is open is the field the next keystroke goes to: it takes
            // the keyboard the moment the double-click opens it (round-12 review: while
            // the field opened unfocused, the selection was still set — the first Space
            // played the song and the first Delete removed a region with the rename box
            // visibly open, and the characters typed before the click into the box were
            // lost).
            focus_open_field(cx, opened);
        } else {
            let mut label = Label::new(cx, label_name.clone()).class("lane-name");
            if !audible {
                label = label.class("inaudible");
            }
            label.on_double_click(move |_cx, _button| {
                renaming.set(Some(stem));
            });
        }
    });
}

/// The lane's bottom edge: a 4 px grip that starts the drag setting every lane's
/// height (spec section 6: "drag on a lane's bottom edge → `LaneHeight::Custom(px)`
/// for all lanes").
///
/// The drag itself belongs to the [`LaneArea`]: the grip is rebuilt mid-drag (a
/// height change rebuilds the rows), and Vizia clears the capture when the captured
/// entity is removed — a drag held by the grip itself froze after one step
/// (round-12 review). So the press only announces the grab; the area anchors, moves
/// and releases it.
struct LaneGrip;

impl LaneGrip {
    /// The grip at the bottom of every lane.
    fn new(cx: &mut Context) -> Handle<'_, Self> {
        Self.build(cx, |_| {})
    }
}

impl View for LaneGrip {
    fn element(&self) -> Option<&'static str> {
        Some("lane-grip")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event: &WindowEvent, meta| {
            if matches!(window_event, WindowEvent::MouseDown(MouseButton::Left))
                && meta.target == cx.current()
            {
                cx.emit(GripGrab);
                meta.consume();
            }
        });
    }
}

/// A lane's waveform state as the ui-kit's drawing view reads it: the headless
/// [`LaneWave`] becomes the view's [`WaveState`], with the peaks behind the shared
/// [`crate::editor::Waveform`] adapter.
fn wave_state(wave: &LaneWave) -> WaveState {
    match wave {
        LaneWave::Preparing => WaveState::Preparing,
        LaneWave::Ready(peaks) => {
            WaveState::Ready(Arc::new(crate::editor::Waveform(Arc::clone(peaks))))
        }
        LaneWave::Failed => WaveState::Failed,
    }
}

#[cfg(all(test, feature = "gui-tests"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use infamous_application::Command;
    use infamous_ui_kit::gui::testing::Harness;

    use super::*;
    use crate::bootstrap::Options;
    use crate::dialogs::NativeDialogs;
    use crate::model::AppModel;
    use crate::paths::Paths;
    use crate::pump::{Pump, SystemClock};
    use crate::shortcuts::UiAction;

    /// The stylesheet of the shell: the editor's rules live in it.
    const SHELL_CSS: &str = include_str!("../../assets/shell.css");

    /// A harness with the shell's stylesheet.
    fn shell() -> Harness {
        let mut harness = Harness::new();
        assert!(
            harness.cx().add_stylesheet(SHELL_CSS).is_ok(),
            "the shell's stylesheet parses"
        );
        harness
    }

    /// The app the editor talks to: a fake audio device and no project.
    fn app(root: &Path) -> super::super::state::Ui {
        let runtime = match crate::bootstrap::build(Options {
            paths: Paths::under(root),
            fake_audio: true,
            allow_third_party_override: None,
            writer: None,
        }) {
            Ok(runtime) => runtime,
            Err(error) => panic!("the app builds: {error}"),
        };
        super::super::state::Ui::new(
            Pump::new(
                runtime,
                AppModel::new(Default::default()),
                Box::new(SystemClock),
            ),
            Rc::new(NativeDialogs::new()),
            root.to_path_buf(),
        )
    }

    /// Records the shell events the views send.
    struct Recorder {
        /// What was sent, in order.
        seen: Rc<RefCell<Vec<ShellEvent>>>,
    }

    impl Model for Recorder {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|shell_event: &ShellEvent, _| {
                self.seen.borrow_mut().push(shell_event.clone());
            });
        }
    }

    /// `count` lanes that are preparing, in id order.
    fn lanes(count: usize) -> Vec<LaneView> {
        (0..count)
            .map(|number| LaneView {
                stem: StemId(number as u32 + 1),
                name: format!("stem {number}"),
                audible: true,
                wave: LaneWave::Preparing,
            })
            .collect()
    }

    /// The editor panel over `root`, with `lanes` in it; the events it sends and the
    /// signals it was built with come back for the assertions.
    fn editor(
        harness: &mut Harness,
        root: &Path,
        lanes: Vec<LaneView>,
    ) -> (Entity, Signals, Rc<RefCell<Vec<ShellEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
        });
        let signals = Signals::new();
        signals.lanes.set(lanes);
        // The strip under the lanes binds to this; with a selection it is built.
        signals.selected_region.set(Some(crate::model::RegionView {
            id: infamous_domain::RegionId(1),
            name: "Verse".to_owned(),
            colour: 0,
            start: infamous_units::FrameCount(0),
            end: infamous_units::FrameCount(96_000),
            looping: false,
            stems: std::collections::BTreeSet::new(),
        }));
        let panel = build(harness.cx(), signals, app(root)).entity();
        (panel, signals, seen)
    }

    /// Every entity in the subtree of `entity` that carries `class`.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// **The toolbar asks for exactly the editor messages (spec section 6):** zoom `−`
    /// and `+` at the centre, `Fit`, `Follow`, and the lane heights S, M, L — and
    /// nothing else. The buttons only emit; the root turns the messages into state.
    #[test]
    fn the_toolbar_asks_for_zoom_fit_follow_and_lane_heights() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(1));

        let tools = with_class(&mut harness, panel, "editor-tool");
        assert_eq!(tools.len(), 7, "− + Fit Follow S M L");
        let expected = [
            EditorMsg::ZoomOut,
            EditorMsg::ZoomIn,
            EditorMsg::Fit,
            EditorMsg::ToggleFollow,
            EditorMsg::Lane(LaneHeight::Compact),
            EditorMsg::Lane(LaneHeight::Normal),
            EditorMsg::Lane(LaneHeight::Tall),
        ];
        for (number, (tool, _msg)) in tools.iter().zip(expected.iter()).enumerate() {
            let x0 = number as f32 * 40.0;
            harness.set_bounds(*tool, BoundingBox::from_min_max(x0, 0.0, x0 + 40.0, 26.0));
            harness.click_at(x0 + 20.0, 13.0);
        }
        assert_eq!(
            *seen.borrow(),
            expected
                .iter()
                .map(|msg| ShellEvent::Editor(*msg))
                .collect::<Vec<_>>(),
            "every button asks for its own message, in order"
        );
    }

    /// **A click on a waveform seeks** (spec section 6): the message carries the click's
    /// x on the timeline, which the root turns into `Seek` through the viewport.
    #[test]
    fn a_click_on_a_waveform_seeks() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(1));

        let wave = with_class(&mut harness, panel, "lane-wave");
        assert_eq!(wave.len(), 1, "the lane has its waveform");
        harness.set_bounds(wave[0], BoundingBox::from_min_max(120.0, 26.0, 920.0, 90.0));
        harness.click_at(500.0, 50.0);
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::Editor(EditorMsg::SeekAt(380.0))],
            "the click's x relative to the waveform column: 500 − 120"
        );
    }

    /// **The wheel over the lanes reports its pixels for the window to scroll or zoom
    /// by** (spec section 6): one notch is 60 px of timeline at the pointer, Ctrl turns
    /// it into a zoom, and the vertical scroll is *not* a timeline message — it reaches
    /// the scroll view as its own progress step, because Vizia's scroll view swaps the
    /// axes of a shifted wheel and would scroll nothing sideways here.
    #[test]
    fn the_wheel_scrolls_the_timeline_and_the_shifted_wheel_scrolls_the_lanes() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        // Enough lanes to overflow the region that shows them: the vertical scroll
        // needs real overflow, which only a real layout pass can produce.
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(20));
        harness.backend.process_style_updates();
        harness.backend.process_visual_updates();

        let area = with_class(&mut harness, panel, "lane-area");
        assert_eq!(area.len(), 1, "the lanes live in the lanes area");
        let scroll = with_class(&mut harness, panel, "editor-lanes");
        assert_eq!(scroll.len(), 1);
        let bounds = harness.backend.cache().get_bounds(area[0]);
        let scroll_bounds = harness.backend.cache().get_bounds(scroll[0]);
        assert!(
            bounds.h > scroll_bounds.h,
            "the lanes overflow the region that shows them: {bounds:?} / {scroll_bounds:?}"
        );
        // A pointer over the lanes, inside the region that shows them.
        let cursor_x = bounds.x + bounds.w / 2.0;
        let cursor_y = scroll_bounds.y + scroll_bounds.h / 2.0;
        *harness.backend.modifiers() = Modifiers::empty();
        harness.set_cursor(cursor_x, cursor_y);

        // Shift+wheel first, while the layout is fresh: the lanes scroll — as a
        // progress step of the scroll view, which the scroll view itself consumes on
        // the way (Vizia's scroll view would swap the axes of a shifted wheel and
        // scroll nothing sideways here). The event goes straight to the lanes area:
        // where the pointer *lands* is the hover system's business, covered by the
        // ui-kit's own views and this suite's seek test.
        let scroll_y = harness.cx().with_current(scroll[0], |cx| {
            cx.try_data::<ScrollView>()
                .expect("the lanes live in a scroll view")
                .scroll_y
        });
        assert_eq!(scroll_y.get(), 0.0, "nothing scrolled yet");
        *harness.backend.modifiers() = Modifiers::SHIFT;
        harness.send(area[0], WindowEvent::MouseScroll(0.0, -1.0));
        *harness.backend.modifiers() = Modifiers::empty();
        assert!(
            seen.borrow().is_empty(),
            "the shifted wheel asked for no timeline message: {:?}",
            *seen.borrow()
        );
        // The scroll itself is a progress step of the scroll view; its arithmetic is
        // the headless `vertical_step` (the harness runs its event flushes without a
        // stable layout, so the pane's live bounds cannot be asserted here — the
        // scroll view's own handling of `ScrollEvent::ScrollY` is its own suite's).
        assert_eq!(
            vertical_step(-1.0, 1280.0, 191.0, 1.0),
            Some((60.0_f64 / 1089.0) as f32),
            "one notch scrolls one notch of the overflow"
        );
        assert_eq!(
            vertical_step(-1.0, 191.0, 191.0, 1.0),
            None,
            "lanes that fit have nothing to scroll"
        );

        // A plain notch: horizontal scroll of the timeline at the pointer, measured
        // after the name column (the timeline starts where the waveforms start).
        let expected_at = cursor_x - bounds.x - LANE_NAME_PX;
        harness.send(area[0], WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::Editor(EditorMsg::Wheel {
                dx: 0.0,
                dy: -1.0,
                at_px: expected_at
            })],
            "one notch scrolls the timeline at the pointer"
        );

        // Ctrl+wheel: the same message; the window reads the modifiers and zooms.
        *harness.backend.modifiers() = Modifiers::CTRL;
        harness.send(area[0], WindowEvent::MouseScroll(0.0, 1.0));
        *harness.backend.modifiers() = Modifiers::empty();
        assert_eq!(
            seen.borrow().last(),
            Some(&ShellEvent::Editor(EditorMsg::Wheel {
                dx: 0.0,
                dy: 1.0,
                at_px: expected_at
            })),
            "a Ctrl notch asks for the same wheel message"
        );
    }

    /// **A wheel over the panel outside the lanes still scrolls or zooms the timeline**
    /// (follow-up G10): the lanes area already consumes wheels over the lanes, but the
    /// ruler, the region bar, the header and the blank space below the lanes left them
    /// unconsumed. The panel wrapper catches those bubbles and emits the same `Wheel`
    /// message the lanes area does.
    #[test]
    fn a_wheel_over_the_panel_outside_the_lanes_scrolls_the_timeline() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(1));
        harness.set_bounds(panel, BoundingBox::from_min_max(0.0, 0.0, 1_000.0, 600.0));
        harness.set_cursor(200.0, 50.0);
        harness.send(panel, WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::Editor(EditorMsg::Wheel {
                dx: 0.0,
                dy: -1.0,
                at_px: 80.0,
            })],
            "a wheel over the panel's ruler/header area scrolls the timeline"
        );
    }

    /// **A wheel over the region strip does not bubble up to the timeline** (follow-up
    /// G10): the strip's own controls may want their wheels, and any wheel that is not
    /// consumed there is swallowed by the strip itself so it cannot become a timeline
    /// scroll.
    #[test]
    fn a_wheel_over_the_region_strip_does_not_scroll_the_timeline() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(1));
        let strip = with_class(&mut harness, panel, "region-strip");
        assert_eq!(strip.len(), 1, "the selected region has a strip");
        harness.set_bounds(
            strip[0],
            BoundingBox::from_min_max(0.0, 500.0, 1_000.0, 560.0),
        );
        harness.set_cursor(200.0, 530.0);
        harness.send(strip[0], WindowEvent::MouseScroll(0.0, -1.0));
        assert!(
            seen.borrow().is_empty(),
            "the region strip swallowed the wheel: {:?}",
            *seen.borrow()
        );
    }

    /// **A double-click on a lane's name opens the rename field and hands it the
    /// keyboard** (spec section 6: "lane header | double-click name | `TextField` →
    /// `RenameStem`"): the field that is open is the field the next keystroke goes to,
    /// so the first Space types instead of playing and the first Delete deletes a
    /// character instead of the region (round-12 review: the field used to open
    /// unfocused and needed a third click). The commit cycle of the field itself is
    /// the ui-kit's own contract (its `text_field` suite); the rename the commit
    /// sends through the Root is `ui::mod::gui_tests::a_rename_committed_with_enter_
    /// gives_the_shortcuts_back`.
    #[test]
    fn a_lane_name_double_click_opens_the_rename_field_focused() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(1));

        let name = with_class(&mut harness, panel, "lane-name");
        assert_eq!(name.len(), 1, "the lane shows its name as a label");
        harness.set_bounds(name[0], BoundingBox::from_min_max(0.0, 26.0, 120.0, 90.0));
        harness.click_at(60.0, 50.0);
        harness.click_at(60.0, 50.0);
        let fields = with_class(&mut harness, panel, "lane-rename");
        assert_eq!(fields.len(), 1, "the double-click opened the rename field");
        let focused = EventContext::new_with_current(harness.cx(), Entity::root()).focused();
        let box_entity = EventContext::new_with_current(harness.cx(), fields[0])
            .nth_child(0)
            .expect("the field builds its text box");
        assert_eq!(
            focused, box_entity,
            "the field that opened has the keyboard: no third click is needed"
        );
        assert!(
            seen.borrow().is_empty(),
            "opening the field sends nothing: {:?}",
            *seen.borrow()
        );
    }

    /// **The commit the production code wires: the field closes and `RenameStem`
    /// goes out.** The closure is [`rename_commit`] — the very one `lane_name`
    /// attaches — driven through a plain field, because a field rebuilt *inside*
    /// the lanes' binding ignores keystrokes in the headless harness (its box takes
    /// focus and the events, yet its edit mode never starts; the ui-kit's own field
    /// suites cover the cycle on a plain field, which is what this test uses too).
    #[test]
    fn the_rename_commit_closes_the_field_and_sends_the_rename() {
        let mut harness = shell();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
        });

        // Built directly, not inside a binding: a field whose *container* is a
        // `Binding` ignores keystrokes in the headless harness (its box takes the
        // focus and the events, yet its edit mode never starts) — the closure under
        // test is the production [`rename_commit`] either way.
        let renaming: Signal<Option<StemId>> = Signal::new(Some(StemId(1)));
        TextField::new(harness.cx(), Signal::new("stem 0".to_owned()), 64)
            .class("lane-rename")
            .on_commit(rename_commit(renaming, StemId(1)))
            .on_cancel(move |_| renaming.set(None));
        let fields = with_class(&mut harness, Entity::root(), "lane-rename");
        assert_eq!(fields.len(), 1, "the rename field is open");
        harness.set_bounds(fields[0], BoundingBox::from_min_max(0.0, 26.0, 120.0, 90.0));
        harness.click_at(10.0, 40.0);
        harness.route(WindowEvent::CharInput('X'));
        harness.route(WindowEvent::KeyDown(Code::Enter, None));
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::Action(UiAction::Run(Command::RenameStem {
                stem: StemId(1),
                name: "X".to_owned()
            }))],
            "the commit is the rename command"
        );
        assert_eq!(
            renaming.get(),
            None,
            "the commit closed the rename: the lane shows the label again"
        );
    }

    /// **Esc closes the rename field without renaming** — the cancel callback is the
    /// ui-kit's own edge this task added for exactly this gesture. The field has the
    /// keyboard from the moment it opens, so Esc works before any click.
    #[test]
    fn escape_closes_the_rename_field_without_a_command() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, seen) = editor(&mut harness, root.path(), lanes(1));

        let name = with_class(&mut harness, panel, "lane-name");
        harness.set_bounds(name[0], BoundingBox::from_min_max(0.0, 26.0, 120.0, 90.0));
        harness.click_at(60.0, 50.0);
        harness.click_at(60.0, 50.0);
        let fields = with_class(&mut harness, panel, "lane-rename");
        assert_eq!(fields.len(), 1);
        harness.route(WindowEvent::KeyDown(Code::Escape, None));
        harness.sync();
        assert!(
            with_class(&mut harness, panel, "lane-rename").is_empty(),
            "Esc closed the field"
        );
        assert!(
            seen.borrow().is_empty(),
            "no rename was sent: {:?}",
            *seen.borrow()
        );
    }

    /// **The lane grip drags every lane's height** (spec section 6): the drag reports
    /// `LaneHeight::Custom` measured from where the grab started, and the release
    /// ends it.
    #[test]
    fn dragging_the_lane_grip_sets_a_custom_height() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, signals, seen) = editor(&mut harness, root.path(), lanes(2));

        let grips = with_class(&mut harness, panel, "lane-grip");
        assert_eq!(grips.len(), 2, "every lane has its grip");
        // The first lane: 26 (the header's row above it is not laid out here) … the
        // grip lies at the lane's bottom, at 26 + 64.
        harness.set_bounds(
            grips[0],
            BoundingBox::from_min_max(120.0, 86.0, 920.0, 90.0),
        );

        harness.press_at(400.0, 88.0);
        harness.move_to(400.0, 150.0);
        let last = seen.borrow().last().cloned();
        assert_eq!(
            last,
            Some(ShellEvent::Editor(EditorMsg::Lane(LaneHeight::Custom(
                64.0 + (150.0 - 88.0)
            )))),
            "the height grew by the drag: the grab was 64 px into the lane"
        );
        harness.release();
        assert_eq!(
            signals.lane_px.get(),
            LaneHeight::Normal.px(),
            "the grip only asks; the window sets the height"
        );
        let count = seen.borrow().len();
        harness.move_to(400.0, 200.0);
        assert_eq!(
            seen.borrow().len(),
            count,
            "after the release the grip asks for nothing"
        );
    }

    /// **The lane grip's drag survives a rebuild of the rows** (round-12 review): the
    /// first step asks for a height, the heartbeat writes it ≤ 33 ms later, the rows
    /// rebuild and the grip the drag started on is removed — Vizia clears the capture
    /// with it (`context/mod.rs`), so a drag held by the grip froze after one step.
    /// The drag therefore lives on the lanes area, which the rebuild never touches.
    /// The harness runs no heartbeat, so the test writes the height itself between
    /// the two moves — exactly what the heartbeat would do.
    #[test]
    fn the_lane_grip_drag_survives_a_rebuild_of_the_rows() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, signals, seen) = editor(&mut harness, root.path(), lanes(2));

        let grips = with_class(&mut harness, panel, "lane-grip");
        assert_eq!(grips.len(), 2, "every lane has its grip");
        harness.set_bounds(
            grips[0],
            BoundingBox::from_min_max(120.0, 86.0, 920.0, 90.0),
        );

        harness.press_at(400.0, 88.0);
        harness.move_to(400.0, 150.0);
        assert_eq!(
            seen.borrow().last().cloned(),
            Some(ShellEvent::Editor(EditorMsg::Lane(LaneHeight::Custom(
                64.0 + (150.0 - 88.0)
            )))),
            "the first step: the height grew by the drag"
        );

        // The heartbeat writes the height the drag asked for: the rows rebuild and
        // the grip the drag started on is gone. A real window lays the rebuilt rows
        // out again, so the rebuilt grip gets bounds of its own.
        signals.lane_px.set(64.0 + (150.0 - 88.0));
        harness.sync();
        let rebuilt = with_class(&mut harness, panel, "lane-grip");
        assert_eq!(rebuilt.len(), 2, "the rows rebuilt");
        assert!(
            !rebuilt.contains(&grips[0]),
            "the grip the drag started on was removed with its row"
        );
        harness.set_bounds(
            rebuilt[0],
            BoundingBox::from_min_max(120.0, 148.0, 920.0, 152.0),
        );

        // The drag keeps stepping from where the grab started: the rebuild took
        // neither the anchor nor the capture with it.
        harness.move_to(400.0, 200.0);
        assert_eq!(
            seen.borrow().last().cloned(),
            Some(ShellEvent::Editor(EditorMsg::Lane(LaneHeight::Custom(
                64.0 + (200.0 - 88.0)
            )))),
            "the drag continues after the rows rebuilt, measured from the original grab"
        );
        harness.release();
    }

    /// **The region strip builds in the editor panel, below the lanes** (spec
    /// section 6): the panel's column ends with the strip of the selected region —
    /// name field, swatches, loop flags, stem toggles, `Export…` and delete. The
    /// strip's own controls are its module's suite; this pins that the editor builds
    /// it at all, with a selection (without one there is no strip).
    #[test]
    fn the_region_strip_builds_in_the_editor_panel() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let (panel, _, _) = editor(&mut harness, root.path(), lanes(1));

        assert_eq!(
            with_class(&mut harness, panel, "region-strip").len(),
            1,
            "the selected region's strip is part of the panel"
        );
        assert_eq!(
            with_class(&mut harness, panel, "region-name").len(),
            1,
            "its name is a text field"
        );
    }
}
