# Task 12 — The slider model

> This is Task 12 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 12: The slider model

**Files:**
- Create: `crates/ui-kit/src/input/slider.rs`
- Modify: `crates/ui-kit/src/input/mod.rs`

**Interfaces:**
- Consumes: `Effect`, `GestureTracker` (Task 8), `ControlKey`, `key_target`, `fine_factor`,
  `FINE_FACTOR`, `SCROLL_PER_NOTCH` (Task 9), `ParamMeta` (Task 7).
- Produces (`infamous_ui_kit::input`):

```rust
pub fn track_fraction(start: f32, length: f32, pointer: f32, inverted: bool) -> f32;  // 0..=1; zero-size track -> 0
pub enum SliderInput {
    PointerDown { fraction: f32, fine: bool },  PointerMove { fraction: f32, fine: bool },  PointerUp,
    Scroll { notches: f32, fine: bool },  ScrollIdle,
    Key { key: ControlKey, fine: bool },  DoubleClick,
}
pub struct SliderModel { /* meta, labels, value, gesture, anchor, enabled */ }
impl SliderModel {
    pub fn new(meta: ParamMeta) -> Self;
    pub fn with_labels(self, left: Option<String>, right: Option<String>) -> Self;
    pub fn meta(&self) -> &ParamMeta;      pub fn title(&self) -> &str;
    pub fn left_label(&self) -> String;    // override, else the formatted minimum
    pub fn right_label(&self) -> String;   // override, else the formatted maximum
    pub fn status(&self) -> String;        // formatted current value: the live status and the a11y text
    pub fn value(&self) -> Normalized;     pub fn set_host_value(&mut self, value: Normalized);
    pub fn set_enabled(&mut self, enabled: bool) -> Vec<Effect>;   pub fn is_enabled(&self) -> bool;
    pub fn handle(&mut self, input: SliderInput) -> Vec<Effect>;
}
```

Behaviour (spec section 5): a press without the fine modifier jumps to the pointer and the drag
follows it; a press *with* it opens the gesture without jumping and the drag is relative at
`x 0.1`; changing the modifier mid-drag re-anchors (releasing it makes the value follow the pointer
again). Keys, scroll and double click behave as on the dial (continuous).

- [ ] **Step 1: Write the failing tests**

In `input/mod.rs`, replace the file with the final version (adds `mod slider;`):

```rust
//! Input handling as pure state machines: window events in, binding effects out.

mod continuous;
mod controller;
mod dial;
mod effect;
mod gesture;
mod slider;

pub use continuous::*;
pub use controller::{Controller, ErrorHandler};
pub use dial::{DialInput, DialModel, SWEEP_DEG, SWEEP_START_DEG};
pub use effect::Effect;
pub use gesture::GestureTracker;
pub use slider::{SliderInput, SliderModel, track_fraction};
```

`crates/ui-kit/src/input/slider.rs` (tests only for now):

```rust
//! The behaviour of a slider with a title, margin labels and a live status value.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{ValueFormat, ValueRange};

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    fn threshold() -> SliderModel {
        SliderModel::new(ParamMeta::continuous(
            "threshold",
            "Threshold",
            ValueRange::linear(-60.0, 0.0).unwrap(),
            -30.0,
            ValueFormat::Db { precision: 1 },
        ))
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
        slider.set_host_value(n(0.9));
        assert!(
            (slider.value().get() - 0.9).abs() < 1e-6,
            "released means applied"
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
        slider.set_host_value(n(0.5));
        assert_eq!(
            slider.handle(SliderInput::DoubleClick),
            vec![],
            "a double click that resets nothing emits no empty gesture"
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
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features input::slider`
Expected: FAIL to compile: ``cannot find type `SliderModel` in this scope`` and
``cannot find function `track_fraction` ``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `slider.rs` with:

```rust
//! The behaviour of a slider with a title, margin labels and a live status value.

use super::{
    ControlKey, Effect, FINE_FACTOR, GestureTracker, SCROLL_PER_NOTCH, fine_factor, key_target,
};
use crate::binding::ParamMeta;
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
        &self.meta.name
    }

    /// Left margin label: the override, or the formatted minimum.
    pub fn left_label(&self) -> String {
        self.left_label
            .clone()
            .unwrap_or_else(|| self.meta.format.format(self.meta.range.min()))
    }

    /// Right margin label: the override, or the formatted maximum.
    pub fn right_label(&self) -> String {
        self.right_label
            .clone()
            .unwrap_or_else(|| self.meta.format.format(self.meta.range.max()))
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
        if !self.gesture.is_open() {
            self.value = value;
        }
    }

    /// Enables or disables input; disabling mid-gesture ends it.
    pub fn set_enabled(&mut self, enabled: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        if !enabled {
            self.anchor = None;
            self.gesture.end(&mut out);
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
                }
            }
            SliderInput::Key { key, fine } => {
                let target = key_target(self.value, key, fine);
                if target != self.value {
                    self.value = target;
                    self.gesture.complete(target, &mut out);
                }
            }
            SliderInput::DoubleClick => {
                self.anchor = None;
                let target = self.meta.default_normalized();
                if target != self.value {
                    self.value = target;
                    self.gesture.complete(target, &mut out);
                }
            }
        }
        out
    }

    fn move_to(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.gesture.set(target, out);
        }
    }
}
```

- [ ] **Step 4: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 73 tests (59 + 14 slider — the last 7 pin the host-value,
empty-key, no-`Set`, inertness, empty-double-click and scroll-idle pairing contracts; review
hardening).

- [ ] **Step 5: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the slider model with margin labels and a live status"
```

**Expected output:** `rs-check` green; one commit.
