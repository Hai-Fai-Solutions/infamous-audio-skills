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
    /// The target of a double click.
    fn reset_target(&self, meta: &ParamMeta) -> Normalized;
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
    /// A key press.
    fn key(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        key: ControlKey,
        fine: bool,
    ) -> Normalized;
}
