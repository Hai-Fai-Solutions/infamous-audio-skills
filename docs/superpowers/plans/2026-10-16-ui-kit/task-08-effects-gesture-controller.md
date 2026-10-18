# Task 8 — Effects, the gesture tracker and the controller

> This is Task 8 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 8: Effects, the gesture tracker and the controller

**Files:**
- Create: `crates/ui-kit/src/input/{mod.rs,effect.rs,gesture.rs,controller.rs}`
- Modify: `crates/ui-kit/src/lib.rs`

**Interfaces:**
- Consumes: `Normalized`, `ParamBinding`, `BindingError`, `MemoryBinding` (Tasks 4, 7).
- Produces (`infamous_ui_kit::input`):

```rust
pub enum Effect { Begin, Set(Normalized), End }                  // Debug, Clone, Copy, PartialEq
pub struct GestureTracker { /* open: bool */ }                   // Debug, Default
impl GestureTracker {
    pub fn is_open(&self) -> bool;
    pub fn begin(&mut self, out: &mut Vec<Effect>);              // no-op when already open
    pub fn set(&mut self, value: Normalized, out: &mut Vec<Effect>);      // begins first if needed
    pub fn end(&mut self, out: &mut Vec<Effect>);                // no-op when not open
    pub fn complete(&mut self, value: Normalized, out: &mut Vec<Effect>); // Begin Set End, or only Set inside an open gesture
}
pub type ErrorHandler = Rc<dyn Fn(&BindingError)>;
pub struct Controller { /* Rc<dyn ParamBinding>, handler, open, aborted */ }
impl Controller {
    pub fn new(binding: Rc<dyn ParamBinding>) -> Self;
    pub fn on_error(self, handler: impl Fn(&BindingError) + 'static) -> Self;
    pub fn with_error_handler(self, handler: ErrorHandler) -> Self;   // one handler shared by many controllers
    pub fn binding(&self) -> &Rc<dyn ParamBinding>;
    pub fn apply(&mut self, effects: &[Effect]);
}
impl Drop for Controller { /* ends an open gesture */ }
```

Controller rules (the heart of the gesture guarantee, spec section 3): a failing `begin_gesture`
aborts that gesture (its `Set` and `End` are dropped, the error is reported once, the next `Begin`
starts clean); `End` without an open gesture is ignored; dropping the controller mid-gesture calls
`end_gesture`.

- [ ] **Step 1: Write the failing tests**

Add `pub mod input;` to `lib.rs` (between `binding` and `value`).

`crates/ui-kit/src/input/mod.rs`:

```rust
//! Input handling as pure state machines: window events in, binding effects out.

mod controller;
mod effect;
mod gesture;

pub use controller::{Controller, ErrorHandler};
pub use effect::Effect;
pub use gesture::GestureTracker;
```

`input/effect.rs` is a plain type; create it now:

```rust
//! What a widget model asks its binding to do.

use crate::value::Normalized;

/// One step of a gesture, in the order the binding must see them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// The user touched the control.
    Begin,
    /// The control moved to this position.
    Set(Normalized),
    /// The user released the control.
    End,
}
```

`input/gesture.rs` (tests only for now):

```rust
//! Keeps `Begin` and `End` paired, whatever order the inputs arrive in.

#[cfg(test)]
mod tests {
    use super::*;

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    #[test]
    fn set_opens_the_gesture_once() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.set(n(0.1), &mut out);
        tracker.set(n(0.2), &mut out);
        tracker.end(&mut out);
        assert_eq!(
            out,
            vec![
                Effect::Begin,
                Effect::Set(n(0.1)),
                Effect::Set(n(0.2)),
                Effect::End
            ]
        );
        assert!(!tracker.is_open());
    }

    #[test]
    fn end_without_begin_emits_nothing() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.end(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn complete_is_a_whole_gesture_when_none_is_open() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.complete(n(0.5), &mut out);
        assert_eq!(out, vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
        assert!(!tracker.is_open());
    }

    #[test]
    fn complete_inside_an_open_gesture_only_sets() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.begin(&mut out);
        tracker.complete(n(0.5), &mut out);
        assert_eq!(out, vec![Effect::Begin, Effect::Set(n(0.5))]);
        assert!(tracker.is_open());
    }
}
```

`input/controller.rs` (tests only for now):

```rust
//! Applies effects to a binding, handling failures and unfinished gestures.

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamMeta};
    use crate::value::{Normalized, ValueFormat, ValueRange};

    fn memory() -> Rc<MemoryBinding> {
        let meta = ParamMeta::continuous(
            "x",
            "X",
            ValueRange::linear(0.0, 1.0).unwrap(),
            0.0,
            ValueFormat::Number {
                precision: 2,
                suffix: String::new(),
            },
        );
        Rc::new(MemoryBinding::new(meta))
    }

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    #[test]
    fn effects_reach_the_binding_in_order() {
        let binding = memory();
        let mut controller = Controller::new(binding.clone());
        controller.apply(&[Effect::Begin, Effect::Set(n(0.4)), Effect::End]);
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(n(0.4)),
                BindingCall::End
            ]
        );
    }

    #[test]
    fn a_failed_begin_aborts_the_whole_gesture_and_reports_once() {
        let binding = memory();
        binding.fail_next_begin();
        let errors = Rc::new(RefCell::new(Vec::new()));
        let sink = errors.clone();
        let mut controller =
            Controller::new(binding.clone()).on_error(move |e| sink.borrow_mut().push(e.clone()));
        controller.apply(&[Effect::Begin, Effect::Set(n(0.4)), Effect::End]);
        assert!(binding.calls().is_empty());
        assert_eq!(errors.borrow().len(), 1);
        // The next gesture works again.
        controller.apply(&[Effect::Begin, Effect::End]);
        assert_eq!(binding.calls(), vec![BindingCall::Begin, BindingCall::End]);
    }

    #[test]
    fn dropping_mid_gesture_ends_it() {
        let binding = memory();
        {
            let mut controller = Controller::new(binding.clone());
            controller.apply(&[Effect::Begin, Effect::Set(n(0.2))]);
        }
        assert_eq!(
            binding.calls(),
            vec![BindingCall::Begin, BindingCall::Set(n(0.2)), BindingCall::End]
        );
    }

    #[test]
    fn an_end_without_an_open_gesture_is_ignored() {
        let binding = memory();
        let mut controller = Controller::new(binding.clone());
        controller.apply(&[Effect::End]);
        assert!(binding.calls().is_empty());
    }

    #[test]
    fn dropping_a_closed_controller_ends_nothing() {
        let binding = memory();
        {
            let controller = Controller::new(binding.clone());
            drop(controller);
        }
        assert!(binding.calls().is_empty());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features input::`
Expected: FAIL to compile: ``cannot find type `GestureTracker` in this scope`` and
``cannot find type `Controller` in this scope``.

- [ ] **Step 3: Implement the tracker**

Replace everything above `#[cfg(test)]` in `gesture.rs` with:

```rust
//! Keeps `Begin` and `End` paired, whatever order the inputs arrive in.

use super::Effect;
use crate::value::Normalized;

/// Tracks whether a gesture is open and emits only well-formed effect sequences.
#[derive(Debug, Default)]
pub struct GestureTracker {
    open: bool,
}

impl GestureTracker {
    /// True between a `Begin` and its `End`.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens a gesture unless one is open.
    pub fn begin(&mut self, out: &mut Vec<Effect>) {
        if !self.open {
            self.open = true;
            out.push(Effect::Begin);
        }
    }

    /// Sets a value inside the gesture, opening it first if needed.
    pub fn set(&mut self, value: Normalized, out: &mut Vec<Effect>) {
        self.begin(out);
        out.push(Effect::Set(value));
    }

    /// Closes the gesture if one is open.
    pub fn end(&mut self, out: &mut Vec<Effect>) {
        if self.open {
            self.open = false;
            out.push(Effect::End);
        }
    }

    /// A one-shot change (key press, reset): `Begin Set End`, or just `Set` inside an open gesture.
    pub fn complete(&mut self, value: Normalized, out: &mut Vec<Effect>) {
        if self.open {
            out.push(Effect::Set(value));
        } else {
            out.extend([Effect::Begin, Effect::Set(value), Effect::End]);
        }
    }
}
```

- [ ] **Step 4: Implement the controller**

Replace everything above `#[cfg(test)]` in `controller.rs` with:

```rust
//! Applies effects to a binding, handling failures and unfinished gestures.

use std::rc::Rc;

use super::Effect;
use crate::binding::{BindingError, ParamBinding};

/// Receives every binding error a controller meets.
pub type ErrorHandler = Rc<dyn Fn(&BindingError)>;

/// Executes [`Effect`]s on one binding.
///
/// A failing `begin_gesture` aborts the gesture: its `Set` and `End` effects are dropped.
/// Dropping the controller while a gesture is open ends the gesture, so a host never sees an
/// unmatched `Begin` when the effects came from a [`super::GestureTracker`].
///
/// State: `open` means the host has seen `Begin` and not yet `End`; `aborted` means the most
/// recent `Begin` failed, so `Set`/`End` effects are dropped until the next `Begin` clears it.
pub struct Controller {
    binding: Rc<dyn ParamBinding>,
    on_error: Option<ErrorHandler>,
    open: bool,
    aborted: bool,
}

impl Controller {
    /// A controller for `binding` that ignores errors until [`Self::on_error`] is set.
    pub fn new(binding: Rc<dyn ParamBinding>) -> Self {
        Self {
            binding,
            on_error: None,
            open: false,
            aborted: false,
        }
    }

    /// Reports every binding error to `handler` (the composition root logs it).
    pub fn on_error(mut self, handler: impl Fn(&BindingError) + 'static) -> Self {
        self.on_error = Some(Rc::new(handler));
        self
    }

    /// Like [`Self::on_error`], for one handler shared by several controllers.
    pub fn with_error_handler(mut self, handler: ErrorHandler) -> Self {
        self.on_error = Some(handler);
        self
    }

    /// The bound parameter.
    pub fn binding(&self) -> &Rc<dyn ParamBinding> {
        &self.binding
    }

    /// Runs `effects` in order. Expects balanced sequences as emitted by a
    /// [`super::GestureTracker`]; a second `Begin` while open is passed to the binding as-is.
    pub fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::Begin => {
                    self.aborted = false;
                    match self.binding.begin_gesture() {
                        Ok(()) => self.open = true,
                        Err(error) => {
                            self.aborted = true;
                            self.report(&error);
                        }
                    }
                }
                Effect::Set(value) if !self.aborted => {
                    if let Err(error) = self.binding.set_normalized(*value) {
                        self.report(&error);
                    }
                }
                Effect::End if !self.aborted => self.finish(),
                Effect::Set(_) | Effect::End => {}
            }
        }
    }

    fn finish(&mut self) {
        if self.open {
            self.open = false;
            if let Err(error) = self.binding.end_gesture() {
                self.report(&error);
            }
        }
    }

    fn report(&self, error: &BindingError) {
        if let Some(handler) = &self.on_error {
            handler(error);
        }
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.finish();
    }
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 37 tests (28 + 4 gesture + 5 controller).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add effects, the gesture tracker and the binding controller"
```

**Expected output:** `rs-check` green; one commit.
