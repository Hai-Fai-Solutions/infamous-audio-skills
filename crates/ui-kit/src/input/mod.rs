//! Input handling as pure state machines: window events in, binding effects out.

mod continuous;
mod controller;
mod dial;
mod effect;
mod gesture;
mod scalar;
pub(crate) mod settle;
mod slider;
mod text;

pub use crate::binding::{BindingFailure, GesturePhase};
pub use continuous::{ControlKey, SCROLL_PER_NOTCH, key_target, logical};
pub use controller::{Controller, ErrorHandler};
pub use dial::{DialInput, DialModel, SWEEP_DEG, SWEEP_START_DEG};
pub use effect::Effect;
pub use gesture::GestureTracker;
pub use slider::{SliderInput, SliderModel, track_fraction};
pub use text::TextDraft;

/// The arrow-key step, read by the slider view for its accessibility node; crate-internal
/// like the other tuning constants, and only used by the `gui` feature.
#[cfg(feature = "gui")]
pub(crate) use continuous::KEY_STEP;
/// The tuning constants of the continuous controls: crate-internal, so they cannot become
/// API by accident (P8).
pub(crate) use continuous::{
    DRAG_PER_PIXEL, FINE_FACTOR, STEPPED_FINE_PIXELS_PER_STEP, STEPPED_PIXELS_PER_STEP, fine_factor,
};
