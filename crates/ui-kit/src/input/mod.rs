//! Input handling as pure state machines: window events in, binding effects out.

mod continuous;
mod controller;
mod dial;
mod effect;
mod gesture;
pub(crate) mod settle;
mod slider;

pub use crate::binding::{BindingFailure, GesturePhase};
pub use continuous::*;
pub use controller::{Controller, ErrorHandler};
pub use dial::{DialInput, DialModel, SWEEP_DEG, SWEEP_START_DEG};
pub use effect::Effect;
pub use gesture::GestureTracker;
pub use slider::{SliderInput, SliderModel, track_fraction};
