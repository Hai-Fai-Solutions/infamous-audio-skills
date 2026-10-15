//! Errors returned by `Application::execute`. A failed command changes nothing.

use infamous_domain::{GraphError, StemId};

use crate::diagnostics::{QueryError, SettingsError};

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// Log settings failed validation.
    #[error("invalid log settings")]
    InvalidSettings(#[from] SettingsError),
    /// Log query failed validation.
    #[error("invalid log query")]
    InvalidQuery(#[from] QueryError),
    /// The graph or a mix value failed validation.
    #[error("invalid graph")]
    InvalidGraph(#[from] GraphError),
    /// No such stem in the loaded graph.
    #[error("unknown stem {0:?}")]
    UnknownStem(StemId),
    /// An adapter behind a port failed.
    #[error("{port} failed: {message}")]
    Port {
        /// Name of the port.
        port: &'static str,
        /// Adapter error message.
        message: String,
    },
}
