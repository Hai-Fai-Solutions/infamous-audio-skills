//! The Vizia view of one lane's waveform: it draws the visible columns of
//! [`wave_shape`](crate::timeline::wave_shape) in the CSS colour of the element, so the
//! theme decides the colour. Three states: preparing, ready, no waveform.

use std::cell::RefCell;
use std::sync::Arc;

use vizia_core::prelude::*;
use vizia_core::vg;

use super::sync::SyncTick;
use crate::timeline::{Column, PeakLevels, Viewport, columns, wave_shape};

/// The three states a lane's waveform can be in.
#[derive(Clone)]
pub enum WaveState {
    /// The peaks job for the lane has not finished yet.
    Preparing,
    /// The peaks are here; the lane draws them.
    Ready(Arc<dyn PeakLevels + Send + Sync>),
    /// There is no waveform to draw (no peaks and no job).
    Failed,
}

/// One lane's waveform, fed by a [`WaveState`] and a [`Viewport`] signal.
pub struct Waveform {
    state: Signal<WaveState>,
    viewport: Signal<Viewport>,
    /// The label's text: "preparing…", "no waveform" or empty when ready.
    note: Signal<String>,
    /// Column scratch buffer, reused every draw so a redraw allocates nothing.
    columns: RefCell<Vec<Column>>,
    /// What was last requested for redraw: the peaks behind `Ready` (as a pointer, to
    /// tell two peak sets apart) and the viewport. A change of either is a new picture.
    drawn: (Option<usize>, Viewport),
}

impl Waveform {
    /// Builds the waveform element over the caller's `state` and `viewport` signals.
    ///
    /// A child label (`waveform-note`) shows "preparing…" or "no waveform" and is hidden
    /// while ready; the `inaudible` class is the caller's to toggle
    /// (`.toggle_class("inaudible", …)`), it dims the shape via the stylesheet.
    pub fn new(
        cx: &mut Context,
        state: Signal<WaveState>,
        viewport: Signal<Viewport>,
    ) -> Handle<'_, Self> {
        let note = Signal::new(note_text(&state.get()));
        let drawn = (ready_key(&state.get()), viewport.get());
        Self {
            state,
            viewport,
            note,
            columns: RefCell::new(Vec::new()),
            drawn,
        }
        .build(cx, move |cx| {
            Label::new(cx, note)
                .class("waveform-note")
                // Empty when ready: an empty label takes no space and reads nothing aloud.
                .display(note.map(|text| !text.is_empty()));
        })
    }
}

impl View for Waveform {
    fn element(&self) -> Option<&'static str> {
        Some("waveform")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        // The sync tick (30 Hz) is when the view pulls the signals, like the meter, the
        // dial and the slider do: `Signal::set` runs no code of its own here.
        event.map(|_: &SyncTick, _| {
            let state = self.state.get();
            let text = note_text(&state);
            // Compare-then-set: `Signal::set` has no equality short-circuit, and the tick
            // runs 30 times a second.
            if self.note.get() != text {
                self.note.set(text);
            }
            let key = (ready_key(&state), self.viewport.get());
            if key != self.drawn {
                self.drawn = key;
                cx.needs_redraw();
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        cx.draw_background(canvas);
        if let WaveState::Ready(data) = self.state.get() {
            let viewport = self.viewport.get();
            let scale = cx.scale_factor();
            let bounds = cx.bounds();
            // One column per logical pixel; the editor keeps the viewport's width equal
            // to the lane's logical width, so the shape ends where the lane does.
            let shape = {
                let mut buffer = self.columns.borrow_mut();
                columns(&*data, &viewport, &mut buffer);
                wave_shape(&buffer, 0.0, 0.0, viewport.width_px(), bounds.h / scale)
            };
            if let Some(&(first_x, first_y)) = shape.top.first() {
                let mut path = vg::PathBuilder::new();
                path.move_to((bounds.x + first_x * scale, bounds.y + first_y * scale));
                for &(px, py) in &shape.top[1..] {
                    path.line_to((bounds.x + px * scale, bounds.y + py * scale));
                }
                // Close the shape along the bottom, right to left.
                for &(px, py) in shape.bottom.iter().rev() {
                    path.line_to((bounds.x + px * scale, bounds.y + py * scale));
                }
                path.close();
                let path = path.detach();
                let mut paint = vg::Paint::default();
                // The CSS `color` of the element: the theme decides the colour.
                paint.set_color(cx.font_color());
                paint.set_anti_alias(true);
                canvas.draw_path(&path, &paint);
            }
        }
        cx.draw_border(canvas);
    }
}

/// The label text for a state.
fn note_text(state: &WaveState) -> String {
    match state {
        WaveState::Preparing => "preparing…".to_owned(),
        WaveState::Ready(_) => String::new(),
        WaveState::Failed => "no waveform".to_owned(),
    }
}

/// A key that tells two `Ready` payloads apart (their `Arc` addresses): a redraw needs
/// new peaks even when the note text stays empty. `Preparing` and `Failed` carry nothing.
fn ready_key(state: &WaveState) -> Option<usize> {
    match state {
        // The cast hops through a thin pointer: the payload is a trait object.
        WaveState::Ready(data) => Some(Arc::as_ptr(data) as *const () as usize),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vizia_core::prelude::*;

    use super::{WaveState, Waveform};
    use crate::gui::testing::Harness;
    use crate::timeline::{PeakLevels, Viewport};

    struct Flat;
    impl PeakLevels for Flat {
        fn frames(&self) -> u64 {
            1_280
        }
        fn level_count(&self) -> usize {
            1
        }
        fn bucket_frames(&self, _: usize) -> u64 {
            128
        }
        fn level_len(&self, _: usize) -> usize {
            10
        }
        fn pair(&self, _: usize, _: usize) -> (i16, i16) {
            (-100, 100)
        }
    }

    fn note_text_of(h: &mut Harness, entity: Entity) -> Option<String> {
        h.cx()
            .with_current(entity, |cx| cx.try_data::<Waveform>().map(|w| w.note.get()))
    }

    #[test]
    fn the_note_follows_the_state() {
        let mut h = Harness::new();
        let state = Signal::new(WaveState::Preparing);
        let view = Signal::new(Viewport::new(1_280, 10.0, 128.0));
        let w = Waveform::new(h.cx(), state, view).entity();
        h.sync();
        assert_eq!(note_text_of(&mut h, w).as_deref(), Some("preparing…"));
        state.set(WaveState::Failed);
        h.sync();
        assert_eq!(note_text_of(&mut h, w).as_deref(), Some("no waveform"));
        state.set(WaveState::Ready(Arc::new(Flat)));
        h.sync();
        assert_eq!(note_text_of(&mut h, w).as_deref(), Some(""));
    }

    #[test]
    fn the_element_is_named_waveform_for_the_stylesheet() {
        let mut h = Harness::new();
        let w = Waveform::new(
            h.cx(),
            Signal::new(WaveState::Preparing),
            Signal::new(Viewport::new(1, 1.0, 128.0)),
        )
        .entity();
        // The real public read of an element name: `Context` has no `element()`, the
        // stylesheet-facing name is found through the event context.
        let cx = EventContext::new_with_current(h.cx(), w);
        assert_eq!(
            cx.get_entity_by_element_id("waveform"),
            Some(w),
            "a `waveform` element selector must match the lane"
        );
    }

    #[test]
    fn a_viewport_change_requests_a_redraw() {
        let mut h = Harness::new();
        let viewport = Signal::new(Viewport::new(1_280, 10.0, 128.0));
        let w = Waveform::new(h.cx(), Signal::new(WaveState::Preparing), viewport).entity();
        h.sync();
        // Drain what the first tick asked for, so the assertion below is about this change.
        if let Some(window) = h.cx().windows.get_mut(&Entity::root()) {
            window.redraw_list.clear();
        }
        viewport.set(Viewport::new(1_280, 20.0, 128.0));
        h.sync();
        assert!(
            h.cx()
                .windows
                .get(&Entity::root())
                .is_some_and(|window| window.redraw_list.contains(&w)),
            "a new viewport is a new picture: the lane must be redrawn"
        );
    }
}
