//! An on/off control.

use crate::input::settle::Settle;
use crate::input::{Effect, GestureTracker};
use crate::value::Normalized;

/// A window event for a toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleInput {
    /// Click, Space or Enter.
    Toggle,
}

/// State of one toggle; the normalised value is 0 (off) or 1 (on).
#[derive(Debug)]
pub struct ToggleModel {
    on: bool,
    enabled: bool,
    gesture: GestureTracker,
    settle: Settle,
}

impl ToggleModel {
    /// A toggle that starts in the given state.
    pub fn new(on: bool) -> Self {
        Self {
            on,
            enabled: true,
            gesture: GestureTracker::default(),
            settle: Settle::default(),
        }
    }

    /// True when on.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Takes a value from the host (`>= 0.5` is on).
    pub fn set_host_value(&mut self, value: Normalized) {
        if self.settle.accept(value) {
            self.on = value.get() >= 0.5;
        }
    }

    /// Enables or disables input.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// True when the toggle accepts input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Flips the state as a complete gesture.
    pub fn handle(&mut self, input: ToggleInput) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        match input {
            ToggleInput::Toggle => {
                self.on = !self.on;
                let value = if self.on {
                    Normalized::MAX
                } else {
                    Normalized::MIN
                };
                self.settle.wrote(value);
                self.gesture.complete(value, &mut out);
                if !self.gesture.is_open() {
                    self.settle.ended();
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_is_a_complete_gesture_to_one_or_zero() {
        let mut toggle = ToggleModel::new(false);
        assert_eq!(
            toggle.handle(ToggleInput::Toggle),
            vec![Effect::Begin, Effect::Set(Normalized::MAX), Effect::End]
        );
        assert!(toggle.is_on());
        assert_eq!(
            toggle.handle(ToggleInput::Toggle),
            vec![Effect::Begin, Effect::Set(Normalized::MIN), Effect::End]
        );
    }

    #[test]
    fn host_values_set_the_state_at_one_half() {
        let mut toggle = ToggleModel::new(false);
        toggle.set_host_value(Normalized::new(0.5));
        assert!(toggle.is_on());
        toggle.set_host_value(Normalized::new(0.49));
        assert!(!toggle.is_on());
    }

    #[test]
    fn a_disabled_toggle_ignores_clicks() {
        let mut toggle = ToggleModel::new(false);
        toggle.set_enabled(false);
        assert!(toggle.handle(ToggleInput::Toggle).is_empty());
        assert!(!toggle.is_on());
    }

    #[test]
    fn after_release_a_stale_host_value_does_not_snap_the_control_back() {
        use crate::input::settle::SETTLE_TICKS;

        let mut toggle = ToggleModel::new(false);
        toggle.handle(ToggleInput::Toggle);
        assert!(toggle.is_on());

        toggle.set_host_value(Normalized::MIN);
        assert!(toggle.is_on(), "the first stale host value must be ignored");

        for _ in 0..SETTLE_TICKS {
            toggle.set_host_value(Normalized::MIN);
        }
        assert!(
            !toggle.is_on(),
            "the host value wins once the settle window closes"
        );
    }
}
