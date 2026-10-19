//! Conformance checks for [`ParamBinding`] implementers.
//!
//! Widgets rely on a small contract from their binding. Hosts and applications can use
//! [`check`] in their own tests to verify that a binding satisfies it.

use super::ParamBinding;
use crate::value::Normalized;

/// Tolerance used when comparing normalised values.
const EPSILON: f32 = 1e-6;

/// A violation of the [`ParamBinding`] contract caught by [`check`].
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ConformanceError {
    /// A binding did not report the value that was just written.
    #[error(
        "normalized() after set_normalized({written}) returned {read}: bindings must report the written value until the host says otherwise"
    )]
    NotReadYourWrites {
        /// The value that was written.
        written: f32,
        /// The value that was read back.
        read: f32,
    },
    /// A `Begin`/`End` pair was not well formed.
    #[error("a gesture did not pair: {0}")]
    Unpaired(&'static str),
}

/// Runs a short sequence that every binding must pass.
///
/// The binding must be read-your-writes: after `set_normalized`, `normalized()` returns
/// the same value until the host itself changes it. `begin_gesture` and `end_gesture`
/// must succeed and bracket the change.
pub fn check(binding: &dyn ParamBinding) -> Result<(), ConformanceError> {
    binding
        .begin_gesture()
        .map_err(|_| ConformanceError::Unpaired("begin_gesture returned an error"))?;

    let written = Normalized::new(0.25);
    binding
        .set_normalized(written)
        .map_err(|_| ConformanceError::Unpaired("set_normalized returned an error"))?;

    let read = binding.normalized();
    if (read.get() - written.get()).abs() >= EPSILON {
        return Err(ConformanceError::NotReadYourWrites {
            written: written.get(),
            read: read.get(),
        });
    }

    binding
        .end_gesture()
        .map_err(|_| ConformanceError::Unpaired("end_gesture returned an error"))?;

    let read_after = binding.normalized();
    if (read_after.get() - written.get()).abs() >= EPSILON {
        return Err(ConformanceError::NotReadYourWrites {
            written: written.get(),
            read: read_after.get(),
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{BindingError, MemoryBinding, ParamMeta};
    use crate::value::{ValueFormat, ValueRange};

    fn meta() -> ParamMeta {
        ParamMeta::continuous(
            "x",
            "X",
            ValueRange::linear(0.0, 10.0).unwrap(),
            5.0,
            ValueFormat::Number {
                precision: 1,
                suffix: String::new(),
            },
        )
        .unwrap()
    }

    #[test]
    fn memory_binding_conforms() {
        let binding = MemoryBinding::new(meta());
        assert!(check(&binding).is_ok());
    }

    #[test]
    fn a_binding_that_reports_the_old_value_fails() {
        let binding = StaleBinding::new(meta());
        assert_eq!(
            check(&binding),
            Err(ConformanceError::NotReadYourWrites {
                written: 0.25,
                read: 0.0,
            })
        );
    }

    #[test]
    fn an_unpaired_binding_fails() {
        let binding = UnpairedBinding::new(meta());
        assert!(
            matches!(check(&binding), Err(ConformanceError::Unpaired(_))),
            "a binding that cannot end its gesture should fail"
        );
    }

    /// A binding that accepts writes but never reflects them in `normalized()`.
    #[derive(Debug)]
    struct StaleBinding {
        meta: ParamMeta,
    }

    impl StaleBinding {
        fn new(meta: ParamMeta) -> Self {
            Self { meta }
        }
    }

    impl ParamBinding for StaleBinding {
        fn meta(&self) -> &ParamMeta {
            &self.meta
        }

        fn normalized(&self) -> Normalized {
            Normalized::MIN
        }

        fn begin_gesture(&self) -> Result<(), BindingError> {
            Ok(())
        }

        fn set_normalized(&self, _value: Normalized) -> Result<(), BindingError> {
            Ok(())
        }

        fn end_gesture(&self) -> Result<(), BindingError> {
            Ok(())
        }
    }

    /// A binding that begins a gesture but cannot end it.
    #[derive(Debug)]
    struct UnpairedBinding {
        meta: ParamMeta,
    }

    impl UnpairedBinding {
        fn new(meta: ParamMeta) -> Self {
            Self { meta }
        }
    }

    impl ParamBinding for UnpairedBinding {
        fn meta(&self) -> &ParamMeta {
            &self.meta
        }

        fn normalized(&self) -> Normalized {
            Normalized::new(0.25)
        }

        fn begin_gesture(&self) -> Result<(), BindingError> {
            Ok(())
        }

        fn set_normalized(&self, _value: Normalized) -> Result<(), BindingError> {
            Ok(())
        }

        fn end_gesture(&self) -> Result<(), BindingError> {
            Err(BindingError::Gesture("unpaired".to_owned()))
        }
    }
}
