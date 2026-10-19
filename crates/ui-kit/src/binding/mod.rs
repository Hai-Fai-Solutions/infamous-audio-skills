//! The parameter-binding abstraction.

pub mod conformance;
mod error;
mod memory;
mod meta;
mod traits;

pub use error::BindingError;
pub use memory::{BindingCall, MemoryBinding};
pub use meta::{MetaError, ParamKind, ParamMeta};
pub use traits::ParamBinding;
