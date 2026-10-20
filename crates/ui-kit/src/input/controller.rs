//! Applies effects to a binding, handling failures and unfinished gestures.

use std::rc::Rc;

use super::Effect;
use crate::binding::{BindingError, BindingFailure, GesturePhase, ParamBinding};

/// Receives every binding error a controller meets.
pub type ErrorHandler = Rc<dyn Fn(&BindingFailure)>;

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
    widget: &'static str,
    open: bool,
    aborted: bool,
    set_error_reported: bool,
    unavailable: bool,
}

impl Controller {
    /// A controller for `binding` that ignores errors until [`Self::on_error`] is set.
    pub fn new(binding: Rc<dyn ParamBinding>) -> Self {
        Self {
            binding,
            on_error: None,
            widget: "widget",
            open: false,
            aborted: false,
            set_error_reported: false,
            unavailable: false,
        }
    }

    /// Reports every binding error to `handler` (the composition root logs it).
    pub fn on_error(mut self, handler: impl Fn(&BindingFailure) + 'static) -> Self {
        self.on_error = Some(Rc::new(handler));
        self
    }

    /// Like [`Self::on_error`], for one handler shared by several controllers.
    pub fn with_error_handler(mut self, handler: ErrorHandler) -> Self {
        self.on_error = Some(handler);
        self
    }

    /// Sets the widget name used in error reports (default `"widget"`).
    pub fn widget(mut self, name: &'static str) -> Self {
        self.widget = name;
        self
    }

    /// True once any binding call returned [`BindingError::Unavailable`].
    pub fn is_unavailable(&self) -> bool {
        self.unavailable
    }

    /// The bound parameter.
    pub fn binding(&self) -> &Rc<dyn ParamBinding> {
        &self.binding
    }

    /// Runs `effects` in order. Expects balanced sequences as emitted by a
    /// [`super::GestureTracker`]; a second `Begin` while a gesture is already open is ignored.
    pub fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::Begin if !self.open => {
                    self.aborted = false;
                    self.set_error_reported = false;
                    match self.binding.begin_gesture() {
                        Ok(()) => self.open = true,
                        Err(error) => {
                            self.aborted = true;
                            self.report(GesturePhase::Begin, &error);
                        }
                    }
                }
                Effect::Begin => {}
                Effect::Set(value) if !self.aborted && self.open => {
                    match self.binding.set_normalized(*value) {
                        Ok(()) => {}
                        Err(error) if !self.set_error_reported => {
                            self.set_error_reported = true;
                            self.report(GesturePhase::Set, &error);
                        }
                        Err(_) => {}
                    }
                }
                Effect::Set(_) => {}
                Effect::End if !self.aborted && self.open => self.finish(),
                Effect::End => {}
            }
        }
    }

    fn finish(&mut self) {
        if self.open {
            self.open = false;
            if let Err(error) = self.binding.end_gesture() {
                self.report(GesturePhase::End, &error);
            }
        }
    }

    fn report(&mut self, phase: GesturePhase, error: &BindingError) {
        if *error == BindingError::Unavailable {
            self.unavailable = true;
        }
        if let Some(handler) = &self.on_error {
            handler(&BindingFailure {
                param_id: self.binding.meta().id().to_owned(),
                widget: self.widget,
                phase,
                error: error.clone(),
            });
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
    use crate::binding::{BindingCall, BindingError, MemoryBinding, ParamBinding, ParamMeta};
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

    fn memory_with_id(id: &str) -> Rc<MemoryBinding> {
        let meta = ParamMeta::continuous(
            id,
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

    /// Test wrapper around [`MemoryBinding`] that can be told to fail calls.
    #[derive(Debug)]
    struct FaultyBinding {
        inner: Rc<MemoryBinding>,
        set_error: RefCell<Option<BindingError>>,
        end_error: RefCell<Option<BindingError>>,
        all_error: RefCell<Option<BindingError>>,
    }

    impl FaultyBinding {
        fn new(inner: Rc<MemoryBinding>) -> Self {
            Self {
                inner,
                set_error: RefCell::new(None),
                end_error: RefCell::new(None),
                all_error: RefCell::new(None),
            }
        }

        fn fail_every_set(&self, error: BindingError) {
            *self.set_error.borrow_mut() = Some(error);
        }

        fn fail_every_end(&self, error: BindingError) {
            *self.end_error.borrow_mut() = Some(error);
        }

        fn fail_with(&self, error: BindingError) {
            *self.all_error.borrow_mut() = Some(error);
        }
    }

    impl ParamBinding for FaultyBinding {
        fn meta(&self) -> &ParamMeta {
            self.inner.meta()
        }

        fn normalized(&self) -> Normalized {
            self.inner.normalized()
        }

        fn begin_gesture(&self) -> Result<(), BindingError> {
            if let Some(error) = self.all_error.borrow().clone() {
                return Err(error);
            }
            self.inner.begin_gesture()
        }

        fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
            if let Some(error) = self.all_error.borrow().clone() {
                return Err(error);
            }
            if let Some(error) = self.set_error.borrow().clone() {
                return Err(error);
            }
            self.inner.set_normalized(value)
        }

        fn end_gesture(&self) -> Result<(), BindingError> {
            if let Some(error) = self.all_error.borrow().clone() {
                return Err(error);
            }
            if let Some(error) = self.end_error.borrow().clone() {
                return Err(error);
            }
            self.inner.end_gesture()
        }
    }

    fn error_sink() -> (
        Rc<RefCell<Vec<BindingFailure>>>,
        impl Fn(&BindingFailure) + Clone + 'static,
    ) {
        let errors = Rc::new(RefCell::new(Vec::new()));
        let sink = errors.clone();
        let handler = move |f: &BindingFailure| sink.borrow_mut().push(f.clone());
        (errors, handler)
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

    #[test]
    fn a_failing_set_is_reported_once_per_gesture() {
        let inner = memory_with_id("wet");
        let binding = Rc::new(FaultyBinding::new(inner.clone()));
        binding.fail_every_set(BindingError::Rejected("bad".to_owned()));
        let (errors, handler) = error_sink();
        let mut controller = Controller::new(binding.clone())
            .widget("dial")
            .on_error(handler);
        controller.apply(&[
            Effect::Begin,
            Effect::Set(n(0.1)),
            Effect::Set(n(0.2)),
            Effect::Set(n(0.3)),
            Effect::Set(n(0.4)),
            Effect::Set(n(0.5)),
            Effect::End,
        ]);
        assert_eq!(errors.borrow().len(), 1);
        let failure = &errors.borrow()[0];
        assert_eq!(failure.param_id, "wet");
        assert_eq!(failure.widget, "dial");
        assert_eq!(failure.phase, GesturePhase::Set);
        assert_eq!(failure.error, BindingError::Rejected("bad".to_owned()));
        assert_eq!(inner.calls(), vec![BindingCall::Begin, BindingCall::End]);
    }

    #[test]
    fn the_latch_resets_on_the_next_gesture() {
        let inner = memory_with_id("x");
        let binding = Rc::new(FaultyBinding::new(inner.clone()));
        binding.fail_every_set(BindingError::Rejected("bad".to_owned()));
        let (errors, handler) = error_sink();
        let mut controller = Controller::new(binding.clone())
            .widget("w")
            .on_error(handler);
        controller.apply(&[Effect::Begin, Effect::Set(n(0.1)), Effect::End]);
        controller.apply(&[Effect::Begin, Effect::Set(n(0.2)), Effect::End]);
        assert_eq!(errors.borrow().len(), 2);
        assert!(errors.borrow().iter().all(|f| f.phase == GesturePhase::Set));
    }

    #[test]
    fn a_failing_end_is_always_reported() {
        let inner = memory_with_id("x");
        let binding = Rc::new(FaultyBinding::new(inner.clone()));
        binding.fail_every_end(BindingError::Gesture("no".to_owned()));
        let (errors, handler) = error_sink();
        let mut controller = Controller::new(binding.clone())
            .widget("w")
            .on_error(handler);
        controller.apply(&[Effect::Begin, Effect::Set(n(0.1)), Effect::End]);
        controller.apply(&[Effect::Begin, Effect::Set(n(0.2)), Effect::End]);
        assert_eq!(errors.borrow().len(), 2);
        assert!(errors.borrow().iter().all(|f| f.phase == GesturePhase::End));
    }

    #[test]
    fn a_second_begin_while_open_never_reaches_the_binding() {
        let binding = memory_with_id("x");
        let mut controller = Controller::new(binding.clone());
        controller.apply(&[
            Effect::Begin,
            Effect::Begin,
            Effect::Set(n(0.5)),
            Effect::End,
        ]);
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(n(0.5)),
                BindingCall::End,
            ]
        );
    }

    #[test]
    fn unavailable_marks_the_controller() {
        let inner = memory_with_id("x");
        let binding = Rc::new(FaultyBinding::new(inner.clone()));
        binding.fail_with(BindingError::Unavailable);
        let mut controller = Controller::new(binding.clone()).widget("w");
        assert!(!controller.is_unavailable());
        controller.apply(&[Effect::Begin]);
        assert!(controller.is_unavailable());
    }

    #[test]
    fn dropping_after_a_clean_gesture_sends_no_extra_end() {
        let binding = memory_with_id("x");
        {
            let mut controller = Controller::new(binding.clone());
            controller.apply(&[Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
        }
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(n(0.5)),
                BindingCall::End,
            ]
        );
    }

    #[test]
    fn begin_end_begin_end_is_four_calls_in_order() {
        let binding = memory_with_id("x");
        let mut controller = Controller::new(binding.clone());
        controller.apply(&[Effect::Begin, Effect::End, Effect::Begin, Effect::End]);
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::End,
                BindingCall::Begin,
                BindingCall::End,
            ]
        );
    }

    #[test]
    fn dropping_mid_gesture_ends_it_once() {
        let binding = memory_with_id("x");
        {
            let mut controller = Controller::new(binding.clone());
            controller.apply(&[Effect::Begin, Effect::Set(n(0.2))]);
        }
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(n(0.2)),
                BindingCall::End,
            ]
        );
    }
}
