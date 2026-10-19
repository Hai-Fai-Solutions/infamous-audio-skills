//! An in-memory binding for the gallery and for tests.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use super::{BindingError, ParamBinding, ParamMeta};
use crate::value::Normalized;

/// One call a widget made on a [`MemoryBinding`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BindingCall {
    /// `begin_gesture`.
    Begin,
    /// `set_normalized`.
    Set(Normalized),
    /// `end_gesture`.
    End,
}

/// Stores a value and records every call it receives.
#[derive(Debug)]
pub struct MemoryBinding {
    meta: ParamMeta,
    value: Cell<Normalized>,
    calls: RefCell<Vec<BindingCall>>,
    fail_begin: Cell<bool>,
    lag: Cell<usize>,
    pending: RefCell<VecDeque<Normalized>>,
}

impl MemoryBinding {
    /// A binding that starts at the parameter's default.
    pub fn new(meta: ParamMeta) -> Self {
        let value = Cell::new(meta.default_normalized());
        Self {
            meta,
            value,
            calls: RefCell::new(Vec::new()),
            fail_begin: Cell::new(false),
            lag: Cell::new(0),
            pending: RefCell::new(VecDeque::new()),
        }
    }

    /// The recorded calls, oldest first.
    pub fn calls(&self) -> Vec<BindingCall> {
        self.calls.borrow().clone()
    }

    /// Forgets the recorded calls.
    pub fn clear_calls(&self) {
        self.calls.borrow_mut().clear();
    }

    /// Makes the next `begin_gesture` fail once.
    pub fn fail_next_begin(&self) {
        self.fail_begin.set(true);
    }

    /// Delays the effect of `set_normalized` by `ticks` calls.
    ///
    /// A lag of zero applies writes immediately. A lag of `N` means the value returned by
    /// `normalized()` is the value written `N` calls ago, allowing tests to model a slow
    /// host binding.
    pub fn lag(&self, ticks: usize) {
        self.lag.set(ticks);
        self.drain_pending();
    }

    /// Changes the value as the host would (automation, preset); records no call.
    pub fn set_from_host(&self, value: Normalized) {
        self.value.set(value);
        self.pending.borrow_mut().clear();
    }

    fn drain_pending(&self) {
        let lag = self.lag.get();
        let mut pending = self.pending.borrow_mut();
        while pending.len() > lag {
            if let Some(value) = pending.pop_front() {
                self.value.set(value);
            }
        }
    }
}

impl ParamBinding for MemoryBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        self.value.get()
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        if self.fail_begin.replace(false) {
            return Err(BindingError::Gesture("refused".to_owned()));
        }
        self.calls.borrow_mut().push(BindingCall::Begin);
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        self.pending.borrow_mut().push_back(value);
        self.drain_pending();
        self.calls.borrow_mut().push(BindingCall::Set(value));
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        self.calls.borrow_mut().push(BindingCall::End);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{ValueFormat, ValueRange};

    fn binding() -> MemoryBinding {
        let range = ValueRange::linear(0.0, 10.0).unwrap();
        MemoryBinding::new(
            ParamMeta::continuous(
                "x",
                "X",
                range,
                5.0,
                ValueFormat::Number {
                    precision: 1,
                    suffix: String::new(),
                },
            )
            .unwrap(),
        )
    }

    #[test]
    fn it_starts_at_the_default_and_records_calls_in_order() {
        let b = binding();
        assert_eq!(b.normalized().get(), 0.5);
        b.begin_gesture().unwrap();
        b.set_normalized(Normalized::new(0.8)).unwrap();
        b.end_gesture().unwrap();
        assert_eq!(
            b.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.8)),
                BindingCall::End
            ]
        );
        assert_eq!(b.normalized().get(), 0.8);
    }

    #[test]
    fn host_changes_are_not_recorded_as_calls() {
        let b = binding();
        b.set_from_host(Normalized::new(0.1));
        assert_eq!(b.normalized().get(), 0.1);
        assert!(b.calls().is_empty());
    }

    #[test]
    fn a_failing_begin_fails_once_and_records_nothing() {
        let b = binding();
        b.fail_next_begin();
        assert!(b.begin_gesture().is_err());
        assert!(b.calls().is_empty());
        assert!(b.begin_gesture().is_ok());
    }
}
