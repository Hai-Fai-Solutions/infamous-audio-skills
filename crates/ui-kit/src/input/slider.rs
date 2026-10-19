//! The behaviour of a slider with a title, margin labels and a live status value.

use super::{
    ControlKey, Effect, FINE_FACTOR, GestureTracker, SCROLL_PER_NOTCH, fine_factor, key_target,
};
use crate::binding::ParamMeta;
use crate::input::settle::Settle;
use crate::value::Normalized;

/// A window event, translated into the slider's terms. `fraction` is the pointer position along the
/// track, `0` at the minimum end and `1` at the maximum end (the view inverts it for a vertical
/// slider and clamps it into `0..=1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SliderInput {
    /// Left button pressed on the track or thumb.
    PointerDown {
        /// Pointer position along the track.
        fraction: f32,
        /// The fine-adjust modifier is held.
        fine: bool,
    },
    /// Pointer moved.
    PointerMove {
        /// Pointer position along the track.
        fraction: f32,
        /// The fine-adjust modifier is held.
        fine: bool,
    },
    /// Left button released.
    PointerUp,
    /// Scroll wheel, positive upwards, in notches.
    Scroll {
        /// Notches scrolled.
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
    /// Double click: reset to the default.
    DoubleClick,
    /// An absolute position — assistive tech's `SetValue`, percent of range
    /// converted by [`SliderInput::set_from_percent`]. One complete gesture:
    /// `Begin`, `Set`, `End`, as for [`SliderInput::Key`].
    Set(Normalized),
}

impl SliderInput {
    /// The absolute set of an assistive-tech action carrying percent of range —
    /// the same scale the slider's accessibility node reports (`numeric_value` is
    /// position × 100).
    ///
    /// Out-of-range readings clamp into the range; a non-finite reading (NaN or
    /// an infinity leaking through a platform action) is dropped, so a broken
    /// action can never move the slider (M2).
    pub fn set_from_percent(percent: f64) -> Option<Self> {
        if !percent.is_finite() {
            return None;
        }
        Some(Self::Set(Normalized::new((percent / 100.0) as f32)))
    }
}

/// The pointer position along a track as a fraction in `0..=1`.
///
/// `start` and `length` are the track's origin and size along its axis in pixels. A vertical track
/// passes `inverted = true` because its minimum is at the bottom. A track without size yields 0.
pub fn track_fraction(start: f32, length: f32, pointer: f32, inverted: bool) -> f32 {
    if length <= 0.0 || !length.is_finite() {
        return 0.0;
    }
    let fraction = ((pointer - start) / length).clamp(0.0, 1.0);
    if inverted { 1.0 - fraction } else { fraction }
}

/// Where a relative (fine) drag started.
#[derive(Debug, Clone, Copy)]
struct Anchor {
    fraction: f32,
    value: Normalized,
    fine: bool,
}

/// State and input handling of one slider.
#[derive(Debug)]
pub struct SliderModel {
    meta: ParamMeta,
    left_label: Option<String>,
    right_label: Option<String>,
    value: Normalized,
    gesture: GestureTracker,
    anchor: Option<Anchor>,
    enabled: bool,
    settle: Settle,
}

impl SliderModel {
    /// A slider for `meta`, starting at its default.
    pub fn new(meta: ParamMeta) -> Self {
        let value = meta.default_normalized();
        Self {
            meta,
            left_label: None,
            right_label: None,
            value,
            gesture: GestureTracker::default(),
            anchor: None,
            enabled: true,
            settle: Settle::default(),
        }
    }

    /// Overrides the margin labels (for example "Soft" and "Hard").
    pub fn with_labels(mut self, left: Option<String>, right: Option<String>) -> Self {
        self.left_label = left;
        self.right_label = right;
        self
    }

    /// The parameter description.
    pub fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    /// The title above the track.
    pub fn title(&self) -> &str {
        self.meta.name()
    }

    /// Left margin label: the override, or the formatted minimum.
    pub fn left_label(&self) -> String {
        self.left_label
            .clone()
            .unwrap_or_else(|| self.meta.format().format(self.meta.range().min()))
    }

    /// Right margin label: the override, or the formatted maximum.
    pub fn right_label(&self) -> String {
        self.right_label
            .clone()
            .unwrap_or_else(|| self.meta.format().format(self.meta.range().max()))
    }

    /// The live status value, also the accessibility text.
    pub fn status(&self) -> String {
        self.meta.display(self.value)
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
            self.anchor = None;
            self.gesture.end(&mut out);
            self.settle.ended();
        }
        self.enabled = enabled;
        out
    }

    /// True when the slider accepts input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Handles one input and returns the effects for the binding.
    pub fn handle(&mut self, input: SliderInput) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        match input {
            // A non-finite pointer or wheel reading moves nothing: dropped here (M2),
            // because `Normalized::new(NaN)` reads as the minimum and would snap the
            // slider to the bottom of its range.
            SliderInput::PointerDown { fraction, fine: _ } if !fraction.is_finite() => {}
            SliderInput::PointerMove { fraction, fine: _ } if !fraction.is_finite() => {}
            SliderInput::Scroll { notches, fine: _ } if !notches.is_finite() => {}
            SliderInput::PointerDown { fraction, fine } => {
                self.anchor = Some(Anchor {
                    fraction,
                    value: self.value,
                    fine,
                });
                self.gesture.begin(&mut out);
                if !fine {
                    self.move_to(Normalized::new(fraction), &mut out);
                }
            }
            SliderInput::PointerMove { fraction, fine } => {
                let Some(anchor) = self.anchor.as_mut() else {
                    return out;
                };
                if anchor.fine != fine {
                    *anchor = Anchor {
                        fraction,
                        value: self.value,
                        fine,
                    };
                }
                let target = if fine {
                    anchor
                        .value
                        .offset((fraction - anchor.fraction) * FINE_FACTOR)
                } else {
                    Normalized::new(fraction)
                };
                self.move_to(target, &mut out);
            }
            SliderInput::PointerUp => {
                self.anchor = None;
                self.gesture.end(&mut out);
                self.settle.ended();
            }
            SliderInput::Scroll { notches, fine } => {
                if self.anchor.is_none() {
                    let delta = notches * SCROLL_PER_NOTCH * fine_factor(fine);
                    self.move_to(self.value.offset(delta), &mut out);
                }
            }
            SliderInput::ScrollIdle => {
                if self.anchor.is_none() {
                    self.gesture.end(&mut out);
                    self.settle.ended();
                }
            }
            SliderInput::Key { key, fine } => {
                let target = key_target(self.value, key, fine);
                self.complete(target, &mut out);
            }
            SliderInput::DoubleClick => {
                self.anchor = None;
                let target = self.meta.default_normalized();
                self.complete(target, &mut out);
            }
            // An absolute set is a one-shot change like a key press: normally its
            // own `Begin, Set, End` (the gesture tracker folds it into an open
            // gesture instead, so a drag the user still holds is not cut in half).
            SliderInput::Set(target) => self.complete(target, &mut out),
        }
        out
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

    fn move_to(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.settle.wrote(target);
            self.gesture.set(target, out);
        }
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

    fn threshold() -> SliderModel {
        SliderModel::new(
            ParamMeta::continuous(
                "threshold",
                "Threshold",
                ValueRange::linear(-60.0, 0.0).unwrap(),
                -30.0,
                ValueFormat::Db { precision: 1 },
            )
            .unwrap(),
        )
    }

    #[test]
    fn after_release_a_stale_host_value_does_not_snap_the_control_back() {
        use crate::input::settle::SETTLE_TICKS;

        let mut slider = threshold();
        let old = slider.value();
        slider.handle(SliderInput::PointerDown {
            fraction: 0.8,
            fine: false,
        });
        slider.handle(SliderInput::PointerUp);
        assert!((slider.value().get() - 0.8).abs() < 1e-6);

        slider.set_host_value(old);
        assert!(
            (slider.value().get() - 0.8).abs() < 1e-6,
            "the first stale host value must be ignored"
        );

        for _ in 0..SETTLE_TICKS {
            slider.set_host_value(old);
        }
        assert!(
            (slider.value().get() - old.get()).abs() < 1e-6,
            "the host value wins once the settle window closes"
        );
    }

    #[test]
    fn track_fractions_clamp_and_invert() {
        assert_eq!(track_fraction(100.0, 200.0, 200.0, false), 0.5);
        assert_eq!(track_fraction(100.0, 200.0, 50.0, false), 0.0);
        assert_eq!(track_fraction(100.0, 200.0, 400.0, false), 1.0);
        assert_eq!(track_fraction(100.0, 200.0, 125.0, true), 0.875);
        assert_eq!(track_fraction(0.0, 0.0, 5.0, false), 0.0);
    }

    #[test]
    fn track_fraction_of_a_nan_pointer_is_ignored() {
        // `track_fraction` keeps its `f32` signature (it is re-exported from
        // `input/mod.rs`): a NaN pointer propagates through it, and the model drops
        // the non-finite fraction instead of snapping to the minimum (M2).
        assert!(track_fraction(100.0, 200.0, f32::NAN, false).is_nan());
        assert!(track_fraction(100.0, 200.0, f32::NAN, true).is_nan());
        let mut slider = threshold();
        for fraction in [
            track_fraction(100.0, 200.0, f32::NAN, false),
            track_fraction(100.0, 200.0, f32::NAN, true),
            f32::NAN,
        ] {
            assert!(
                slider
                    .handle(SliderInput::PointerDown {
                        fraction,
                        fine: false,
                    })
                    .is_empty(),
                "a NaN fraction opens no gesture and sets nothing"
            );
            assert!((slider.value().get() - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn a_nan_pointer_changes_nothing() {
        let mut slider = threshold();
        assert!(
            slider
                .handle(SliderInput::PointerDown {
                    fraction: f32::NAN,
                    fine: false,
                })
                .is_empty(),
            "a NaN press is dropped: no gesture, no effects"
        );
        assert!((slider.value().get() - 0.5).abs() < 1e-6);
        assert!(
            slider
                .handle(SliderInput::PointerMove {
                    fraction: f32::NAN,
                    fine: false,
                })
                .is_empty(),
            "a NaN move is dropped"
        );
        assert!((slider.value().get() - 0.5).abs() < 1e-6);
        // A NaN move inside a real drag must not move the value either, and the drag
        // stays usable afterwards.
        let down = slider.handle(SliderInput::PointerDown {
            fraction: 0.8,
            fine: false,
        });
        assert_eq!(down, vec![Effect::Begin, Effect::Set(n(0.8))]);
        assert!(
            slider
                .handle(SliderInput::PointerMove {
                    fraction: f32::NAN,
                    fine: false,
                })
                .is_empty(),
            "the NaN move inside a drag is dropped too"
        );
        assert!((slider.value().get() - 0.8).abs() < 1e-6);
        let moved = slider.handle(SliderInput::PointerMove {
            fraction: 0.9,
            fine: false,
        });
        assert_eq!(moved, vec![Effect::Set(n(0.9))]);
    }

    #[test]
    fn a_nan_scroll_is_ignored() {
        let mut slider = threshold();
        assert!(
            slider
                .handle(SliderInput::Scroll {
                    notches: f32::NAN,
                    fine: false,
                })
                .is_empty(),
            "a NaN scroll opens no gesture and moves nothing"
        );
        assert!((slider.value().get() - 0.5).abs() < 1e-6);
        assert!(
            slider
                .handle(SliderInput::Scroll {
                    notches: f32::INFINITY,
                    fine: false,
                })
                .is_empty(),
            "an infinite scroll moves nothing"
        );
        assert!((slider.value().get() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn labels_default_to_the_formatted_range_and_can_be_overridden() {
        let slider = threshold();
        assert_eq!(slider.title(), "Threshold");
        assert_eq!(slider.left_label(), "-60.0 dB");
        assert_eq!(slider.right_label(), "0.0 dB");
        assert_eq!(slider.status(), "-30.0 dB");
        let custom = slider.with_labels(Some("Soft".to_owned()), Some("Hard".to_owned()));
        assert_eq!(custom.left_label(), "Soft");
        assert_eq!(custom.right_label(), "Hard");
    }

    #[test]
    fn pressing_the_track_jumps_and_dragging_follows_the_pointer() {
        let mut slider = threshold();
        let down = slider.handle(SliderInput::PointerDown {
            fraction: 0.8,
            fine: false,
        });
        assert_eq!(down, vec![Effect::Begin, Effect::Set(n(0.8))]);
        let moved = slider.handle(SliderInput::PointerMove {
            fraction: 0.9,
            fine: false,
        });
        assert_eq!(moved, vec![Effect::Set(n(0.9))]);
        assert_eq!(slider.status(), "-6.0 dB");
        assert_eq!(slider.handle(SliderInput::PointerUp), vec![Effect::End]);
    }

    #[test]
    fn a_fine_drag_is_relative_and_does_not_jump() {
        let mut slider = threshold();
        let down = slider.handle(SliderInput::PointerDown {
            fraction: 0.9,
            fine: true,
        });
        assert_eq!(down, vec![Effect::Begin], "no jump on a fine press");
        slider.handle(SliderInput::PointerMove {
            fraction: 0.7,
            fine: true,
        });
        assert!((slider.value().get() - 0.48).abs() < 1e-6);
    }

    #[test]
    fn releasing_the_modifier_mid_drag_re_anchors_to_the_pointer() {
        let mut slider = threshold();
        slider.handle(SliderInput::PointerDown {
            fraction: 0.5,
            fine: true,
        });
        slider.handle(SliderInput::PointerMove {
            fraction: 0.6,
            fine: true,
        });
        slider.handle(SliderInput::PointerMove {
            fraction: 0.6,
            fine: false,
        });
        assert!((slider.value().get() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn keys_scroll_and_double_click() {
        let mut slider = threshold();
        let key = slider.handle(SliderInput::Key {
            key: ControlKey::Up,
            fine: false,
        });
        assert_eq!(key, vec![Effect::Begin, Effect::Set(n(0.51)), Effect::End]);
        let mut all = slider.handle(SliderInput::Scroll {
            notches: -1.0,
            fine: false,
        });
        all.extend(slider.handle(SliderInput::ScrollIdle));
        assert_eq!(all, vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
        slider.handle(SliderInput::Key {
            key: ControlKey::End,
            fine: false,
        });
        let reset = slider.handle(SliderInput::DoubleClick);
        assert_eq!(reset, vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
    }

    #[test]
    fn disabling_mid_drag_ends_the_gesture_and_blocks_input() {
        let mut slider = threshold();
        slider.handle(SliderInput::PointerDown {
            fraction: 0.2,
            fine: false,
        });
        assert_eq!(slider.set_enabled(false), vec![Effect::End]);
        assert!(
            slider
                .handle(SliderInput::PointerMove {
                    fraction: 0.4,
                    fine: false
                })
                .is_empty()
        );
    }

    #[test]
    fn host_values_are_ignored_while_the_user_holds_the_slider() {
        let mut slider = threshold();
        slider.handle(SliderInput::PointerDown {
            fraction: 0.8,
            fine: false,
        });
        slider.set_host_value(n(0.9));
        assert!(
            (slider.value().get() - 0.8).abs() < 1e-6,
            "held means ignored"
        );
        slider.handle(SliderInput::PointerUp);
        // The first host values after release are absorbed by the settle window.
        for _ in 0..=SETTLE_TICKS {
            slider.set_host_value(n(0.9));
        }
        assert!(
            (slider.value().get() - 0.9).abs() < 1e-6,
            "released means applied once the settle window closes"
        );
    }

    #[test]
    fn keys_that_change_nothing_are_empty_gestures() {
        let mut slider = threshold();
        slider.handle(SliderInput::Key {
            key: ControlKey::Home,
            fine: false,
        });
        assert_eq!(
            slider.handle(SliderInput::Key {
                key: ControlKey::Home,
                fine: false
            }),
            vec![],
            "Home at the bottom is an empty gesture"
        );
        slider.handle(SliderInput::Key {
            key: ControlKey::End,
            fine: false,
        });
        assert_eq!(
            slider.handle(SliderInput::Key {
                key: ControlKey::End,
                fine: false
            }),
            vec![],
            "End at the top is an empty gesture"
        );
        assert_eq!(
            slider.handle(SliderInput::Key {
                key: ControlKey::Up,
                fine: false
            }),
            vec![],
            "an Up clamped at the top is an empty gesture"
        );
    }

    #[test]
    fn moving_to_the_current_fraction_emits_no_set() {
        let mut slider = threshold();
        slider.handle(SliderInput::PointerDown {
            fraction: 0.7,
            fine: false,
        });
        assert_eq!(
            slider.handle(SliderInput::PointerMove {
                fraction: 0.7,
                fine: false
            }),
            vec![],
            "a zero-delta move emits no Set"
        );
        slider.handle(SliderInput::PointerMove {
            fraction: 1.0,
            fine: false,
        });
        assert_eq!(
            slider.handle(SliderInput::PointerMove {
                fraction: 1.0,
                fine: false
            }),
            vec![],
            "a move pinned at the clamp emits no Set"
        );
        slider.handle(SliderInput::PointerUp);
    }

    #[test]
    fn pointer_move_without_a_press_is_inert() {
        let mut slider = threshold();
        assert!(
            slider
                .handle(SliderInput::PointerMove {
                    fraction: 0.2,
                    fine: false
                })
                .is_empty()
        );
        assert!(
            slider
                .handle(SliderInput::PointerMove {
                    fraction: 0.3,
                    fine: false
                })
                .is_empty()
        );
        assert!((slider.value().get() - 0.5).abs() < 1e-6);
        // No phantom gesture was opened, so the host still reaches the slider.
        slider.set_host_value(n(0.9));
        assert!((slider.value().get() - 0.9).abs() < 1e-6);
        // A move after the release is inert too: `PointerUp` disarms the drag.
        slider.handle(SliderInput::PointerDown {
            fraction: 0.9,
            fine: false,
        });
        slider.handle(SliderInput::PointerUp);
        assert!(
            slider
                .handle(SliderInput::PointerMove {
                    fraction: 0.4,
                    fine: false
                })
                .is_empty()
        );
        assert!((slider.value().get() - 0.9).abs() < 1e-6);
    }

    #[test]
    fn a_press_without_movement_is_an_empty_gesture() {
        let mut slider = threshold();
        let mut all = slider.handle(SliderInput::PointerDown {
            fraction: 0.5,
            fine: false,
        });
        all.extend(slider.handle(SliderInput::PointerUp));
        assert_eq!(all, vec![Effect::Begin, Effect::End]);
    }

    #[test]
    fn a_double_click_at_the_default_is_an_empty_gesture() {
        let mut slider = threshold();
        slider.handle(SliderInput::PointerDown {
            fraction: 0.8,
            fine: false,
        });
        slider.handle(SliderInput::PointerUp);
        // Adopt the host default after the settle window.
        for _ in 0..=SETTLE_TICKS {
            slider.set_host_value(n(0.5));
        }
        assert_eq!(
            slider.handle(SliderInput::DoubleClick),
            vec![],
            "a double click that resets nothing emits no empty gesture"
        );
    }

    #[test]
    fn set_is_one_complete_gesture() {
        let mut slider = threshold();
        let effects = slider.handle(SliderInput::Set(n(0.7)));
        assert_eq!(
            effects,
            vec![Effect::Begin, Effect::Set(n(0.7)), Effect::End],
            "an absolute set from assistive tech is one whole gesture"
        );
        assert!((slider.value().get() - 0.7).abs() < 1e-6);
    }

    #[test]
    fn set_ignores_nan() {
        // The percent of range a `SetValue` action carries enters through
        // `SliderInput::set_from_percent`: out-of-range readings clamp into the
        // range …
        assert_eq!(
            SliderInput::set_from_percent(25.0),
            Some(SliderInput::Set(n(0.25)))
        );
        assert_eq!(
            SliderInput::set_from_percent(150.0),
            Some(SliderInput::Set(n(1.0)))
        );
        assert_eq!(
            SliderInput::set_from_percent(-20.0),
            Some(SliderInput::Set(n(0.0)))
        );
        // … and a non-finite reading never becomes a value (M2: nothing moves).
        assert_eq!(SliderInput::set_from_percent(f64::NAN), None);
        assert_eq!(SliderInput::set_from_percent(f64::INFINITY), None);
        assert_eq!(SliderInput::set_from_percent(f64::NEG_INFINITY), None);

        let mut slider = threshold();
        let clamped = SliderInput::set_from_percent(150.0).expect("finite");
        assert_eq!(
            slider.handle(clamped),
            vec![Effect::Begin, Effect::Set(n(1.0)), Effect::End],
            "the clamped value reaches the binding as a complete gesture"
        );
    }

    #[test]
    fn scroll_idle_does_not_end_a_gesture_a_press_has_opened() {
        let mut slider = threshold();
        let mut all = slider.handle(SliderInput::Scroll {
            notches: 1.0,
            fine: false,
        });
        assert_eq!(all, vec![Effect::Begin, Effect::Set(n(0.51))]);
        all.extend(slider.handle(SliderInput::PointerDown {
            fraction: 0.6,
            fine: false,
        }));
        assert_eq!(
            slider.handle(SliderInput::ScrollIdle),
            vec![],
            "the wheel idle must not end the press's drag"
        );
        all.extend(slider.handle(SliderInput::PointerUp));
        assert_eq!(
            all,
            vec![
                Effect::Begin,
                Effect::Set(n(0.51)),
                Effect::Set(n(0.6)),
                Effect::End
            ],
            "one physical drag is one Begin..End pair"
        );
    }
}
