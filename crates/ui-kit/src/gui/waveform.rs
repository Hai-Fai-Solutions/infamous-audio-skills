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
    /// What was last requested for redraw: the peaks behind `Ready` and the viewport; a
    /// change of either is a new picture. The peaks are kept as the `Arc` itself rather
    /// than as its address: holding the drawn payload pins its block, so `Arc::ptr_eq`
    /// tells two payloads apart by identity while a bare address could be handed to the
    /// next allocation once the old payload was dropped (`Ready(A)` drawn → `Preparing`
    /// frees A → `Ready(B)` lands on A's address in the same 30 Hz tick → the key matched
    /// and the lane kept A's pixels until the next viewport change). The price is that a
    /// replaced payload lives one tick longer — until the tick re-keys the view.
    drawn: (Option<Arc<dyn PeakLevels + Send + Sync>>, Viewport),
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
        let drawn = (ready_payload(&state.get()), viewport.get());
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
            let peaks = ready_payload(&state);
            let viewport = self.viewport.get();
            // The peaks compare by identity (`Arc::ptr_eq`), the viewport by value:
            // either changing is a new picture, and `Signal::set` has no equality
            // short-circuit of its own to catch it.
            if !same_peaks(&peaks, &self.drawn.0) || viewport != self.drawn.1 {
                self.drawn = (peaks, viewport);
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

/// The peaks a state carries, for the redraw key; `Preparing` and `Failed` carry none.
fn ready_payload(state: &WaveState) -> Option<Arc<dyn PeakLevels + Send + Sync>> {
    match state {
        WaveState::Ready(data) => Some(Arc::clone(data)),
        _ => None,
    }
}

/// Whether two keys name the same picture: the very same `Arc` (by address — `ptr_eq`
/// reads the data address of the trait object, so no thin-pointer cast is needed), or
/// neither state carrying peaks at all. Two different payloads never compare equal, even
/// when a dropped payload's block was handed to the next allocation.
fn same_peaks(
    a: &Option<Arc<dyn PeakLevels + Send + Sync>>,
    b: &Option<Arc<dyn PeakLevels + Send + Sync>>,
) -> bool {
    match (a, b) {
        (Some(one), Some(other)) => Arc::ptr_eq(one, other),
        (None, None) => true,
        _ => false,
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

    /// Forgets what the window was asked to redraw, so the next assertion is about a new
    /// request (the same drain `a_viewport_change_requests_a_redraw` does).
    fn clear_redraws(h: &mut Harness) {
        if let Some(window) = h.cx().windows.get_mut(&Entity::root()) {
            window.redraw_list.clear();
        }
    }

    /// Whether the window was asked to redraw `entity` since the last [`clear_redraws`].
    fn redraw_requested(h: &mut Harness, entity: Entity) -> bool {
        h.cx()
            .windows
            .get(&Entity::root())
            .is_some_and(|window| window.redraw_list.contains(&entity))
    }

    /// A payload that occupies `target`'s address when the allocator hands the block
    /// straight back (same size, just released — the usual case), so a test can build the
    /// ABA an address key would fall for. It never *requires* the match: a view that pins
    /// the address cannot be handed it at all, and the last candidate is just as new.
    fn reuse_address(target: usize) -> Arc<dyn PeakLevels + Send + Sync> {
        let mut candidate = Arc::new(Flat);
        for _ in 0..64 {
            if Arc::as_ptr(&candidate) as *const () as usize == target {
                break;
            }
            candidate = Arc::new(Flat);
        }
        candidate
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
    fn a_new_peaks_payload_redraws_after_the_old_one_is_dropped() {
        // The ABA the address key fell for: `Ready(A)` is drawn, the app sets
        // `Preparing` (which drops A) and a cached `.peaks` file finishes before the next
        // 30 Hz tick, so the tick only ever sees `Ready(B)` — at A's just-freed address,
        // if the allocator hands the block back. An address key then matches and the lane
        // keeps drawing A's pixels; the previous payload must be told apart by identity.
        let mut h = Harness::new();
        let state = Signal::new(WaveState::Preparing);
        let viewport = Signal::new(Viewport::new(1_280, 10.0, 128.0));
        let w = Waveform::new(h.cx(), state, viewport).entity();
        h.sync();

        let first = Arc::new(Flat);
        let first_address = Arc::as_ptr(&first) as *const () as usize;
        state.set(WaveState::Ready(first));
        h.sync();
        clear_redraws(&mut h);

        // Between two ticks: the state passes through `Preparing` (freeing A's block)
        // and the new payload arrives without the view ever being ticked in between.
        state.set(WaveState::Preparing);
        let second = reuse_address(first_address);
        state.set(WaveState::Ready(second));
        h.sync();

        assert!(
            redraw_requested(&mut h, w),
            "new peaks are a new picture: the lane must be redrawn"
        );
    }

    #[test]
    fn the_drawn_payload_is_kept_alive_so_its_address_cannot_be_reused() {
        // Why the redraw key compares `Arc`s instead of addresses: holding the payload
        // that was last drawn pins its block, so no later `Ready` can ever land on the
        // same address while it is still the key. Dropping it (the old `usize` key)
        // leaves the address free — which is exactly the ABA above.
        let mut h = Harness::new();
        let state = Signal::new(WaveState::Preparing);
        let viewport = Signal::new(Viewport::new(1_280, 10.0, 128.0));
        let w = Waveform::new(h.cx(), state, viewport).entity();
        h.sync();

        let first = Arc::new(Flat);
        let pinned = Arc::downgrade(&first);
        state.set(WaveState::Ready(first));
        h.sync();
        clear_redraws(&mut h);
        // The signal no longer holds it; only the view's redraw key can — read before the
        // tick below, which is what finally lets go of the old payload.
        state.set(WaveState::Preparing);
        assert!(
            pinned.upgrade().is_some(),
            "the lane still draws this payload, so it must keep it (and its address) alive"
        );
        h.sync();
        assert!(
            redraw_requested(&mut h, w),
            "preparing hides the peaks: a picture the lane no longer draws"
        );
    }

    #[test]
    fn a_viewport_change_requests_a_redraw() {
        let mut h = Harness::new();
        let viewport = Signal::new(Viewport::new(1_280, 10.0, 128.0));
        let w = Waveform::new(h.cx(), Signal::new(WaveState::Preparing), viewport).entity();
        h.sync();
        // Drain what the first tick asked for, so the assertion below is about this change.
        clear_redraws(&mut h);
        viewport.set(Viewport::new(1_280, 20.0, 128.0));
        h.sync();
        assert!(
            redraw_requested(&mut h, w),
            "a new viewport is a new picture: the lane must be redrawn"
        );
    }
}
