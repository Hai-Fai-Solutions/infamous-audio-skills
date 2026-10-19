//! The free-running dial: every position in the range is allowed.

use super::mode::DialMode;
use crate::binding::ParamMeta;
use crate::input::{ControlKey, DRAG_PER_PIXEL, SCROLL_PER_NOTCH, fine_factor};
use crate::value::Normalized;

/// Stateless continuous behaviour.
#[derive(Debug, Default)]
pub(super) struct ContinuousMode;

impl DialMode for ContinuousMode {
    fn position(&self, _meta: &ParamMeta, value: Normalized) -> Normalized {
        value
    }

    fn plain(&self, meta: &ParamMeta, value: Normalized) -> f32 {
        meta.range().to_plain(value)
    }

    fn ticks(&self) -> Vec<Normalized> {
        Vec::new()
    }

    fn reset_target(&self, _meta: &ParamMeta) -> Option<Normalized> {
        // A continuous dial has no steps: the parameter's default applies.
        None
    }

    fn drag_started(&mut self) {}

    fn drag(&mut self, _meta: &ParamMeta, value: Normalized, up: f32, fine: bool) -> Normalized {
        value.offset(up * DRAG_PER_PIXEL * fine_factor(fine))
    }

    fn scroll(
        &mut self,
        _meta: &ParamMeta,
        value: Normalized,
        notches: f32,
        fine: bool,
    ) -> Normalized {
        value.offset(notches * SCROLL_PER_NOTCH * fine_factor(fine))
    }

    fn scroll_ended(&mut self) {}

    fn step_key(
        &mut self,
        _meta: &ParamMeta,
        _value: Normalized,
        _key: ControlKey,
    ) -> Option<Normalized> {
        // A continuous dial has no steps: the shared key steps apply.
        None
    }
}
