//! The core every continuous control shares: the value, the gesture tracker, the settle window.
//!
//! The dial and the slider differ in their drag maths, their stepped travel and their track
//! fractions; everything else — the bound value, the `Begin`/`Set`/`End` pairing, the settle
//! window after a gesture and the enabled flag — is the same, and lives here.

use super::continuous::{ControlKey, key_target};
use super::effect::Effect;
use super::gesture::GestureTracker;
use super::settle::Settle;
use crate::binding::ParamMeta;
use crate::value::Normalized;

/// What every continuous control shares: the bound parameter's metadata, the value, the gesture
/// tracker, the settle window and the enabled flag.
#[derive(Debug)]
pub(crate) struct Scalar {
    meta: ParamMeta,
    value: Normalized,
    gesture: GestureTracker,
    settle: Settle,
    enabled: bool,
}

impl Scalar {
    /// A control for `meta`, starting at the parameter's default.
    pub(crate) fn new(meta: ParamMeta) -> Self {
        let value = meta.default_normalized();
        Self {
            meta,
            value,
            gesture: GestureTracker::default(),
            settle: Settle::default(),
            enabled: true,
        }
    }

    /// The parameter description.
    pub(crate) fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    /// The binding's normalised value.
    pub(crate) fn value(&self) -> Normalized {
        self.value
    }

    /// True when the control accepts input.
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Takes a value from the host. Ignored while the user holds the control, and while the
    /// settle window is open.
    pub(crate) fn set_host_value(&mut self, value: Normalized) {
        if self.gesture.is_open() {
            return;
        }
        if !self.settle.accept(value) {
            return;
        }
        self.value = value;
    }

    /// Enables or disables input; disabling mid-gesture ends it.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        if !enabled {
            self.gesture.end(&mut out);
            self.settle.ended();
        }
        self.enabled = enabled;
        out
    }

    /// Opens a gesture.
    pub(crate) fn begin(&mut self, out: &mut Vec<Effect>) {
        self.gesture.begin(out);
    }

    /// Closes the gesture and opens the settle window, so a lagging host value cannot snap
    /// the control back to an old one.
    pub(crate) fn end(&mut self, out: &mut Vec<Effect>) {
        self.gesture.end(out);
        self.settle.ended();
    }

    /// A change inside the current gesture, opening one if needed.
    pub(crate) fn move_to(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.settle.wrote(target);
            self.gesture.set(target, out);
        }
    }

    /// A one-shot change: a whole gesture (`Begin`, `Set`, `End`), or just a `Set` inside a
    /// gesture that is already open.
    pub(crate) fn complete(&mut self, target: Normalized) -> Vec<Effect> {
        let mut out = Vec::new();
        if target != self.value {
            self.value = target;
            self.settle.wrote(target);
            self.gesture.complete(target, &mut out);
            if !self.gesture.is_open() {
                self.settle.ended();
            }
        }
        out
    }

    /// A key press: the shared key steps, as one whole gesture.
    pub(crate) fn key(&mut self, key: ControlKey, fine: bool) -> Vec<Effect> {
        let target = key_target(self.value, key, fine);
        self.complete(target)
    }

    /// A double click: back to the parameter's default.
    pub(crate) fn reset(&mut self) -> Vec<Effect> {
        let target = self.meta.default_normalized();
        self.complete(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::settle::SETTLE_TICKS;
    use crate::value::{ValueFormat, ValueRange};

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    fn scalar() -> Scalar {
        Scalar::new(
            ParamMeta::continuous(
                "wet",
                "Wet",
                ValueRange::linear(0.0, 100.0).unwrap(),
                50.0,
                ValueFormat::Percent { precision: 0 },
            )
            .unwrap(),
        )
    }

    #[test]
    fn a_key_press_is_one_whole_gesture() {
        let mut scalar = scalar();
        assert_eq!(
            scalar.key(ControlKey::PageUp, false),
            vec![Effect::Begin, Effect::Set(n(0.6)), Effect::End]
        );
        assert!((scalar.value().get() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn the_fine_modifier_shrinks_the_key_step() {
        let mut scalar = scalar();
        assert_eq!(
            scalar.key(ControlKey::Up, true),
            vec![Effect::Begin, Effect::Set(n(0.501)), Effect::End]
        );
        assert!((scalar.value().get() - 0.501).abs() < 1e-6);
    }

    #[test]
    fn a_key_press_that_changes_nothing_is_an_empty_gesture() {
        let mut scalar = scalar();
        scalar.key(ControlKey::End, false);
        assert!(
            scalar.key(ControlKey::End, false).is_empty(),
            "a key press at the end moves nothing, so there is no gesture"
        );
    }

    #[test]
    fn a_reset_goes_back_to_the_default() {
        let mut scalar = scalar();
        scalar.key(ControlKey::End, false);
        assert_eq!(
            scalar.reset(),
            vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]
        );
        assert!((scalar.value().get() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_complete_change_is_a_whole_gesture() {
        let mut scalar = scalar();
        assert_eq!(
            scalar.complete(n(0.7)),
            vec![Effect::Begin, Effect::Set(n(0.7)), Effect::End]
        );
        assert!((scalar.value().get() - 0.7).abs() < 1e-6);
    }

    #[test]
    fn a_complete_change_inside_an_open_gesture_only_sets() {
        let mut scalar = scalar();
        let mut out = Vec::new();
        scalar.begin(&mut out);
        assert_eq!(out, vec![Effect::Begin]);
        assert_eq!(
            scalar.complete(n(0.7)),
            vec![Effect::Set(n(0.7))],
            "an open gesture is not cut in half"
        );
    }

    #[test]
    fn disabling_mid_gesture_ends_it() {
        let mut scalar = scalar();
        let mut out = Vec::new();
        scalar.begin(&mut out);
        assert_eq!(scalar.set_enabled(false), vec![Effect::End]);
        assert!(!scalar.is_enabled());
    }

    #[test]
    fn a_host_value_is_ignored_while_the_gesture_is_open() {
        let mut scalar = scalar();
        let mut out = Vec::new();
        scalar.begin(&mut out);
        scalar.set_host_value(n(0.9));
        assert!(
            (scalar.value().get() - 0.5).abs() < 1e-6,
            "the user holds the control, so the host does not"
        );
    }

    #[test]
    fn the_settle_window_swallows_a_stale_host_value() {
        let mut scalar = scalar();
        scalar.key(ControlKey::End, false);
        scalar.set_host_value(n(0.1));
        assert!(
            (scalar.value().get() - 1.0).abs() < 1e-6,
            "the stale host value is ignored right after the gesture"
        );
        for _ in 0..SETTLE_TICKS {
            scalar.set_host_value(n(0.1));
        }
        assert!(
            (scalar.value().get() - 0.1).abs() < 1e-6,
            "the host value wins once the settle window closes"
        );
    }
}
