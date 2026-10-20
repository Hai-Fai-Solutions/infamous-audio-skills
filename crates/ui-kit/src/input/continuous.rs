//! Constants and key handling shared by the dial and the slider.

use crate::value::Normalized;

/// Normalised change per pixel of vertical drag on a continuous dial (full range in 200 px).
pub(crate) const DRAG_PER_PIXEL: f32 = 1.0 / 200.0;
/// Multiplier applied while the fine-adjust modifier is held.
pub(crate) const FINE_FACTOR: f32 = 0.1;
/// Normalised change per scroll notch.
pub const SCROLL_PER_NOTCH: f32 = 0.01;
/// Normalised change per arrow key press.
pub(crate) const KEY_STEP: f32 = 0.01;
/// Normalised change per Page key press.
pub(crate) const KEY_PAGE: f32 = 0.1;
/// Drag distance that moves a stepped dial by one step.
pub(crate) const STEPPED_PIXELS_PER_STEP: f32 = 24.0;
/// Drag distance per step while the fine-adjust modifier is held: twice
/// [`STEPPED_PIXELS_PER_STEP`](STEPPED_PIXELS_PER_STEP), i.e. fine halves the drag sensitivity.
pub(crate) const STEPPED_FINE_PIXELS_PER_STEP: f32 = 48.0;

/// Keys every control understands. The view maps Left/Right to Down/Up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKey {
    /// Arrow up or right.
    Up,
    /// Arrow down or left.
    Down,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Home: the minimum.
    Home,
    /// End: the maximum.
    End,
}

/// `FINE_FACTOR` when `fine`, otherwise 1.
pub(crate) fn fine_factor(fine: bool) -> f32 {
    if fine { FINE_FACTOR } else { 1.0 }
}

/// Converts a physical-pixel pointer position to logical pixels (V2: window events
/// and `cx.mouse()` carry physical pixels; `cx.scale_factor()` is the divisor). A
/// scale that is not finite or not positive means one; a non-finite `physical` is
/// passed through — the model drops it.
pub fn logical(physical: f32, scale: f64) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        physical / (scale as f32)
    } else {
        physical
    }
}

/// Where a key press takes a continuous control that is at `current`.
pub fn key_target(current: Normalized, key: ControlKey, fine: bool) -> Normalized {
    let factor = fine_factor(fine);
    match key {
        ControlKey::Up => current.offset(KEY_STEP * factor),
        ControlKey::Down => current.offset(-KEY_STEP * factor),
        ControlKey::PageUp => current.offset(KEY_PAGE * factor),
        ControlKey::PageDown => current.offset(-KEY_PAGE * factor),
        ControlKey::Home => Normalized::MIN,
        ControlKey::End => Normalized::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Normalized, b: f32) {
        assert!((a.get() - b).abs() < 1e-6, "{} != {b}", a.get());
    }

    #[test]
    fn arrows_page_and_ends() {
        let mid = Normalized::new(0.5);
        close(key_target(mid, ControlKey::Up, false), 0.51);
        close(key_target(mid, ControlKey::Down, false), 0.49);
        close(key_target(mid, ControlKey::PageUp, false), 0.6);
        close(key_target(mid, ControlKey::PageDown, false), 0.4);
        close(key_target(mid, ControlKey::Home, false), 0.0);
        close(key_target(mid, ControlKey::End, false), 1.0);
    }

    #[test]
    fn the_fine_modifier_scales_arrows_and_pages_but_not_the_ends() {
        let mid = Normalized::new(0.5);
        close(key_target(mid, ControlKey::Up, true), 0.501);
        close(key_target(mid, ControlKey::PageUp, true), 0.51);
        close(key_target(mid, ControlKey::End, true), 1.0);
    }

    #[test]
    fn keys_clamp_at_the_ends() {
        close(key_target(Normalized::MAX, ControlKey::Up, false), 1.0);
        close(
            key_target(Normalized::MIN, ControlKey::PageDown, false),
            0.0,
        );
    }

    #[test]
    fn logical_divides_by_the_scale() {
        assert_eq!(logical(200.0, 2.0), 100.0);
        assert_eq!(logical(100.0, 1.0), 100.0);
    }

    #[test]
    fn a_bad_scale_means_one() {
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(logical(100.0, scale), 100.0);
        }
    }
}
