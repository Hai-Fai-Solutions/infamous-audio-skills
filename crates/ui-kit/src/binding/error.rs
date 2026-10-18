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
