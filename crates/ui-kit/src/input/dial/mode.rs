//! How a dial turns input into target values: continuous or stepped.

use std::fmt::Debug;

use crate::binding::ParamMeta;
use crate::input::ControlKey;
use crate::value::Normalized;

/// The part of dial behaviour that differs between a free-running and a stepped dial.
///
/// Every method returns or reads the binding's normalised value; the model decides whether a
/// returned target differs from the current value and emits the effects.
pub(super) trait DialMode: Debug {
    /// Where the head is drawn on the sweep, `0..=1`.
    fn position(&self, meta: &ParamMeta, value: Normalized) -> Normalized;
    /// The plain value shown for `value`.
    fn plain(&self, meta: &ParamMeta, value: Normalized) -> f32;
    /// Tick mark positions; empty for a continuous dial.
    fn ticks(&self) -> Vec<Normalized>;
    /// The target of a double click, when this mode has one of its own: a stepped dial
    /// rests on the step nearest the default. `None` means the parameter's default applies.
    fn reset_target(&self, meta: &ParamMeta) -> Option<Normalized>;
    /// A drag started: forget leftover travel.
    fn drag_started(&mut self);
    /// The pointer moved `up` pixels upwards (negative downwards).
    fn drag(&mut self, meta: &ParamMeta, value: Normalized, up: f32, fine: bool) -> Normalized;
    /// The wheel moved `notches` upwards.
    fn scroll(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        notches: f32,
        fine: bool,
    ) -> Normalized;
    /// The wheel was idle: forget leftover scroll.
    fn scroll_ended(&mut self);
    /// The target of a key press, when this mode has key semantics of its own: a stepped
    /// dial moves one whole step. `None` means the shared key steps of a continuous
    /// control apply.
    fn step_key(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        key: ControlKey,
    ) -> Option<Normalized>;
}
