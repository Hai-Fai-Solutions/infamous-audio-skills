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
///
/// # Contract
///
/// - `normalized()` must return the value last passed to `set_normalized` (or the host's value,
///   if the host moved it since) without waiting for any round trip. Bindings backed by a
///   command queue keep an optimistic local copy.
/// - `meta()` is read once when the widget is built and treated as immutable. If parameter
///   info changes, the binding must rebuild the widget.
/// - `normalized()` is the plain (unmodulated) value. Modulation, if any, is not shown by the
///   v1 widgets.
///
/// Hosts can verify this contract with [`crate::binding::conformance::check`].
///
/// Host values never fight the user: while a gesture is open the widgets ignore whatever
/// `normalized()` reports (the `Controller` enforces this). A sync tick only
/// reads `normalized()` and never writes to the binding.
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
