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
