# Task 7 — The parameter-binding abstraction

> This is Task 7 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 7: The parameter-binding abstraction

**Files:**
- Create: `crates/ui-kit/src/binding/{mod.rs,error.rs,meta.rs,traits.rs,memory.rs}`
- Modify: `crates/ui-kit/src/lib.rs`

**Interfaces:**
- Consumes: `Normalized`, `ValueRange`, `Steps`, `ValueFormat`, `RangeError` (Tasks 4-6).
- Produces (`infamous_ui_kit::binding`):

```rust
pub trait ParamBinding {                      // GUI thread only; &self (interior mutability)
    fn meta(&self) -> &ParamMeta;
    fn normalized(&self) -> Normalized;       // host/app view of the value, cheap
    fn begin_gesture(&self) -> Result<(), BindingError>;
    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError>;
    fn end_gesture(&self) -> Result<(), BindingError>;
}
pub enum BindingError { Gesture(String), Rejected(String), Unavailable }      // thiserror, Clone, PartialEq, Eq
pub enum ParamKind { Continuous, Stepped(Steps), Toggle, Choice(Vec<String>) }
pub struct ParamMeta { pub id: String, pub name: String, pub kind: ParamKind,
                       pub range: ValueRange, pub default_plain: f32, pub format: ValueFormat }
impl ParamMeta {
    pub fn continuous(id: &str, name: &str, range: ValueRange, default_plain: f32, format: ValueFormat) -> Self;
    pub fn stepped(id: &str, name: &str, steps: Steps, default_plain: f32, format: ValueFormat) -> Result<Self, RangeError>;
    pub fn toggle(id: &str, name: &str, default_on: bool) -> Self;
    pub fn choice(id: &str, name: &str, options: Vec<String>, default_index: usize) -> Result<Self, RangeError>; // >= 2 options
    pub fn default_normalized(&self) -> Normalized;
    pub fn display(&self, position: Normalized) -> String;   // format(range.to_plain(position))
}
pub enum BindingCall { Begin, Set(Normalized), End }            // Debug, Clone, Copy, PartialEq
pub struct MemoryBinding { /* meta, value, call log */ }        // implements ParamBinding
impl MemoryBinding {
    pub fn new(meta: ParamMeta) -> Self;                        // starts at the default
    pub fn calls(&self) -> Vec<BindingCall>;   pub fn clear_calls(&self);
    pub fn fail_next_begin(&self);                              // the next begin_gesture fails once
    pub fn set_from_host(&self, value: Normalized);             // as automation would; records no call
}
```

A `Stepped` parameter's range spans its first to last step; a `Choice` has range `0..=(n-1)` and the
plain value is the option index; a `Toggle` uses `ValueRange::UNIT`.

- [ ] **Step 1: Write the failing tests**

Add `pub mod binding;` to `lib.rs` (before `pub mod value;`).

`crates/ui-kit/src/binding/mod.rs`:

```rust
//! The parameter-binding abstraction.

mod error;
mod memory;
mod meta;
mod traits;

pub use error::BindingError;
pub use memory::{BindingCall, MemoryBinding};
pub use meta::{ParamKind, ParamMeta};
pub use traits::ParamBinding;
```

`binding/error.rs` and `binding/traits.rs` are declarations without behaviour; create them now:

```rust
//! Errors a host or application can report back to a widget.

/// A failure of a [`ParamBinding`](super::ParamBinding) call.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BindingError {
    /// The host refused to start or end a gesture.
    #[error("the host rejected the gesture: {0}")]
    Gesture(String),
    /// The host refused a value.
    #[error("the host rejected the value: {0}")]
    Rejected(String),
    /// The parameter does not exist any more (plugin unloaded, project closed).
    #[error("the parameter is no longer available")]
    Unavailable,
}
```

```rust
//! The seam between a widget and whatever owns the parameter.

use super::{BindingError, ParamMeta};
use crate::value::Normalized;

/// A parameter a widget can read and drive.
///
/// All methods are called on the GUI thread. Implementations use interior mutability so a binding can
/// be shared as `Rc<dyn ParamBinding>`, and must not block: a plugin forwards to its host's
/// thread-safe setter, the application sends a command. `Begin` and `End` always come in pairs
/// around zero or more `set_normalized` calls. A failed `begin_gesture` opens no gesture and is
/// not paired with an `end_gesture`; a failed `set_normalized` does not end an open gesture.
pub trait ParamBinding {
    /// Static description of the parameter.
    fn meta(&self) -> &ParamMeta;
    /// The current value as seen by the host or the application. Cheap; called by the sync timer.
    fn normalized(&self) -> Normalized;
    /// The user touched the control.
    fn begin_gesture(&self) -> Result<(), BindingError>;
    /// The user moved the control to `value`.
    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError>;
    /// The user released the control.
    fn end_gesture(&self) -> Result<(), BindingError>;
}
```

`binding/meta.rs` (tests only for now):

```rust
//! What a widget needs to know about a parameter.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continuous_parameter_defaults_to_its_normalised_default() {
        let range = ValueRange::linear(-60.0, 0.0).unwrap();
        let meta = ParamMeta::continuous(
            "threshold",
            "Threshold",
            range,
            -30.0,
            ValueFormat::Db { precision: 1 },
        );
        assert_eq!(meta.default_normalized().get(), 0.5);
        assert_eq!(meta.display(Normalized::new(0.5)), "-30.0 dB");
    }

    #[test]
    fn a_stepped_parameter_spans_its_first_to_last_step() {
        let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
        let meta = ParamMeta::stepped(
            "gr",
            "Reduction",
            steps,
            3.0,
            ValueFormat::Db { precision: 0 },
        )
        .unwrap();
        assert_eq!(meta.range.min(), 1.0);
        assert_eq!(meta.range.max(), 10.0);
        assert!((meta.default_normalized().get() - 2.0 / 9.0).abs() < 1e-6);
    }

    #[test]
    fn a_toggle_is_normalised_zero_or_one() {
        assert_eq!(
            ParamMeta::toggle("bypass", "Bypass", true)
                .default_normalized()
                .get(),
            1.0
        );
        assert_eq!(
            ParamMeta::toggle("bypass", "Bypass", false)
                .default_normalized()
                .get(),
            0.0
        );
    }

    #[test]
    fn a_choice_needs_two_options_and_maps_the_index() {
        let options = vec!["Off".to_owned(), "Drums".to_owned(), "Bass".to_owned()];
        let meta = ParamMeta::choice("preset", "Preset", options, 1).unwrap();
        assert_eq!(meta.default_normalized().get(), 0.5);
        assert!(ParamMeta::choice("p", "P", vec!["Only".to_owned()], 0).is_err());
    }
}
```

`binding/memory.rs` (tests only for now):

```rust
//! An in-memory binding for the gallery and for tests.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{ValueFormat, ValueRange};

    fn binding() -> MemoryBinding {
        let range = ValueRange::linear(0.0, 10.0).unwrap();
        MemoryBinding::new(ParamMeta::continuous(
            "x",
            "X",
            range,
            5.0,
            ValueFormat::Number {
                precision: 1,
                suffix: String::new(),
            },
        ))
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
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features binding::`
Expected: FAIL to compile: ``cannot find type `ParamMeta` in this scope`` and
``cannot find type `MemoryBinding` in this scope``.

- [ ] **Step 3: Implement `ParamMeta`**

Replace everything above `#[cfg(test)]` in `meta.rs` with:

```rust
//! What a widget needs to know about a parameter.

use crate::value::{Normalized, RangeError, Steps, ValueFormat, ValueRange};

/// The kind of control a parameter wants.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamKind {
    /// Any value in the range.
    Continuous,
    /// One of a fixed list of plain values.
    Stepped(Steps),
    /// Off (0) or on (1).
    Toggle,
    /// One of several named options; the plain value is the option index.
    Choice(Vec<String>),
}

/// Static description of a parameter, copied out of the host or the application model.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamMeta {
    /// Stable id, used in logs and by bindings.
    pub id: String,
    /// Name shown as the caption or title.
    pub name: String,
    /// The control kind.
    pub kind: ParamKind,
    /// Plain-value range and scale.
    pub range: ValueRange,
    /// Plain value restored by a double click.
    pub default_plain: f32,
    /// How plain values are shown.
    pub format: ValueFormat,
}

impl ParamMeta {
    /// A continuous parameter.
    pub fn continuous(
        id: &str,
        name: &str,
        range: ValueRange,
        default_plain: f32,
        format: ValueFormat,
    ) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Continuous,
            range,
            default_plain,
            format,
        }
    }

    /// A parameter that takes one of `steps`; the range spans the first to the last step.
    pub fn stepped(
        id: &str,
        name: &str,
        steps: Steps,
        default_plain: f32,
        format: ValueFormat,
    ) -> Result<Self, RangeError> {
        let values = steps.values();
        let range = ValueRange::linear(values[0], values[values.len() - 1])?;
        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Stepped(steps),
            range,
            default_plain,
            format,
        })
    }

    /// An on/off parameter.
    pub fn toggle(id: &str, name: &str, default_on: bool) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Toggle,
            range: ValueRange::UNIT,
            default_plain: if default_on { 1.0 } else { 0.0 },
            format: ValueFormat::Number {
                precision: 0,
                suffix: String::new(),
            },
        }
    }

    /// A choice between at least two named options.
    pub fn choice(
        id: &str,
        name: &str,
        options: Vec<String>,
        default_index: usize,
    ) -> Result<Self, RangeError> {
        let range = ValueRange::linear(0.0, options.len().saturating_sub(1) as f32)?;
        let default_plain = default_index.min(options.len() - 1) as f32;
        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Choice(options),
            range,
            default_plain,
            format: ValueFormat::Number {
                precision: 0,
                suffix: String::new(),
            },
        })
    }

    /// The default value as a normalised position.
    pub fn default_normalized(&self) -> Normalized {
        self.range.to_normalized(self.default_plain)
    }

    /// The plain value at `position`, shown with this parameter's format.
    pub fn display(&self, position: Normalized) -> String {
        self.format.format(self.range.to_plain(position))
    }
}
```

- [ ] **Step 4: Implement `MemoryBinding`**

Replace everything above `#[cfg(test)]` in `memory.rs` with:

```rust
//! An in-memory binding for the gallery and for tests.

use std::cell::{Cell, RefCell};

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

    /// Changes the value as the host would (automation, preset); records no call.
    pub fn set_from_host(&self, value: Normalized) {
        self.value.set(value);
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
        self.value.set(value);
        self.calls.borrow_mut().push(BindingCall::Set(value));
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        self.calls.borrow_mut().push(BindingCall::End);
        Ok(())
    }
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 28 tests (21 value + 4 meta + 3 memory).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add ParamBinding, ParamMeta and the in-memory binding"
```

**Expected output:** `rs-check` green; one commit.
