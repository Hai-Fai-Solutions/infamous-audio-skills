//! The diagnostics MCP server (spec S14): read-only tools, the status snapshot the running
//! app writes, and the `rmcp` stdio server that exposes them.
//!
//! The crate never talks to the application itself: it turns a tool name and JSON arguments
//! into a *fixed allowlist of read-only commands* and hands them to an executor closure. The
//! `rmcp` server lives in its own module, so the tool layer stays free of the SDK, and the
//! bridge carries every call to the thread that owns the application (the application is not
//! `Send` and must stay where it was built).

mod bridge;
mod handler;
mod status;
mod tools;
mod transport;

pub use bridge::{ToolBridge, ToolRequest, serve_requests};
pub use handler::{DiagnosticsServer, protocol_error, run_stdio, text_of, tool_list, tool_result};
pub use status::{
    AppStatus, EngineStatus, FUTURE_TOLERANCE_MS, JobStatus, ProjectStatus, STALE_AFTER_MS,
    StatusReading, read_status, write_status,
};
pub use tools::{Executor, ToolError, ToolInfo, ToolSet};
