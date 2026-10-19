//! The behaviour of a radial dial, continuous or stepped, without any window.

mod continuous;
mod mode;
mod stepped;

use self::continuous::ContinuousMode;
use self::mode::DialMode;
use self::stepped::SteppedMode;
use super::{ControlKey, Effect, GestureTracker};
use crate::binding::{ParamKind, ParamMeta};
use crate::input::settle::Settle;
use crate::value::Normalized;

/// Start of the sweep in degrees from 12 o'clock.
pub const SWEEP_START_DEG: f32 = -150.0;
/// Length of the sweep in degrees.
pub const SWEEP_DEG: f32 = 300.0;

/// A window event, already translated into the dial's terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DialInput {
    /// Left button pressed at window y.
    PointerDown {
        /// Pointer y in pixels, growing downwards.
        y: f32,
    },
    /// Pointer moved while the button may be down.
    PointerMove {
        /// Pointer y in pixels, growing downwards.
        y: f32,
        /// The fine-adjust modifier is held.
        fine: bool,
    },
    /// Left button released.
    PointerUp,
    /// Scroll wheel, positive upwards, in notches.
    Scroll {
        /// Notches scrolled; fractions come from trackpads.
        notches: f32,
        /// The fine-adjust modifier is held.
        fine: bool,
    },
    /// The wheel was idle long enough; the scroll gesture ends.
    ScrollIdle,
    /// A key press.
    Key {
        /// The key.
        key: ControlKey,
        /// The fine-adjust modifier is held.
        fine: bool,
    },
    /// Left button double click: reset to the default.
    DoubleClick,
    /// An absolute position — assistive tech's `SetValue`, percent of range
    /// converted by [`DialInput::set_from_percent`]. One complete gesture:
    /// `Begin`, `Set`, `End`, as for [`DialInput::DoubleClick`].
    Set(Normalized),
}

impl DialInput {
    /// The absolute set of an assistive-tech action carrying percent of range —
    /// the same scale the dial's accessibility node reports (`numeric_value` is
    /// position × 100).
    ///
    /// Out-of-range readings clamp into the range; a non-finite reading (NaN or
    /// an infinity leaking through a platform action) is dropped, so a broken
    /// action can never move the dial (M2).
    pub fn set_from_percent(percent: f64) -> Option<Self> {
        if !percent.is_finite() {
            return None;
        }
        Some(Self::Set(Normalized::new((percent / 100.0) as f32)))
    }
}

/// State and input handling of one dial.
#[derive(Debug)]
pub struct DialModel {
    meta: ParamMeta,
    mode: Box<dyn DialMode>,
    value: Normalized,
    gesture: GestureTracker,
    drag_last_y: Option<f32>,
    enabled: bool,
    settle: Settle,
}

impl DialModel {
    /// A dial for `meta`; a `Stepped` parameter makes it a stepped dial.
    pub fn new(meta: ParamMeta) -> Self {
        let mode: Box<dyn DialMode> = match meta.kind() {
            ParamKind::Stepped(steps) => Box::new(SteppedMode::new(steps.clone())),
            _ => Box::new(ContinuousMode),
        };
        let value = meta.default_normalized();
        Self {
            meta,
            mode,
            value,
            gesture: GestureTracker::default(),
            drag_last_y: None,
            enabled: true,
            settle: Settle::default(),
        }
    }

    /// The parameter description.
    pub fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    /// True for a stepped dial.
    pub fn is_stepped(&self) -> bool {
        !self.mode.ticks().is_empty()
    }

    /// The binding's normalised value.
    pub fn value(&self) -> Normalized {
        self.value
    }

    /// Takes a value from the host. Ignored while the user holds the control.
    pub fn set_host_value(&mut self, value: Normalized) {
        if self.gesture.is_open() {
            return;
        }
        if !self.settle.accept(value) {
            return;
        }
        self.value = value;
    }

    /// Enables or disables input; disabling mid-gesture ends it.
    pub fn set_enabled(&mut self, enabled: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        if !enabled {
            self.drag_last_y = None;
            self.mode.scroll_ended();
            self.gesture.end(&mut out);
            self.settle.ended();
        }
        self.enabled = enabled;
        out
    }

    /// True when the dial accepts input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Where the head is drawn on the sweep, `0..=1`. A stepped dial rests on a step.
    pub fn position(&self) -> Normalized {
        self.mode.position(&self.meta, self.value)
    }

    /// Head angle in degrees from 12 o'clock.
    pub fn angle_deg(&self) -> f32 {
        SWEEP_START_DEG + SWEEP_DEG * self.position().get()
    }

    /// Positions of the tick marks of a stepped dial; empty for a continuous dial.
    pub fn tick_positions(&self) -> Vec<Normalized> {
        self.mode.ticks()
    }

    /// The plain value currently shown (a step value for a stepped dial).
    pub fn plain(&self) -> f32 {
        self.mode.plain(&self.meta, self.value)
    }

    /// Formatted value for the caption and accessibility text.
    pub fn text(&self) -> String {
        self.meta.format().format(self.plain())
    }

    /// Handles one input and returns the effects for the binding.
    pub fn handle(&mut self, input: DialInput) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        match input {
            // A non-finite pointer or wheel reading moves nothing: dropped here so it
            // never reaches the drag anchor or the travel accumulators (M2).
            DialInput::PointerDown { y } if !y.is_finite() => {}
            DialInput::PointerMove { y, fine: _ } if !y.is_finite() => {}
            DialInput::Scroll { notches, fine: _ } if !notches.is_finite() => {}
            DialInput::PointerDown { y } => {
                self.drag_last_y = Some(y);
                self.mode.drag_started();
                self.mode.scroll_ended();
                self.gesture.begin(&mut out);
            }
            DialInput::PointerMove { y, fine } => {
                if let Some(last) = self.drag_last_y {
                    self.drag_last_y = Some(y);
                    let target = self.mode.drag(&self.meta, self.value, last - y, fine);
                    self.move_to(target, &mut out);
                }
            }
            DialInput::PointerUp => {
                self.drag_last_y = None;
                self.gesture.end(&mut out);
                self.settle.ended();
            }
            DialInput::Scroll { notches, fine } => {
                if self.drag_last_y.is_none() {
                    let target = self.mode.scroll(&self.meta, self.value, notches, fine);
                    self.move_to(target, &mut out);
                }
            }
            DialInput::ScrollIdle => {
                self.mode.scroll_ended();
                if self.drag_last_y.is_none() {
                    self.gesture.end(&mut out);
                    self.settle.ended();
                }
            }
            DialInput::Key { key, fine } => {
                let target = self.mode.key(&self.meta, self.value, key, fine);
                self.complete(target, &mut out);
            }
            DialInput::DoubleClick => {
                self.drag_last_y = None;
                let target = self.mode.reset_target(&self.meta);
                self.complete(target, &mut out);
            }
            // An absolute set is a one-shot change like a key press: normally its
            // own `Begin, Set, End` (the gesture tracker folds it into an open
            // gesture instead, so a drag the user still holds is not cut in half).
            DialInput::Set(target) => self.complete(target, &mut out),
        }
        out
    }

    /// A change inside the current gesture, opening one if needed.
    fn move_to(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.settle.wrote(target);
            self.gesture.set(target, out);
        }
    }

    /// A one-shot change: a whole gesture, or just a set inside an open one.
    fn complete(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.settle.wrote(target);
            self.gesture.complete(target, out);
            if !self.gesture.is_open() {
                self.settle.ended();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{ValueFormat, ValueRange};

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    fn continuous() -> DialModel {
        DialModel::new(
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
    fn after_release_a_stale_host_value_does_not_snap_the_control_back() {
        use crate::input::settle::SETTLE_TICKS;

        let mut dial = continuous();
        let old = dial.value();
        dial.handle(DialInput::PointerDown { y: 300.0 });
        dial.handle(DialInput::PointerMove {
            y: 240.0,
            fine: false,
        });
        dial.handle(DialInput::PointerUp);
        assert!((dial.value().get() - 0.8).abs() < 1e-6);

        dial.set_host_value(old);
        assert!(
            (dial.value().get() - 0.8).abs() < 1e-6,
            "the first stale host value must be ignored"
        );

        for _ in 0..SETTLE_TICKS {
            dial.set_host_value(old);
        }
        assert!(
            (dial.value().get() - old.get()).abs() < 1e-6,
            "the host value wins once the settle window closes"
        );
    }

    #[test]
    fn dragging_up_raises_the_value_in_one_gesture() {
        let mut dial = continuous();
        let mut all = dial.handle(DialInput::PointerDown { y: 300.0 });
        all.extend(dial.handle(DialInput::PointerMove {
            y: 250.0,
            fine: false,
        }));
        all.extend(dial.handle(DialInput::PointerUp));
        assert_eq!(all.first(), Some(&Effect::Begin));
        assert_eq!(all.last(), Some(&Effect::End));
        assert!((dial.value().get() - 0.75).abs() < 1e-6);
    }

    #[test]
    fn the_fine_modifier_makes_drag_ten_times_slower() {
        let mut dial = continuous();
        dial.handle(DialInput::PointerDown { y: 300.0 });
        dial.handle(DialInput::PointerMove {
            y: 250.0,
            fine: true,
        });
        assert!((dial.value().get() - 0.525).abs() < 1e-6);
    }

    #[test]
    fn a_press_without_movement_is_an_empty_gesture() {
        let mut dial = continuous();
        let mut all = dial.handle(DialInput::PointerDown { y: 10.0 });
        all.extend(dial.handle(DialInput::PointerUp));
        assert_eq!(all, vec![Effect::Begin, Effect::End]);
    }

    #[test]
    fn scroll_opens_a_gesture_that_ends_when_the_wheel_is_idle() {
        let mut dial = continuous();
        let mut all = dial.handle(DialInput::Scroll {
            notches: 2.0,
            fine: false,
        });
        all.extend(dial.handle(DialInput::Scroll {
            notches: 1.0,
            fine: false,
        }));
        all.extend(dial.handle(DialInput::ScrollIdle));
        assert_eq!(all.first(), Some(&Effect::Begin));
        assert_eq!(all.last(), Some(&Effect::End));
        assert_eq!(all.iter().filter(|e| **e == Effect::Begin).count(), 1);
        assert!((dial.value().get() - 0.53).abs() < 1e-6);
    }

    #[test]
    fn scroll_idle_does_not_end_a_gesture_a_press_has_opened() {
        let mut dial = continuous();
        let mut all = dial.handle(DialInput::Scroll {
            notches: 1.0,
            fine: false,
        });
        assert_eq!(all, vec![Effect::Begin, Effect::Set(n(0.51))]);
        all.extend(dial.handle(DialInput::PointerDown { y: 100.0 }));
        assert_eq!(
            dial.handle(DialInput::ScrollIdle),
            vec![],
            "the wheel idle must not end the press's drag"
        );
        all.extend(dial.handle(DialInput::PointerUp));
        assert_eq!(
            all,
            vec![Effect::Begin, Effect::Set(n(0.51)), Effect::End],
            "one physical drag is one Begin..End pair"
        );
    }

    #[test]
    fn keys_are_complete_gestures_and_clamp_silently() {
        let mut dial = continuous();
        let up = dial.handle(DialInput::Key {
            key: ControlKey::PageUp,
            fine: false,
        });
        assert_eq!(up, vec![Effect::Begin, Effect::Set(n(0.6)), Effect::End]);
        dial.handle(DialInput::Key {
            key: ControlKey::End,
            fine: false,
        });
        let none = dial.handle(DialInput::Key {
            key: ControlKey::Up,
            fine: false,
        });
        assert!(none.is_empty(), "no change at the end means no gesture");
    }

    #[test]
    fn double_click_resets_to_the_default() {
        let mut dial = continuous();
        dial.handle(DialInput::Key {
            key: ControlKey::End,
            fine: false,
        });
        let reset = dial.handle(DialInput::DoubleClick);
        assert_eq!(reset, vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
    }

    #[test]
    fn double_click_inside_the_second_press_only_sets() {
        let mut dial = continuous();
        dial.handle(DialInput::Key {
            key: ControlKey::End,
            fine: false,
        });
        let mut all = dial.handle(DialInput::PointerDown { y: 5.0 });
        all.extend(dial.handle(DialInput::DoubleClick));
        all.extend(dial.handle(DialInput::PointerMove {
            y: 0.0,
            fine: false,
        }));
        all.extend(dial.handle(DialInput::PointerUp));
        assert_eq!(all, vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
    }

    #[test]
    fn a_disabled_dial_ignores_input_and_disabling_ends_the_gesture() {
        let mut dial = continuous();
        dial.handle(DialInput::PointerDown { y: 5.0 });
        assert_eq!(dial.set_enabled(false), vec![Effect::End]);
        assert!(
            dial.handle(DialInput::Key {
                key: ControlKey::Up,
                fine: false
            })
            .is_empty()
        );
    }

    #[test]
    fn host_values_are_ignored_while_the_user_holds_the_dial() {
        let mut dial = continuous();
        dial.handle(DialInput::PointerDown { y: 5.0 });
        dial.set_host_value(n(0.9));
        assert!((dial.value().get() - 0.5).abs() < 1e-6);
        dial.handle(DialInput::PointerUp);
        dial.set_host_value(n(0.9));
        assert!((dial.value().get() - 0.9).abs() < 1e-6);
    }

    #[test]
    fn pointer_move_without_a_press_is_inert() {
        let mut dial = continuous();
        assert!(
            dial.handle(DialInput::PointerMove {
                y: 200.0,
                fine: false
            })
            .is_empty()
        );
        assert!(
            dial.handle(DialInput::PointerMove {
                y: 150.0,
                fine: false
            })
            .is_empty()
        );
        assert!((dial.value().get() - 0.5).abs() < 1e-6);
        // No phantom gesture was opened, so the host still reaches the dial.
        dial.set_host_value(n(0.9));
        assert!((dial.value().get() - 0.9).abs() < 1e-6);
        // A move after the release is inert too: `PointerUp` disarms the drag.
        dial.handle(DialInput::PointerDown { y: 100.0 });
        dial.handle(DialInput::PointerUp);
        assert!(
            dial.handle(DialInput::PointerMove {
                y: 60.0,
                fine: false
            })
            .is_empty()
        );
        assert!((dial.value().get() - 0.9).abs() < 1e-6);
    }

    #[test]
    fn a_nan_pointer_move_changes_nothing_and_does_not_poison_the_drag() {
        let mut dial = continuous();
        dial.handle(DialInput::PointerDown { y: 100.0 });
        assert!(
            dial.handle(DialInput::PointerMove {
                y: f32::NAN,
                fine: false
            })
            .is_empty(),
            "the NaN move is dropped"
        );
        assert!(
            !dial
                .handle(DialInput::PointerMove {
                    y: 90.0,
                    fine: false
                })
                .is_empty(),
            "the next real move still measures from the press"
        );
        assert!(
            (dial.value().get() - (0.5 + 10.0 * 1.0 / 200.0)).abs() < 1e-6,
            "the value rose by exactly 10 px of travel"
        );
    }

    #[test]
    fn a_nan_scroll_is_ignored() {
        let mut dial = continuous();
        assert!(
            dial.handle(DialInput::Scroll {
                notches: f32::NAN,
                fine: false
            })
            .is_empty(),
            "a NaN scroll opens no gesture and moves nothing"
        );
        assert!((dial.value().get() - 0.5).abs() < 1e-6);
        dial.handle(DialInput::Scroll {
            notches: f32::INFINITY,
            fine: false,
        });
        assert!((dial.value().get() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn zero_delta_and_clamped_moves_emit_no_set() {
        let mut dial = continuous();
        dial.handle(DialInput::PointerDown { y: 100.0 });
        assert!(
            dial.handle(DialInput::PointerMove {
                y: 100.0,
                fine: false
            })
            .is_empty(),
            "a zero-delta move emits no Set"
        );
        dial.handle(DialInput::PointerUp);
        dial.handle(DialInput::Key {
            key: ControlKey::End,
            fine: false,
        });
        dial.handle(DialInput::PointerDown { y: 300.0 });
        assert!(
            dial.handle(DialInput::PointerMove {
                y: 50.0,
                fine: false
            })
            .is_empty(),
            "a move pinned at the clamp emits no Set"
        );
        dial.handle(DialInput::PointerUp);
    }

    #[test]
    fn set_is_one_complete_gesture() {
        let mut dial = continuous();
        let effects = dial.handle(DialInput::Set(n(0.7)));
        assert_eq!(
            effects,
            vec![Effect::Begin, Effect::Set(n(0.7)), Effect::End],
            "an absolute set from assistive tech is one whole gesture"
        );
        assert!((dial.value().get() - 0.7).abs() < 1e-6);
    }

    #[test]
    fn set_clamps_and_ignores_nan() {
        // The percent of range a `SetValue` action carries enters through
        // `DialInput::set_from_percent`: out-of-range readings clamp into the range …
        assert_eq!(
            DialInput::set_from_percent(25.0),
            Some(DialInput::Set(n(0.25)))
        );
        assert_eq!(
            DialInput::set_from_percent(150.0),
            Some(DialInput::Set(n(1.0)))
        );
        assert_eq!(
            DialInput::set_from_percent(-20.0),
            Some(DialInput::Set(n(0.0)))
        );
        // … and a non-finite reading never becomes a value (M2: nothing moves).
        assert_eq!(DialInput::set_from_percent(f64::NAN), None);
        assert_eq!(DialInput::set_from_percent(f64::INFINITY), None);
        assert_eq!(DialInput::set_from_percent(f64::NEG_INFINITY), None);

        let mut dial = continuous();
        let clamped = DialInput::set_from_percent(150.0).expect("finite");
        assert_eq!(
            dial.handle(clamped),
            vec![Effect::Begin, Effect::Set(n(1.0)), Effect::End],
            "the clamped value reaches the binding as a complete gesture"
        );
    }
}

#[cfg(test)]
mod stepped_tests;
