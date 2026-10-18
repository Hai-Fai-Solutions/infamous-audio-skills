//! Pure value types: positions, ranges, steps and text.

mod normalized;
mod range;

pub use normalized::Normalized;
pub use range::{RangeError, Scale, ValueRange};
