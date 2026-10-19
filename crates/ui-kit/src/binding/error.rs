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

/// Which part of a gesture produced a binding error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GesturePhase {
    /// The start of a gesture (`begin_gesture`).
    Begin,
    /// A move inside a gesture (`set_normalized`).
    Set,
    /// The end of a gesture (`end_gesture`).
    End,
}

/// A binding error enriched with the parameter id, widget name and gesture phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingFailure {
    /// Stable identifier of the parameter whose binding failed.
    pub param_id: String,
    /// Name of the widget kind that drove the gesture.
    pub widget: &'static str,
    /// Which part of the gesture failed.
    pub phase: GesturePhase,
    /// The underlying error returned by the binding.
    pub error: BindingError,
}
