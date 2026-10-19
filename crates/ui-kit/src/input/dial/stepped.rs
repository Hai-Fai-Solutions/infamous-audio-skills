//! The stepped dial: the value always rests on one of a list of steps.

use super::mode::DialMode;
use crate::binding::ParamMeta;
use crate::input::{ControlKey, STEPPED_FINE_PIXELS_PER_STEP, STEPPED_PIXELS_PER_STEP};
use crate::value::{Normalized, Steps};

/// Stepped behaviour: travel and wheel notches accumulate into whole steps.
#[derive(Debug)]
pub(super) struct SteppedMode {
    steps: Steps,
    drag_travel: f32,
    scroll_travel: f32,
}

impl SteppedMode {
    pub(super) fn new(steps: Steps) -> Self {
        Self {
            steps,
            drag_travel: 0.0,
            scroll_travel: 0.0,
        }
    }

    fn index(&self, meta: &ParamMeta, value: Normalized) -> usize {
        self.steps.nearest(meta.range().to_plain(value))
    }

    fn normalized_of(&self, meta: &ParamMeta, index: usize) -> Normalized {
        meta.range().to_normalized(self.steps.value(index))
    }

    fn moved_by(&self, meta: &ParamMeta, value: Normalized, delta: i32) -> Normalized {
        let index = self.index(meta, value);
        self.normalized_of(meta, self.steps.step_by(index, delta))
    }
}

/// Takes the whole part out of `travel` in units of `unit`, keeping the remainder in `travel`.
/// A non-finite `travel` is a poisoned accumulator: reset it and take nothing (M2).
fn take_whole(travel: &mut f32, unit: f32) -> i32 {
    if !travel.is_finite() {
        *travel = 0.0;
        return 0;
    }
    let whole = (*travel / unit).trunc();
    *travel -= whole * unit;
    whole as i32
}

impl DialMode for SteppedMode {
    fn position(&self, meta: &ParamMeta, value: Normalized) -> Normalized {
        self.steps.position(self.index(meta, value))
    }

    fn plain(&self, meta: &ParamMeta, value: Normalized) -> f32 {
        self.steps.value(self.index(meta, value))
    }

    fn ticks(&self) -> Vec<Normalized> {
        (0..self.steps.len())
            .map(|i| self.steps.position(i))
            .collect()
    }

    fn reset_target(&self, meta: &ParamMeta) -> Option<Normalized> {
        // A stepped dial rests on the step nearest the default.
        Some(self.normalized_of(meta, self.steps.nearest(meta.default_plain())))
    }

    fn drag_started(&mut self) {
        self.drag_travel = 0.0;
    }

    fn drag(&mut self, meta: &ParamMeta, value: Normalized, up: f32, fine: bool) -> Normalized {
        let unit = if fine {
            STEPPED_FINE_PIXELS_PER_STEP
        } else {
            STEPPED_PIXELS_PER_STEP
        };
        self.drag_travel += up;
        let whole = take_whole(&mut self.drag_travel, unit);
        self.moved_by(meta, value, whole)
    }

    fn scroll(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        notches: f32,
        _fine: bool,
    ) -> Normalized {
        self.scroll_travel += notches;
        let whole = take_whole(&mut self.scroll_travel, 1.0);
        self.moved_by(meta, value, whole)
    }

    fn scroll_ended(&mut self) {
        self.scroll_travel = 0.0;
    }

    fn step_key(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        key: ControlKey,
    ) -> Option<Normalized> {
        let index = self.index(meta, value);
        let next = match key {
            ControlKey::Up | ControlKey::PageUp => self.steps.step_by(index, 1),
            ControlKey::Down | ControlKey::PageDown => self.steps.step_by(index, -1),
            ControlKey::Home => 0,
            ControlKey::End => self.steps.len() - 1,
        };
        Some(self.normalized_of(meta, next))
    }
}
