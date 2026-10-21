//! The `rmcp` server: it forwards `tools/list` and `tools/call` to the read-only tool layer.
//!
//! The server itself knows nothing about what a tool does: it hands the call to the
//! [`ToolBridge`], and the thread that owns the application answers through the tool layer.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ServerConfig, Tool,
};
use rmcp::service::{RequestContext, ServerInitializeError};
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;

use crate::bridge::ToolBridge;
use crate::tools::{ToolError, ToolInfo};
use crate::transport::{LineTransport, write_lines};

/// The result of a tool call, in the shape the SDK expects.
///
/// A tool that failed is a *result* with `is_error` set, not a protocol error: the client
/// shows the message. Only an unknown tool is a protocol error (see [`protocol_error`]).
pub fn tool_result(result: Result<Value, ToolError>) -> CallToolResult {
    match result {
        Ok(value) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

/// The text of a tool result.
pub fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text().map(|text| text.text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The protocol error for a tool error, if it is one.
///
/// An unknown tool cannot be routed at all, so it is an invalid-params error; every other
/// failure is a normal result that carries the message.
pub fn protocol_error(error: &ToolError) -> Option<ErrorData> {
    match error {
        ToolError::UnknownTool(name) => Some(ErrorData::invalid_params(
            format!("unknown tool {name:?}"),
            None,
        )),
        ToolError::InvalidArguments(_) | ToolError::Failed(_) => None,
    }
}

/// The SDK's tool catalogue: the same names, descriptions and schemas as the tool layer.
pub fn tool_list(tools: &[ToolInfo]) -> Vec<Tool> {
    tools
        .iter()
        .map(|tool| {
            let schema = match &tool.input_schema {
                Value::Object(properties) => properties.clone(),
                _ => JsonObject::new(),
            };
            Tool::new(tool.name, tool.description, schema)
        })
        .collect()
}

/// The diagnostics MCP server.
///
/// It is a thin [`ServerHandler`]: the catalogue comes from the tool layer and every call
/// travels to the application through the [`ToolBridge`].
pub struct DiagnosticsServer {
    tools: Vec<ToolInfo>,
    bridge: ToolBridge,
    name: String,
    version: String,
}

impl DiagnosticsServer {
    /// A server for `tools`, reaching the application through `bridge`.
    pub fn new(tools: Vec<ToolInfo>, bridge: ToolBridge, name: &str, version: &str) -> Self {
        Self {
            tools,
            bridge,
            name: name.to_owned(),
            version: version.to_owned(),
        }
    }
}

impl ServerHandler for DiagnosticsServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(self.name.clone(), self.version.clone()))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tool_list(&self.tools)))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        match self.bridge.call(&request.name, arguments).await {
            Ok(value) => Ok(CallToolResponse::Complete(tool_result(Ok(value)))),
            Err(error) => match protocol_error(&error) {
                Some(protocol) => Err(protocol),
                None => Ok(CallToolResponse::Complete(tool_result(Err(error)))),
            },
        }
    }
}

/// Serves the tools over stdio until the client disconnects.
///
/// The runtime is current-thread and lives on the calling (worker) thread: the application
/// stays on its own thread and is reached through the [`ToolBridge`].
pub fn run_stdio(
    tools: Vec<ToolInfo>,
    bridge: ToolBridge,
    name: &str,
    version: &str,
) -> std::io::Result<()> {
    let server = DiagnosticsServer::new(tools, bridge, name, version);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async move {
        // The replies go through one queue that one task empties: they can never
        // interleave, and a queued line is written even when the SDK drops the
        // transport's read future.
        let (lines, queue) = tokio::sync::mpsc::unbounded_channel();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        // The writer reports a broken output: the client closed its read end of
        // stdout while stdin stays open. The reply is lost and the server must
        // end with the client, not wait for a stdin that may never close (D2).
        let (report, mut broken) = tokio::sync::mpsc::unbounded_channel::<std::io::Error>();
        let writer = tokio::spawn(async move {
            if let Err(error) = write_lines(tokio::io::stdout(), queue, stopped).await {
                let _ = report.send(error);
            }
        });
        // The transport is ours, not the SDK's: it answers an oversized line with a
        // parse error instead of dropping it in silence.
        let transport = LineTransport::new(tokio::io::stdin(), lines);
        let running = tokio::select! {
            result = server.serve(transport) => match result {
                Ok(running) => running,
                // The peer went away before the handshake: a client that only
                // probes the binary closes stdin and expects a clean end (D3).
                Err(error) if peer_gone(&error) => return Ok(()),
                Err(error) => return Err(std::io::Error::other(error)),
            },
            // The output broke before the handshake: the client is gone.
            _ = broken.recv() => return Ok(()),
        };
        // The client may be gone while stdin stays open: the reply cannot be written
        // and the server would linger until the stdin closes. The writer's failure
        // ends the server (D2).
        tokio::select! {
            result = running.waiting() => {
                result.map(|_| ()).map_err(std::io::Error::other)?;
            }
            // The output broke: the client is gone.
            _ = broken.recv() => {}
        }
        // Everything that is queued is written before the process leaves.
        let _ = stop.send(());
        let _ = writer.await;
        Ok(())
    });
    // The runtime must not wait for the blocking reader of stdin: the client may
    // keep its end of stdin open while it is gone (D2), and the server ends
    // anyway. The reader stops with the process.
    runtime.shutdown_background();
    result
}

/// True when the peer closed the connection instead of speaking the protocol.
///
/// A client that closes its end of the pipe before the handshake is not a broken
/// server: it is a client that left. The server ends normally then (D3).
fn peer_gone(error: &ServerInitializeError) -> bool {
    matches!(error, ServerInitializeError::ConnectionClosed(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_successful_tool_result_is_one_text_content_holding_the_json() {
        let result = tool_result(Ok(json!({"running": false})));
        assert!(!result.is_error.unwrap_or(false));
        assert_eq!(text_of(&result), r#"{"running":false}"#);
    }

    #[test]
    fn a_failed_tool_is_an_error_result_with_the_message() {
        let result = tool_result(Err(ToolError::InvalidArguments(
            "limit must be at least 1".into(),
        )));
        assert_eq!(result.is_error, Some(true));
        assert!(text_of(&result).contains("limit"));
    }

    #[test]
    fn an_unknown_tool_is_a_protocol_error_not_a_result() {
        assert!(protocol_error(&ToolError::UnknownTool("play".into())).is_some());
        assert!(protocol_error(&ToolError::Failed("x".into())).is_none());
        assert!(protocol_error(&ToolError::InvalidArguments("x".into())).is_none());
    }

    /// A client that closed the connection is not a broken server: the SDK says
    /// "connection closed", and the server ends normally (D3).
    #[test]
    fn a_closed_connection_is_a_client_that_left() {
        assert!(peer_gone(&ServerInitializeError::ConnectionClosed(
            "initialize request".into()
        )));
        assert!(!peer_gone(&ServerInitializeError::Cancelled));
    }

    #[test]
    fn the_tool_catalogue_keeps_names_descriptions_and_schemas() {
        let dir = tempfile::tempdir().unwrap();
        let listed = tool_list(&crate::ToolSet::new(dir.path().join("s.json")).list());
        assert_eq!(listed.len(), 5);
        assert_eq!(&*listed[0].name, "logs_query");
        assert!(listed[0].input_schema.get("properties").is_some());
    }
}
