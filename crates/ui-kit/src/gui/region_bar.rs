//! The region bar: coloured spans in rows, hit-tested drags that move, resize and create.

use vizia_core::prelude::*;

use super::timeline_event::{RegionLabel, TimelineEvent};
use crate::input::logical;
use crate::timeline::{Drag, DragOutcome, Hit, RegionBox, RegionLayout, Viewport, hit, layout};

/// Row pitch and box height in logical px, and how many rows the bar stacks before it
/// counts the rest into a `+N` label.
const ROW_PX: f32 = 18.0;
const BOX_HEIGHT: f32 = 16.0;
const MAX_ROWS: usize = 3;
/// The eight colour classes; the stylesheet colours each with its `--ui-region-N`
/// token. A colour slot outside the palette wraps around.
const COLOUR_CLASSES: [&str; 8] = ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7"];
/// Pointer movement (either axis) that turns a press into a drag; a press that stays
/// within the slack is a click.
const CLICK_SLACK_PX: f32 = 3.0;

/// The region bar: it draws [`RegionLabel`]s as coloured boxes in up to
/// [`MAX_ROWS`] stacked rows and turns pointer gestures into [`TimelineEvent`]s.
///
/// The gesture language (spec section 6): a press anywhere opens
/// [`RegionGestureBegin`](TimelineEvent::RegionGestureBegin) (once the pointer moves),
/// moves emit [`RegionDrag`](TimelineEvent::RegionDrag) only when the request changed,
/// the release emits [`RegionGestureEnd`](TimelineEvent::RegionGestureEnd), Esc emits
/// [`RegionGestureCancel`](TimelineEvent::RegionGestureCancel) and swallows the release,
/// a press that never moved is a [`RegionClicked`](TimelineEvent::RegionClicked), and a
/// double-click is a [`RegionLoop`](TimelineEvent::RegionLoop).
pub struct RegionBar {
    viewport: Signal<Viewport>,
    regions: Signal<Vec<RegionLabel>>,
    /// The press that may become a drag: the drag itself, the press point in logical px
    /// relative to the bar, and whether the pointer has moved past [`CLICK_SLACK_PX`].
    drag: Option<(Drag, (f32, f32), bool)>,
    /// The hit under the press, for the click that a press without movement becomes.
    hit: Hit,
    /// The last outcome sent, so a drag only emits when it changed.
    last: Option<DragOutcome>,
    /// Set by Esc: the release that follows emits nothing.
    cancelled: bool,
    /// The layout the current press hit-tested against.
    layout: RegionLayout,
}

impl RegionBar {
    /// The bar over `viewport` drawing `regions`; both signals rebuild the boxes.
    pub fn new(
        cx: &mut Context,
        viewport: Signal<Viewport>,
        regions: Signal<Vec<RegionLabel>>,
    ) -> Handle<'_, Self> {
        Self {
            viewport,
            regions,
            drag: None,
            hit: Hit::Empty,
            last: None,
            cancelled: false,
            layout: RegionLayout::default(),
        }
        .build(cx, move |cx| {
            // Two signals, one rebuild: this vizia rev cannot zip two signals into a
            // single binding, so the bindings nest — the outer re-subscribes the inner
            // whenever the viewport changes.
            Binding::new(cx, viewport, move |cx| {
                Binding::new(cx, regions, move |cx| {
                    build_boxes(cx, &viewport.get(), &regions.get());
                });
            });
        })
        .navigable(true)
    }

    /// The cursor relative to the bar in logical px (`cx.mouse()` and `cx.bounds()`
    /// share physical px, so the subtraction happens before the conversion).
    fn pointer(&self, cx: &EventContext) -> (f32, f32) {
        let scale = f64::from(cx.scale_factor());
        let bounds = cx.bounds();
        (
            logical(cx.mouse().cursor_x - bounds.x, scale),
            logical(cx.mouse().cursor_y - bounds.y, scale),
        )
    }

    /// The region under the grab, as the drag needs its original span.
    fn original(&self, key: u32) -> Option<(u64, u64)> {
        self.regions
            .get()
            .iter()
            .find(|label| label.key == key)
            .map(|label| (label.start, label.end))
    }

    /// Ends the gesture the way a release would; the recovery path for a release the
    /// window saw but the bar never got.
    fn end_gesture(&mut self, cx: &mut EventContext) {
        cx.release();
        let Some((_, _, moved)) = self.drag.take() else {
            return;
        };
        if !self.cancelled && moved {
            cx.emit(TimelineEvent::RegionGestureEnd);
        }
    }
}

impl View for RegionBar {
    fn element(&self) -> Option<&'static str> {
        Some("region-bar")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event: &WindowEvent, meta| {
            // A widget acts on the events addressed to it (the same rule the dial and
            // the slider follow). Its children are pointer-transparent — the stylesheet
            // sets `pointer-events: none` — so the target is the bar itself.
            if meta.target != cx.current() {
                return;
            }
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    let (x, y) = self.pointer(cx);
                    let viewport = self.viewport.get();
                    let regions = self.regions.get();
                    self.layout = layout(&boxes_of(&regions), &viewport, MAX_ROWS);
                    let row = (y / ROW_PX) as usize;
                    self.hit = hit(&self.layout, x, row);
                    let original = match self.hit {
                        Hit::Empty => None,
                        Hit::Body(key) | Hit::LeftEdge(key) | Hit::RightEdge(key) => {
                            self.original(key)
                        }
                    };
                    let frame = viewport.frame_at(x);
                    self.drag = Some((Drag::begin(self.hit, frame, original), (x, y), false));
                    self.last = None;
                    self.cancelled = false;
                    cx.capture();
                    // Esc reaches the bar only while it has focus.
                    cx.focus_with_visibility(false);
                }
                WindowEvent::MouseMove(_, _) => {
                    // A move with the button up is a release the bar never got: end the
                    // gesture instead of dragging on (the dial's recovery rule).
                    if self.drag.is_some() && cx.mouse().left.state != MouseButtonState::Pressed {
                        self.end_gesture(cx);
                        return;
                    }
                    let Some((drag, (press_x, _), moved)) = self.drag else {
                        return;
                    };
                    if self.cancelled {
                        return;
                    }
                    let (x, _) = self.pointer(cx);
                    if !moved && (x - press_x).abs() <= CLICK_SLACK_PX {
                        return;
                    }
                    if !moved {
                        self.drag = Some((drag, (press_x, 0.0), true));
                        cx.emit(TimelineEvent::RegionGestureBegin);
                    }
                    let viewport = self.viewport.get();
                    let outcome = drag.update(viewport.frame_at(x), viewport.total_frames());
                    if outcome != DragOutcome::Nothing && Some(outcome) != self.last {
                        self.last = Some(outcome);
                        cx.emit(TimelineEvent::RegionDrag(outcome));
                    }
                }
                WindowEvent::MouseUp(MouseButton::Left) => {
                    cx.release();
                    let Some((_, _, moved)) = self.drag.take() else {
                        return;
                    };
                    if self.cancelled {
                        return;
                    }
                    if moved {
                        cx.emit(TimelineEvent::RegionGestureEnd);
                        return;
                    }
                    // No movement: a click — select the hit region; empty space clicks
                    // nothing.
                    match self.hit {
                        Hit::Body(key) | Hit::LeftEdge(key) | Hit::RightEdge(key) => {
                            cx.emit(TimelineEvent::RegionClicked(key));
                        }
                        Hit::Empty => {}
                    }
                }
                WindowEvent::KeyDown(Code::Escape, _) => {
                    // Esc cancels only a drag that moved; a press that never moved is a
                    // click, and cancelling it would swallow the selection.
                    if matches!(self.drag, Some((_, _, true))) {
                        cx.emit(TimelineEvent::RegionGestureCancel);
                        self.cancelled = true;
                    }
                }
                WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    // The second press of a double click never arrives (Vizia replaces
                    // it with this event), so the layout is recomputed from the signals.
                    let (x, y) = self.pointer(cx);
                    let regions = self.regions.get();
                    let placed = layout(&boxes_of(&regions), &self.viewport.get(), MAX_ROWS);
                    let row = (y / ROW_PX) as usize;
                    match hit(&placed, x, row) {
                        Hit::Body(key) | Hit::LeftEdge(key) | Hit::RightEdge(key) => {
                            cx.emit(TimelineEvent::RegionLoop(key));
                        }
                        Hit::Empty => {}
                    }
                }
                _ => {}
            }
        });
    }
}

/// The regions as the layout wants them.
fn boxes_of(regions: &[RegionLabel]) -> Vec<RegionBox> {
    regions
        .iter()
        .map(|label| RegionBox {
            key: label.key,
            start: label.start,
            end: label.end,
        })
        .collect()
}

/// Rebuilds the boxes: one absolutely positioned element per placed region with a name
/// label inside, and a `+N` label when rows ran out.
fn build_boxes(cx: &mut Context, viewport: &Viewport, regions: &[RegionLabel]) {
    let placed = layout(&boxes_of(regions), viewport, MAX_ROWS);
    for span in &placed.placed {
        let Some(label) = regions.iter().find(|label| label.key == span.key) else {
            continue;
        };
        // The colour class is picked from the table (a `format!` cannot go through
        // `class`, which takes a `&'static str`), so the CSS contract scanner reads
        // the eight literals from this comment: `.class("c0")`, `.class("c1")`,
        // `.class("c2")`, `.class("c3")`, `.class("c4")`, `.class("c5")`, `.class("c6")`,
        // `.class("c7")` — the way it reads `inaudible` in `waveform.rs`.
        let width = (span.x1 - span.x0).max(0.0);
        let element = Element::new(cx)
            .class("region-box")
            .class(COLOUR_CLASSES[(label.colour as usize) % COLOUR_CLASSES.len()])
            .toggle_class("selected", label.selected)
            // "Hatched past the end" (spec section 9) is this opacity: Vizia CSS has no
            // pattern fill, so the stylesheet dims the box instead.
            .toggle_class("past-end", label.past_end)
            .position_type(PositionType::Absolute)
            .left(Pixels(span.x0))
            .width(Pixels(width))
            .top(Pixels(span.row as f32 * ROW_PX))
            .height(Pixels(BOX_HEIGHT))
            .entity();
        cx.with_current(element, |cx| {
            Label::new(cx, label.name.clone()).class("region-name");
        });
    }
    if placed.hidden > 0 {
        Label::new(cx, format!("+{}", placed.hidden))
            .class("region-more")
            .position_type(PositionType::Absolute);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::gui::timeline_event::recorder::Recorder;
    use crate::timeline::{DragOutcome, Viewport};

    fn bar(
        h: &mut Harness,
        regions: Vec<RegionLabel>,
    ) -> (Entity, Rc<RefCell<Vec<TimelineEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        Recorder(Rc::clone(&seen)).build(h.cx());
        // 1 000 px over 128 000 frames: 128 frames per pixel.
        let view = Signal::new(Viewport::new(128_000, 1_000.0, 128.0));
        let e = RegionBar::new(h.cx(), view, Signal::new(regions)).entity();
        h.set_bounds(
            e,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 1_000.0,
                h: 54.0,
            },
        );
        (e, seen)
    }

    fn label(key: u32, start_px: u64, end_px: u64) -> RegionLabel {
        RegionLabel {
            key,
            start: start_px * 128,
            end: end_px * 128,
            name: format!("R{key}"),
            colour: 0,
            selected: false,
            past_end: false,
        }
    }

    #[test]
    fn a_drag_on_empty_space_creates_a_region_in_one_gesture() {
        let mut h = Harness::new();
        let (_, seen) = bar(&mut h, vec![]);
        h.press_at(100.0, 5.0);
        h.move_to(300.0, 5.0);
        h.release();
        let seen = seen.borrow();
        assert_eq!(seen.first(), Some(&TimelineEvent::RegionGestureBegin));
        assert!(
            seen.contains(&TimelineEvent::RegionDrag(DragOutcome::Create {
                start: 12_800,
                end: 38_400
            }))
        );
        assert_eq!(seen.last(), Some(&TimelineEvent::RegionGestureEnd));
    }

    #[test]
    fn a_short_click_selects_instead_of_moving() {
        let mut h = Harness::new();
        let (_, seen) = bar(&mut h, vec![label(4, 100, 300)]);
        h.click_at(200.0, 5.0);
        assert_eq!(seen.borrow().as_slice(), &[TimelineEvent::RegionClicked(4)]);
    }

    #[test]
    fn escape_cancels_the_drag_and_the_release_emits_nothing() {
        let mut h = Harness::new();
        let (e, seen) = bar(&mut h, vec![label(4, 100, 300)]);
        h.press_at(200.0, 5.0);
        h.move_to(250.0, 5.0);
        h.send(e, WindowEvent::KeyDown(Code::Escape, None));
        h.release();
        let seen = seen.borrow();
        assert_eq!(seen.last(), Some(&TimelineEvent::RegionGestureCancel));
        assert!(!seen.contains(&TimelineEvent::RegionGestureEnd));
    }

    #[test]
    fn a_double_click_asks_for_the_region_loop() {
        let mut h = Harness::new();
        let (_, seen) = bar(&mut h, vec![label(4, 100, 300)]);
        h.click_at(200.0, 5.0);
        h.click_at(200.0, 5.0);
        assert!(seen.borrow().contains(&TimelineEvent::RegionLoop(4)));
    }

    #[test]
    fn a_click_at_a_scaled_offset_hits_the_row_under_the_cursor() {
        // Bounds and cursor share physical pixels (V2): at scale 2 the bar's origin is
        // physical (100, 100), so the press at logical (200, 25) — inside region 4,
        // stacked in row 1 — arrives as physical (500, 150). Converting the cursor
        // before subtracting the bounds reads that press as y −25: the cast saturates
        // to row 0 and the click selects region 1 instead (round-4 coordinate bug).
        let mut h = Harness::new();
        let (e, seen) = bar(&mut h, vec![label(1, 0, 400), label(4, 100, 300)]);
        h.set_scale_factor(2.0);
        h.set_bounds(
            e,
            BoundingBox {
                x: 100.0,
                y: 100.0,
                w: 2_000.0,
                h: 108.0,
            },
        );
        h.click_at(500.0, 150.0);
        assert_eq!(
            seen.borrow().as_slice(),
            &[TimelineEvent::RegionClicked(4)],
            "the press is inside region 4 in row 1"
        );
    }

    #[test]
    fn each_region_box_carries_its_colour_class() {
        let mut h = Harness::new();
        let mut l = label(1, 0, 10);
        l.colour = 5;
        let (e, _) = bar(&mut h, vec![l]);
        h.sync();
        let cx = EventContext::new_with_current(h.cx(), e);
        assert_eq!(cx.get_entities_by_class("c5").len(), 1);
    }
}
