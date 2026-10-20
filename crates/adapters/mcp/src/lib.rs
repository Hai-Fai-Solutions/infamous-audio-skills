//! The transport-free half of the diagnostics MCP server: read-only tools and the status
//! snapshot the running app writes (spec S14).
//!
//! The crate never talks to the application itself: it turns a tool name and JSON arguments
//! into a *fixed allowlist of read-only commands* and hands them to an executor closure. The
//! `rmcp` server and the CLI subcommand are a separate layer.

mod status;
mod tools;

pub use status::{
    AppStatus, EngineStatus, JobStatus, ProjectStatus, STALE_AFTER_MS, StatusReading, read_status,
    write_status,
};
pub use tools::{Executor, ToolError, ToolInfo, ToolSet};
