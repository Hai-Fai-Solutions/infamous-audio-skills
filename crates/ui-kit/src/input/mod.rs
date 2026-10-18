//! Input handling as pure state machines: window events in, binding effects out.

mod continuous;
mod controller;
mod effect;
mod gesture;

pub use continuous::*;
pub use controller::{Controller, ErrorHandler};
pub use effect::Effect;
pub use gesture::GestureTracker;
