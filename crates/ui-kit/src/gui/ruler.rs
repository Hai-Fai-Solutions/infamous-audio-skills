//! The ruler: labelled ticks, a click to seek, a drag to set the loop.

use std::cell::RefCell;
use std::rc::Rc;

use vizia_core::prelude::*;

use super::timeline_event::TimelineEvent;
use crate::input::logical;
use crate::timeline::{Viewport, ticks};

/// The narrowest gap two tick labels get — the same 80 px the headless ruler tests
/// measure against. The widest label form (`M:SS.mmm`) is about 50 logical px at
/// font-size 11, so labels can never overlap, and a short project that fills the view
/// is labelled in whole seconds.
const MIN_TICK_PX: f32 = 80.0;
/// Pointer movement (either axis) that turns a press into a loop drag; a press that
/// stays within the slack is a click that seeks.
const CLICK_SLACK_PX: f32 = 3.0;

/// The ruler over the timeline: it draws the tick labels of
/// [`ticks`](crate::timeline::ticks) for its viewport and turns pointer gestures into
/// [`TimelineEvent`]s — a press that never moved is a
/// [`Seek`](TimelineEvent::Seek), a drag is a [`LoopPreview`](TimelineEvent::LoopPreview)
/// while moving and a [`LoopSet`](TimelineEvent::LoopSet) on release.
pub struct Ruler {
    viewport: Signal<Viewport>,
    /// The press that may become a loop drag: the press x in logical px relative to the
    /// ruler, the frame under it, and whether the pointer moved past [`CLICK_SLACK_PX`].
    drag: Option<(f32, u64, bool)>,
    /// The last range previewed, so a lost release can still close the loop.
    last_preview: Option<(u64, u64)>,
    /// The tick texts the ruler built; the test-only accessor reads them, so the field
    /// itself is only touched by tests.
    #[allow(dead_code)]
    labels: Rc<RefCell<Vec<String>>>,
}

impl Ruler {
    /// The ruler over `viewport`, labelled for a `rate` Hz project, showing `loop_range`
    /// when there is one; the viewport and the loop rebuild the ticks.
    pub fn new(
        cx: &mut Context,
        viewport: Signal<Viewport>,
        rate: u32,
        loop_range: Signal<Option<(u64, u64)>>,
    ) -> Handle<'_, Self> {
        let labels = Rc::new(RefCell::new(Vec::new()));
        let built = Rc::clone(&labels);
        Self {
            viewport,
            drag: None,
            last_preview: None,
            labels,
        }
        .build(cx, move |cx| {
            // Two signals, one rebuild: this vizia rev cannot zip two signals into a
            // single binding, so the bindings nest — the outer re-subscribes the inner
            // whenever the viewport changes.
            Binding::new(cx, viewport, move |cx| {
                // The binding builder is `Fn` — it may run again on the next change —
                // so the inner binding gets its own handle to the label buffer.
                let for_inner = Rc::clone(&built);
                Binding::new(cx, loop_range, move |cx| {
                    build_ticks(cx, &viewport.get(), rate, loop_range.get(), &for_inner);
                });
            });
        })
        .navigable(true)
    }

    /// The cursor relative to the ruler in logical px (`cx.mouse()` and `cx.bounds()`
    /// share physical px, so the subtraction happens before the conversion).
    fn pointer(&self, cx: &EventContext) -> (f32, f32) {
        let scale = f64::from(cx.scale_factor());
        let bounds = cx.bounds();
        (
            logical(cx.mouse().cursor_x - bounds.x, scale),
            logical(cx.mouse().cursor_y - bounds.y, scale),
        )
    }

    /// Whether the press at `press_x` never moved past [`CLICK_SLACK_PX`] to `x`.
    fn unmoved(&self, press_x: f32, x: f32) -> bool {
        (x - press_x).abs() <= CLICK_SLACK_PX
    }

    /// Ends the drag the way a release would — closing the loop over the last previewed
    /// range; the recovery path for a release the window saw but the ruler never got.
    fn end_drag(&mut self, cx: &mut EventContext) {
        cx.release();
        let Some((_, _, moved)) = self.drag.take() else {
            return;
        };
        if moved && let Some((start, end)) = self.last_preview.take() {
            cx.emit(TimelineEvent::LoopSet { start, end });
        }
    }
}

impl View for Ruler {
    fn element(&self) -> Option<&'static str> {
        Some("ruler")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event: &WindowEvent, meta| {
            // A widget acts on the events addressed to it (the same rule the dial and
            // the slider follow). Its children are pointer-transparent — the stylesheet
            // sets `pointer-events: none` — so the target is the ruler itself.
            if meta.target != cx.current() {
                return;
            }
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    let (x, _) = self.pointer(cx);
                    let frame = self.viewport.get().frame_at(x);
                    self.drag = Some((x, frame, false));
                    self.last_preview = None;
                    cx.capture();
                    // Esc and shortcuts reach the ruler only while it has focus.
                    cx.focus_with_visibility(false);
                }
                WindowEvent::MouseMove(_, _) => {
                    // A move with the button up is a release the ruler never got: end
                    // the drag instead of looping on (the dial's recovery rule).
                    if self.drag.is_some() && cx.mouse().left.state != MouseButtonState::Pressed {
                        self.end_drag(cx);
                        return;
                    }
                    let Some((press_x, anchor, moved)) = self.drag else {
                        return;
                    };
                    let (x, _) = self.pointer(cx);
                    if !moved && self.unmoved(press_x, x) {
                        return;
                    }
                    self.drag = Some((press_x, anchor, true));
                    let frame = self.viewport.get().frame_at(x);
                    let (start, end) = ordered(anchor, frame);
                    self.last_preview = Some((start, end));
                    cx.emit(TimelineEvent::LoopPreview { start, end });
                }
                WindowEvent::MouseUp(MouseButton::Left) => {
                    cx.release();
                    let Some((press_x, anchor, moved)) = self.drag.take() else {
                        return;
                    };
                    let (x, _) = self.pointer(cx);
                    if !moved && self.unmoved(press_x, x) {
                        cx.emit(TimelineEvent::Seek(anchor));
                    } else {
                        let frame = self.viewport.get().frame_at(x);
                        let (start, end) = ordered(anchor, frame);
                        cx.emit(TimelineEvent::LoopSet { start, end });
                    }
                }
                _ => {}
            }
        });
    }
}

/// The loop a drag between two frames asks for, ordered however the drag went.
fn ordered(a: u64, b: u64) -> (u64, u64) {
    (a.min(b), a.max(b))
}

/// Rebuilds the ruler's children: one label per tick and, when there is a loop, an
/// element spanning it; the tick texts go to `labels` for the test accessor.
fn build_ticks(
    cx: &mut Context,
    viewport: &Viewport,
    rate: u32,
    loop_range: Option<(u64, u64)>,
    labels: &Rc<RefCell<Vec<String>>>,
) {
    let ticks = ticks(viewport, rate, MIN_TICK_PX);
    *labels.borrow_mut() = ticks.iter().map(|tick| tick.label.clone()).collect();
    for tick in ticks {
        Label::new(cx, tick.label)
            .class("ruler-tick")
            .position_type(PositionType::Absolute)
            .left(Pixels(tick.px));
    }
    if let Some((start, end)) = loop_range {
        let width = viewport.width_px();
        let x0 = viewport.px_of(start).clamp(0.0, width);
        let x1 = viewport.px_of(end).clamp(0.0, width);
        Element::new(cx)
            .class("ruler-loop")
            .position_type(PositionType::Absolute)
            .left(Pixels(x0))
            .width(Pixels((x1 - x0).max(0.0)));
    }
}

impl Ruler {
    /// The tick labels currently shown — a test-only accessor: a view test reads
    /// state, not pixels. It sits below the class-settling code on purpose: the CSS
    /// contract scanner reads a file only up to its first `#[cfg(test)]`.
    #[cfg(test)]
    pub fn labels(&self) -> Vec<String> {
        self.labels.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::gui::timeline_event::recorder::Recorder;
    use crate::timeline::Viewport;

    fn ruler(h: &mut Harness, total: u64) -> (Entity, Rc<RefCell<Vec<TimelineEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        Recorder(Rc::clone(&seen)).build(h.cx());
        let view = Signal::new(Viewport::new(total, 1_000.0, 128.0));
        let e = Ruler::new(h.cx(), view, 48_000, Signal::new(None)).entity();
        h.set_bounds(
            e,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 1_000.0,
                h: 22.0,
            },
        );
        (e, seen)
    }

    #[test]
    fn a_click_seeks() {
        let mut h = Harness::new();
        let (_, seen) = ruler(&mut h, 128_000);
        h.click_at(250.0, 10.0);
        assert_eq!(seen.borrow().as_slice(), &[TimelineEvent::Seek(32_000)]);
    }

    #[test]
    fn a_drag_sets_an_ordered_loop() {
        for (from, to) in [(100.0, 300.0), (300.0, 100.0)] {
            let mut h = Harness::new();
            let (_, seen) = ruler(&mut h, 128_000);
            h.press_at(from, 10.0);
            h.move_to(to, 10.0);
            h.release();
            let seen = seen.borrow();
            assert!(
                seen.iter()
                    .any(|e| matches!(e, TimelineEvent::LoopPreview { .. }))
            );
            assert_eq!(
                seen.last(),
                Some(&TimelineEvent::LoopSet {
                    start: 12_800,
                    end: 38_400
                })
            );
        }
    }

    #[test]
    fn a_click_at_a_scaled_offset_seeks_the_frame_under_the_cursor() {
        // Bounds and cursor share physical pixels (V2): at scale 2 with the ruler's
        // origin at physical x 100, the press at logical x 250 (frame 32 000) arrives
        // as physical x 600. Converting the cursor before subtracting the bounds reads
        // x 200 — frame 25 600 (round-4 coordinate bug).
        let mut h = Harness::new();
        let (e, seen) = ruler(&mut h, 128_000);
        h.set_scale_factor(2.0);
        h.set_bounds(
            e,
            BoundingBox {
                x: 100.0,
                y: 44.0,
                w: 2_000.0,
                h: 44.0,
            },
        );
        h.click_at(600.0, 66.0);
        assert_eq!(seen.borrow().as_slice(), &[TimelineEvent::Seek(32_000)]);
    }

    #[test]
    fn the_ticks_are_labelled_in_seconds() {
        let mut h = Harness::new();
        let (e, _) = ruler(&mut h, 48_000 * 10);
        h.sync();
        let labels: Vec<String> = h.cx().with_current(e, |cx| {
            cx.try_data::<Ruler>()
                .map(|r| r.labels())
                .unwrap_or_default()
        });
        assert_eq!(
            &labels[..3],
            &["0:00".to_owned(), "0:01".to_owned(), "0:02".to_owned()]
        );
    }
}
