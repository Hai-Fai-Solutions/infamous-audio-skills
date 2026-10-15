//! Application layer: use cases, the command layer, middleware and ports.
//!
//! Everything a user (or later the MCP interface) does enters as a [`Command`]. See the
//! architecture spec, sections 2 and 3.

mod command;
mod diagnostics;
mod error;
mod event;
mod ports;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use command::{Command, CommandId};
pub use diagnostics::{
    LogLevel, LogQuery, LogQueryResult, LogRecord, LogSettings, QueryError, SettingsError,
};
pub use error::AppError;
pub use event::Event;
pub use ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
