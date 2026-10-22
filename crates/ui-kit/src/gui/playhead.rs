//! The playhead: a one-pixel line at the pump's position.

use vizia_core::prelude::*;

use crate::timeline::Viewport;

/// The playhead over the timeline: one element whose `left` follows `position` and which
/// hides while the position is outside the view.
pub struct Playhead {
    /// The line's `left` in logical px, `None` while the position is outside the view.
    ///
    /// The viewport and position signals are not stored: the bindings keep their own
    /// copies (a `Signal` is `Copy`) and this line signal is the only state the view
    /// itself reads.
    line: Signal<Option<f32>>,
}

impl Playhead {
    /// The playhead over `viewport`, drawn at `position` in frames; both signals move
    /// the line.
    pub fn new(
        cx: &mut Context,
        viewport: Signal<Viewport>,
        position: Signal<u64>,
    ) -> Handle<'_, Self> {
        let line = Signal::new(line_of(&viewport.get(), position.get()));
        let drawn = line;
        Self { line }.build(cx, move |cx| {
            // Two signals, one rebuild: this vizia rev cannot zip two signals into a
            // single binding, so the bindings nest — the outer re-subscribes the inner
            // whenever the viewport changes.
            Binding::new(cx, viewport, move |cx| {
                Binding::new(cx, position, move |cx| {
                    let here = line_of(&viewport.get(), position.get());
                    // Compare-then-set: `Signal::set` has no equality short-circuit.
                    drawn.set_if_changed(here);
                    Element::new(cx)
                        .class("playhead-line")
                        .position_type(PositionType::Absolute)
                        .left(Pixels(here.unwrap_or(0.0)))
                        .display(here.is_some());
                });
            });
        })
    }

    /// The line's `left` in logical px, `None` while the position is outside the view.
    pub fn line(&self) -> Option<f32> {
        self.line.get()
    }
}

impl View for Playhead {
    fn element(&self) -> Option<&'static str> {
        Some("playhead")
    }
}

/// Where the line is: `position`'s pixel, `None` when it lies outside the view.
fn line_of(viewport: &Viewport, position: u64) -> Option<f32> {
    let px = viewport.px_of(position);
    (px >= 0.0 && px <= viewport.width_px()).then_some(px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;
    use crate::timeline::Viewport;

    #[test]
    fn the_line_follows_the_position_and_hides_outside_the_view() {
        let mut h = Harness::new();
        let view = Signal::new(Viewport::new(1_000_000, 1_000.0, 128.0)); // 1 000 frames per px
        let position = Signal::new(250_000_u64);
        let e = Playhead::new(h.cx(), view, position).entity();
        h.sync();
        let state = |h: &mut Harness| {
            h.cx()
                .with_current(e, |cx| cx.try_data::<Playhead>().map(|p| p.line()))
        };
        assert_eq!(state(&mut h), Some(Some(250.0)));
        let mut zoomed = view.get();
        zoomed.zoom_at(0.0, 100.0); // clamped to 128 frames per px: 0 … 128 000 are visible
        view.set(zoomed);
        h.sync();
        assert_eq!(state(&mut h), Some(None), "hidden outside the view");
        position.set(64_000);
        h.sync();
        assert_eq!(state(&mut h), Some(Some(500.0)));
    }
}
