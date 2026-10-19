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
        )
        .unwrap();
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
            vec![
                BindingCall::Begin,
                BindingCall::Set(n(0.2)),
                BindingCall::End
            ]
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
