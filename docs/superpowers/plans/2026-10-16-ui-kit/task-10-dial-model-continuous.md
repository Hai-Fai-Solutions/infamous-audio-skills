# Task 10 — The dial model: free-running behaviour

> This is Task 10 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 10: The dial model: free-running behaviour

**Files:**
- Create: `crates/ui-kit/src/input/dial/{mod.rs,mode.rs,continuous.rs}`
- Modify: `crates/ui-kit/src/input/mod.rs`

**Interfaces:**
- Consumes: `Effect`, `GestureTracker` (Task 8), the constants and `ControlKey` (Task 9), `ParamMeta` (Task 7), `Normalized` (Task 4).
- Produces (`infamous_ui_kit::input`):

```rust
pub const SWEEP_START_DEG: f32 = -150.0;   pub const SWEEP_DEG: f32 = 300.0;
pub enum DialInput {
    PointerDown { y: f32 },  PointerMove { y: f32, fine: bool },  PointerUp,
    Scroll { notches: f32, fine: bool },  ScrollIdle,
    Key { key: ControlKey, fine: bool },  DoubleClick,
}
pub struct DialModel { /* meta, mode: Box<dyn DialMode>, value, gesture, drag_last_y, enabled */ }
impl DialModel {
    pub fn new(meta: ParamMeta) -> Self;
    pub fn meta(&self) -> &ParamMeta;          pub fn is_stepped(&self) -> bool;
    pub fn value(&self) -> Normalized;         // the binding's normalised value
    pub fn set_host_value(&mut self, value: Normalized);       // ignored while a gesture is open
    pub fn set_enabled(&mut self, enabled: bool) -> Vec<Effect>;   // disabling mid-gesture returns [End]
    pub fn is_enabled(&self) -> bool;
    pub fn position(&self) -> Normalized;      // head position on the sweep
    pub fn angle_deg(&self) -> f32;            // -150 + 300 * position
    pub fn tick_positions(&self) -> Vec<Normalized>;   // empty when continuous
    pub fn plain(&self) -> f32;                pub fn text(&self) -> String;
    pub fn handle(&mut self, input: DialInput) -> Vec<Effect>;
}
```

Behaviour (spec section 5): drag up raises the value by `1/200` per pixel (`x 0.1` with the fine
modifier); a press opens the gesture (`Begin`), a release closes it (`End`), even with no
movement; scroll changes `0.01` per notch and opens a gesture that `ScrollIdle` closes; keys are
complete `Begin Set End` gestures and produce nothing when the value would not change; a double
click resets to the default and, when it arrives inside the second press of the click pair, only
`Set`s (the release closes the gesture). Disabled dials return no effects.

The two behaviours of a dial (free-running now, stepped in Task 11) are strategies behind a private
trait `DialMode`, so `DialModel` contains no `if stepped` branches.

- [ ] **Step 1: Write the failing tests**

In `input/mod.rs` the module list grows. Replace the file with:

```rust
//! Input handling as pure state machines: window events in, binding effects out.

mod continuous;
mod controller;
mod dial;
mod effect;
mod gesture;

pub use continuous::*;
pub use controller::{Controller, ErrorHandler};
pub use dial::{DialInput, DialModel, SWEEP_DEG, SWEEP_START_DEG};
pub use effect::Effect;
pub use gesture::GestureTracker;
```

`crates/ui-kit/src/input/dial/mod.rs`: create it with this header (the implementation follows in
Step 4) and, below it, the test module:

```rust
//! The behaviour of a radial dial, continuous or stepped, without any window.

mod continuous;
mod mode;
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{ValueFormat, ValueRange};

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    fn continuous() -> DialModel {
        DialModel::new(ParamMeta::continuous(
            "wet",
            "Wet",
            ValueRange::linear(0.0, 100.0).unwrap(),
            50.0,
            ValueFormat::Percent { precision: 0 },
        ))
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
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features input::`
Expected: FAIL to compile: ``cannot find type `DialModel` in this scope``,
and unresolved `mode` / `continuous` modules.

- [ ] **Step 3: Implement the strategy trait and the free-running strategy**

`crates/ui-kit/src/input/dial/mode.rs`:

```rust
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
```

`crates/ui-kit/src/input/dial/continuous.rs`:

```rust
//! The free-running dial: every position in the range is allowed.

use super::mode::DialMode;
use crate::binding::ParamMeta;
use crate::input::{ControlKey, DRAG_PER_PIXEL, SCROLL_PER_NOTCH, fine_factor, key_target};
use crate::value::Normalized;

/// Stateless continuous behaviour.
#[derive(Debug, Default)]
pub(super) struct ContinuousMode;

impl DialMode for ContinuousMode {
    fn position(&self, _meta: &ParamMeta, value: Normalized) -> Normalized {
        value
    }

    fn plain(&self, meta: &ParamMeta, value: Normalized) -> f32 {
        meta.range.to_plain(value)
    }

    fn ticks(&self) -> Vec<Normalized> {
        Vec::new()
    }

    fn reset_target(&self, meta: &ParamMeta) -> Normalized {
        meta.default_normalized()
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

    fn key(
        &mut self,
        _meta: &ParamMeta,
        value: Normalized,
        key: ControlKey,
        fine: bool,
    ) -> Normalized {
        key_target(value, key, fine)
    }
}
```

- [ ] **Step 4: Implement `DialModel`**

Replace everything above `#[cfg(test)]` in `input/dial/mod.rs` (the stub header) with:

```rust
//! The behaviour of a radial dial, continuous or stepped, without any window.

mod continuous;
mod mode;

use self::continuous::ContinuousMode;
use self::mode::DialMode;
use super::{ControlKey, Effect, GestureTracker};
use crate::binding::ParamMeta;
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
}

impl DialModel {
    /// A dial for `meta`; a `Stepped` parameter makes it a stepped dial.
    pub fn new(meta: ParamMeta) -> Self {
        let mode: Box<dyn DialMode> = Box::new(ContinuousMode);
        let value = meta.default_normalized();
        Self {
            meta,
            mode,
            value,
            gesture: GestureTracker::default(),
            drag_last_y: None,
            enabled: true,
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
        if !self.gesture.is_open() {
            self.value = value;
        }
    }

    /// Enables or disables input; disabling mid-gesture ends it.
    pub fn set_enabled(&mut self, enabled: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        if !enabled {
            self.drag_last_y = None;
            self.mode.scroll_ended();
            self.gesture.end(&mut out);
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
        self.meta.format.format(self.plain())
    }

    /// Handles one input and returns the effects for the binding.
    pub fn handle(&mut self, input: DialInput) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        match input {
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
        }
        out
    }

    /// A change inside the current gesture, opening one if needed.
    fn move_to(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.gesture.set(target, out);
        }
    }

    /// A one-shot change: a whole gesture, or just a set inside an open one.
    fn complete(&mut self, target: Normalized, out: &mut Vec<Effect>) {
        if target != self.value {
            self.value = target;
            self.gesture.complete(target, out);
        }
    }
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 52 tests (40 + 12 dial).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
cargo clippy -p infamous-ui-kit --no-default-features --all-targets -- -D warnings
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the free-running dial model with gesture-correct input"
```

**Expected output:** `rs-check` green; one commit. A `Stepped` parameter still builds a dial here,
but behaves like a continuous one until Task 11.
