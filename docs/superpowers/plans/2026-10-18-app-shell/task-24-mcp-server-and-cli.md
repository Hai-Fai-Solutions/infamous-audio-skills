# Task 24 — `adapters/mcp`: the `rmcp` server, and `infamous-audio mcp`

> Task 24 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 10, Task 23 · **Can run in parallel with:** 11, 18, 19 · **Shared files (append conflicts possible):** apps/cli/src/main.rs

The stdio half of the diagnostics MCP server (spec S14, S15), on the official Rust SDK **`rmcp`**.
Task 23's `ToolSet` is SDK-free and stays the only place that knows what a tool does; this task adds a
thin `ServerHandler` that forwards `tools/list` and `tools/call` to it. The SDK is async (tokio) but
the `Application` is not `Send` (and must stay on the thread that built it), so the server runs on a
current-thread tokio runtime on a **worker thread** and reaches the application through a channel to the
**main thread**, which owns the `Application` and executes each tool call:

```
main thread (owns Application)            worker thread (tokio current-thread)
   loop { request = rx.recv() }  <──mpsc──  rmcp ServerHandler::call_tool(name, args)
   ToolSet::call(.., &mut execute)  ──oneshot reply──▶  CallToolResult
```

Rules carried over from the protocol: nothing but MCP messages may ever reach stdout (logging goes to
files, diagnostics to stderr); a tool that fails is a normal result with `isError: true`; an unknown
tool is a protocol error (invalid params); the server exits when stdin closes. An **oversized** line is
answered with a JSON-RPC parse error (-32700): the SDK's own reader drops such a line in silence, and
silence looks like a hang to a client, so this task brings its own bounded transport
(`crates/adapters/mcp/src/transport.rs`) — see Step 4b.

**Files:**
- Create: `crates/adapters/mcp/src/bridge.rs`, `crates/adapters/mcp/src/handler.rs`,
  `crates/adapters/mcp/src/transport.rs`
- Modify: `crates/adapters/mcp/Cargo.toml`, `crates/adapters/mcp/src/lib.rs`, `apps/cli/Cargo.toml`,
  `apps/cli/src/main.rs`, `apps/cli/tests/mcp.rs` (new)

**Interfaces:**
- Consumes: `ToolSet`, `ToolError`, `Executor`, `ToolInfo` (Task 23); `rmcp` and `tokio` (Task 1).
- Produces (`infamous_adapter_mcp`):
  - `ToolRequest { pub name: String, pub arguments: serde_json::Value, pub reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, ToolError>> }`;
    `ToolBridge` (`Clone + Send + Sync`) with `ToolBridge::channel() -> (ToolBridge, std::sync::mpsc::Receiver<ToolRequest>)` and
    `async fn call(&self, name: &str, arguments: serde_json::Value) -> Result<serde_json::Value, ToolError>`
    (`ToolError::Failed("the application is not running")` if the main thread is gone).
  - `serve_requests(tools: &ToolSet, requests: Receiver<ToolRequest>, now: &dyn Fn() -> i64, execute: &mut Executor<'_>)`
    — runs on the main thread until every `ToolBridge` clone is dropped; answers each request through `ToolSet::call`.
  - `DiagnosticsServer::new(tools: Vec<ToolInfo>, bridge: ToolBridge, name: &str, version: &str)` implementing `rmcp`'s
    `ServerHandler`: `get_info` (tools capability, server name and version), `list_tools` (from `tools`, schemas as
    JSON objects), `call_tool` (forwards to the bridge; `ToolError::UnknownTool` → invalid-params error, any other
    `ToolError` → a result with `is_error = true` and the message as text, success → one text content holding the JSON).
  - `run_stdio(tools: Vec<ToolInfo>, bridge: ToolBridge, name: &str, version: &str) -> std::io::Result<()>` — builds the
    current-thread runtime, serves `DiagnosticsServer` over the bounded stdio transport of this crate
    (`LineTransport`), returns when the client disconnects.
  - CLI: `infamous-audio mcp [--status-file <path>]`; default status file
    `<state dir>/infamous-audio/status.json` via `status_file_path(os, home, xdg_state_home)`.

- [x] **Step 0: Read the pinned SDK (no code yet)**

`rmcp` changes quickly (this plan was written against 3.5.x, from its README and docs page, without
compiling anything). The pinned version is **3.6.0**, in `~/.cargo/registry/src/*/rmcp-3.6.0/`. What
Step 0 found (file and line in that source):

| Item | Real signature (rmcp 3.6.0) | Where |
|---|---|---|
| `ServerHandler::get_info` | `fn get_info(&self) -> ServerConfig` (`ServerConfig` is an alias of `InitializeResult`; `ServerInfo` is a deprecated alias) | `src/handler/server.rs:637` |
| `ServerHandler::list_tools` | `fn list_tools(&self, request: Option<PaginatedRequestParams>, context: RequestContext<RoleServer>) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + MaybeSendFuture + '_` | `src/handler/server.rs:585` |
| `ServerHandler::call_tool` | `fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> impl Future<Output = Result<CallToolResponse, ErrorData>> + MaybeSendFuture + '_` | `src/handler/server.rs:556` |
| `Tool` | `#[non_exhaustive]` struct; `Tool::new(name, description, input_schema)`; `input_schema: Arc<JsonObject>` (`JsonObject = serde_json::Map<String, Value>`) | `src/model/tool.rs:22`, `:170` |
| `CallToolResult` | `{ result_type, content: Vec<ContentBlock>, structured_content, is_error: Option<bool>, meta }`; `CallToolResult::success(..)` / `::error(..)` | `src/model.rs:4135`, `:4235` |
| `CallToolResponse` | enum `Complete(CallToolResult) \| InputRequired(..) \| Task(..)`; `From<CallToolResult>` | `src/model/mrtr.rs:105` |
| Content | `rmcp::model::ContentBlock` (not `Content`); `ContentBlock::text(..)`, `block.as_text() -> Option<&TextContent>` | `src/model/content.rs:259`, `:280` |
| `ErrorData` | `ErrorData::invalid_params(message, None)`, `ErrorCode::INVALID_PARAMS` = -32602 | `src/model.rs:653`, `:722` |
| `ServerCapabilities` | `ServerCapabilities::builder().enable_tools().build()` | `src/model/capabilities.rs:223` |
| `ListToolsResult` | `ListToolsResult::with_all_items(Vec<Tool>)` | `src/model.rs:1945` |
| `ServiceExt::serve` | `fn serve(self, transport) -> impl Future<Output = Result<RunningService<RoleServer, Self>, ServerInitializeError>>` | `src/service.rs:324` |
| `RunningService::waiting` | `pub async fn waiting(mut self) -> Result<QuitReason, tokio::task::JoinError>` | `src/service.rs:1085` |
| stdio transport | `rmcp::transport::stdio() -> (tokio::io::Stdin, tokio::io::Stdout)`; the tuple becomes an `AsyncRwTransport` | `src/transport/io.rs:16`, `src/transport/async_rw.rs:26` |

`rmcp` can be used without its macro crates (`macros` stays off) and its licence is Apache-2.0, so the
fallback (a hand-written JSON-RPC loop) is **not** needed. The trait's methods are RPITIT
(`-> impl Future + MaybeSendFuture`); the implementation below writes them as `async fn`, which the
compiler accepts because the futures are `Send`.

- [x] **Step 1: Write the failing bridge tests**

`src/bridge.rs`, tests only (add `mod bridge; mod handler;` and the re-exports to `lib.rs`; add `rmcp`
and `tokio` from the workspace to `Cargo.toml`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Command, Event, LogQueryResult};
    use serde_json::json;

    const NOW: i64 = 1_760_000_000_000;

    fn tools() -> (ToolSet, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (ToolSet::new(dir.path().join("status.json")), dir)
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    /// Runs `serve_requests` on this thread while `client` runs on another, like the real CLI.
    fn with_main_loop<T: Send + 'static>(
        client: impl FnOnce(ToolBridge) -> T + Send + 'static,
        executed: &mut Vec<Command>,
    ) -> T {
        let (set, _dir) = tools();
        let (bridge, requests) = ToolBridge::channel();
        let handle = std::thread::spawn(move || client(bridge));
        serve_requests(
            &set,
            requests,
            &|| NOW,
            &mut |c| {
                executed.push(c);
                Ok(vec![Event::LogsQueried(LogQueryResult::default())])
            },
        );
        handle.join().unwrap()
    }

    #[test]
    fn a_tool_call_runs_on_the_main_thread_and_the_answer_comes_back() {
        let mut executed = Vec::new();
        let answer = with_main_loop(
            |bridge| block_on(bridge.call("logs_query", json!({"limit": 3}))),
            &mut executed,
        );
        assert_eq!(answer.unwrap()["truncated"], false);
        assert!(matches!(executed.as_slice(), [Command::QueryLogs(q)] if q.limit == 3));
    }

    #[test]
    fn errors_travel_back_unchanged() {
        let mut executed = Vec::new();
        let (unknown, invalid) = with_main_loop(
            |bridge| {
                (
                    block_on(bridge.call("play", json!({}))),
                    block_on(bridge.call("logs_query", json!({"limit": 0}))),
                )
            },
            &mut executed,
        );
        assert_eq!(unknown, Err(ToolError::UnknownTool("play".into())));
        assert!(matches!(invalid, Err(ToolError::InvalidArguments(_))));
        assert!(executed.is_empty(), "neither call may run a command");
    }

    #[test]
    fn many_calls_in_a_row_are_all_answered() {
        let mut executed = Vec::new();
        let count = with_main_loop(
            |bridge| {
                (0..50)
                    .filter(|_| block_on(bridge.call("logs_query", json!({}))).is_ok())
                    .count()
            },
            &mut executed,
        );
        assert_eq!(count, 50);
        assert_eq!(executed.len(), 50);
    }

    #[test]
    fn a_call_after_the_main_loop_is_gone_fails_instead_of_hanging() {
        let (bridge, requests) = ToolBridge::channel();
        drop(requests);
        let result = block_on(bridge.call("app_status", json!({})));
        assert!(matches!(result, Err(ToolError::Failed(m)) if m.contains("not running")));
    }

    #[test]
    fn the_loop_ends_when_every_bridge_is_dropped() {
        let (set, _d) = tools();
        let (bridge, requests) = ToolBridge::channel();
        drop(bridge);
        serve_requests(&set, requests, &|| NOW, &mut |_| Ok(vec![])); // returns at once
    }
}
```

- [x] **Step 2: Run to verify they fail** — `cargo test -p infamous-adapter-mcp bridge` (FAIL: compile).

- [x] **Step 3: Implement the bridge**

`bridge.rs` (above the tests):

```rust
//! Carries tool calls from the SDK's async worker thread to the thread that owns the application.

use std::sync::mpsc::{self, Receiver, Sender};

use serde_json::Value;
use tokio::sync::oneshot;

use crate::tools::{Executor, ToolError, ToolSet};

/// One tool call on its way to the main thread.
pub struct ToolRequest {
    /// Tool name.
    pub name: String,
    /// Arguments as sent by the client.
    pub arguments: Value,
    /// Where the answer goes.
    pub reply: oneshot::Sender<Result<Value, ToolError>>,
}

/// The worker side: cheap to clone, usable from async code.
#[derive(Clone)]
pub struct ToolBridge {
    requests: Sender<ToolRequest>,
}

impl ToolBridge {
    /// A bridge and the receiver the main thread serves.
    pub fn channel() -> (Self, Receiver<ToolRequest>) {
        let (requests, receiver) = mpsc::channel();
        (Self { requests }, receiver)
    }

    /// Asks the main thread to run a tool and waits (asynchronously) for the answer.
    pub async fn call(&self, name: &str, arguments: Value) -> Result<Value, ToolError> {
        let gone = || ToolError::Failed("the application is not running".into());
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(ToolRequest {
                name: name.to_owned(),
                arguments,
                reply,
            })
            .map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }
}

/// Answers requests on the calling (main) thread until every [`ToolBridge`] is dropped.
pub fn serve_requests(
    tools: &ToolSet,
    requests: Receiver<ToolRequest>,
    now: &dyn Fn() -> i64,
    execute: &mut Executor<'_>,
) {
    while let Ok(request) = requests.recv() {
        let result = tools.call(&request.name, &request.arguments, now(), execute);
        // the client may have gone away while the tool ran; nobody to tell
        let _ = request.reply.send(result);
    }
}
```

Run: `cargo test -p infamous-adapter-mcp bridge` — Expected: 5 passed.

- [x] **Step 4: The handler — failing tests for the conversions, then the SDK glue**

`src/handler.rs`, tests first (written against the type names Step 0 recorded; the assertions hold
whatever the SDK calls its types):

```rust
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

    #[test]
    fn the_tool_catalogue_keeps_names_descriptions_and_schemas() {
        let dir = tempfile::tempdir().unwrap();
        let listed = tool_list(&crate::ToolSet::new(dir.path().join("s.json")).list());
        assert_eq!(listed.len(), 5);
        assert_eq!(&*listed[0].name, "logs_query");
        assert!(listed[0].input_schema.get("properties").is_some());
    }
}
```

Implement `tool_result(Result<Value, ToolError>) -> CallToolResult`, `text_of(&CallToolResult) -> String`,
`protocol_error(&ToolError) -> Option<ErrorData>` (invalid params for `UnknownTool` only),
`tool_list(&[ToolInfo]) -> Vec<Tool>`, `DiagnosticsServer` with the three `ServerHandler` methods
(`call_tool` awaits `self.bridge.call(name, arguments)`), and:

```rust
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
    runtime.block_on(async move {
        // The replies go through one queue that one task empties: they can never
        // interleave, and a queued line is written even when the SDK drops the
        // transport's read future.
        let (lines, queue) = tokio::sync::mpsc::unbounded_channel();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let writer = tokio::spawn(write_lines(tokio::io::stdout(), queue, stopped));
        // The transport is ours, not the SDK's: it answers an oversized line with a
        // parse error instead of dropping it in silence.
        let transport = LineTransport::new(tokio::io::stdin(), lines);
        let running = server
            .serve(transport)
            .await
            .map_err(std::io::Error::other)?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(std::io::Error::other)?;
        // Everything that is queued is written before the process leaves.
        let _ = stop.send(());
        let _ = writer.await;
        Ok(())
    })
}
```

(adapt method and type names to Step 0). Run `cargo test -p infamous-adapter-mcp` — Expected: all pass.

- [x] **Step 4b: The bounded transport — an oversized line gets an answer**

The SDK's stdio transport reads through `AsyncRwTransport`, whose line reader is bounded at
`DEFAULT_MAX_LINE_LENGTH = 16 MiB` (`rmcp-3.6.0/src/transport/async_rw.rs:56`): a longer line is
**dropped**, the connection stays open and the next line is served. The shared review focus 10 wants
every bad input to *get an answer* ("unknown tools, malformed arguments, oversized lines and a missing
`status.json` give a JSON-RPC error or a 'not running' result"), and silence looks like a hang to a
client. So the SDK's transport is replaced by one of ours (`crates/adapters/mcp/src/transport.rs`):

- the line is framed by hand, with the same 16 MiB limit;
- a line over the limit is **dropped and answered** with a JSON-RPC parse error (-32700) that carries
  no id (the request could not be read, so there is no id to answer — JSON-RPC 2.0 and MCP 2026-07-28
  §Error Responses);
- the connection stays open: the next line is read and answered as usual;
- a line that is not JSON is ignored (the SDK's behaviour, and the other MCP SDKs' too), a line that is
  JSON but not a message gets the SDK's "invalid request" (-32600).

The replies go through **one queue that one task empties** (`write_lines`), for two reasons: two
replies can never interleave on the wire, and queuing a line is synchronous — the SDK drops the
transport's read future whenever another event comes in (`tokio::select!` in the SDK's service loop),
and a queued line is never lost that way. (This is not theoretical: the first version wrote the parse
error from the read future and lost it exactly when another reply was on its way.)

The transport is generic over its reader, so it is tested over in-memory pipes:
`an_oversized_line_is_answered_with_a_parse_error_and_the_next_line_is_read`,
`the_tail_of_an_oversized_line_is_dropped`, `a_line_that_is_not_json_is_ignored`,
`a_line_that_is_not_a_message_is_answered_with_an_invalid_request`,
`a_notification_of_another_protocol_is_not_answered`, `the_end_of_the_stream_ends_the_transport`,
`a_message_is_written_as_one_line`, `a_line_is_read_and_parsed`,
`a_line_with_a_carriage_return_and_a_byte_order_mark_is_read`,
`the_error_of_an_oversized_line_names_the_limit`.

One difference to the SDK's transport: a notification of another protocol (an LSP-style client, say)
is handed to the service instead of being dropped on the way. The default handler ignores it, so the
client sees the same thing.

- [x] **Step 5: The CLI subcommand — failing end-to-end tests first**

`apps/cli/tests/mcp.rs`:

```rust
//! The `infamous-audio mcp` subcommand over real pipes.

// The helpers below are not `#[test]` functions, so `clippy.toml` does not exempt their
// `unwrap`, `expect` and `panic`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

fn start(dir: &std::path::Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.join("logs"))
        .arg("mcp")
        .arg("--status-file")
        .arg(dir.join("status.json"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Sends `lines` (raw text), closes stdin and returns every stdout line parsed as JSON.
fn exchange(child: &mut Child, lines: &[String]) -> Vec<Value> {
    let mut stdin = child.stdin.take().unwrap();
    for line in lines {
        writeln!(stdin, "{line}").unwrap();
    }
    drop(stdin);
    let out = BufReader::new(child.stdout.take().unwrap());
    let replies = out
        .lines()
        .map(|l| serde_json::from_str(&l.unwrap()).expect("stdout carries only JSON-RPC"))
        .collect();
    assert!(
        child.wait().unwrap().success(),
        "the server exits cleanly at the end of input"
    );
    replies
}

fn handshake() -> Vec<String> {
    vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}).to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
    ]
}

fn call(id: u64, name: &str, arguments: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}).to_string()
}

fn by_id(replies: &[Value], id: u64) -> &Value {
    replies
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("no reply for {id}: {replies:?}"))
}

#[test]
fn the_server_lists_five_tools_and_answers_calls() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = start(dir.path());
    let mut lines = handshake();
    lines.push(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string());
    lines.push(call(3, "app_status", json!({})));
    lines.push(call(4, "logs_query", json!({"limit": 3})));
    lines.push(call(5, "plugins_list", json!({})));
    let replies = exchange(&mut child, &lines);
    assert_eq!(by_id(&replies, 1)["result"]["serverInfo"]["name"], "infamous-audio");
    assert_eq!(by_id(&replies, 2)["result"]["tools"].as_array().unwrap().len(), 5);
    let status: Value = serde_json::from_str(
        by_id(&replies, 3)["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(status["running"], false, "no app wrote a status file");
    assert_eq!(by_id(&replies, 4)["result"]["isError"], false);
    assert_eq!(by_id(&replies, 5)["result"]["isError"], false);
}

#[test]
fn unknown_methods_garbage_and_non_requests_get_the_standard_errors() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = start(dir.path());
    let mut lines = handshake();
    // An unknown method is a protocol error.
    lines.push(json!({"jsonrpc": "2.0", "id": 2, "method": "no/such/method"}).to_string());
    // An unknown tool is a protocol error too.
    lines.push(call(3, "play", json!({})));
    // Bad arguments are a normal result that carries the message.
    lines.push(call(4, "logs_query", json!({"limit": 0})));
    // A line that is not JSON at all is ignored.
    lines.push("{ this is not json".to_owned());
    // A JSON-RPC response is not a request: it is ignored, too.
    lines.push(json!({"jsonrpc": "2.0", "id": 5, "result": {}}).to_string());
    lines.push(call(6, "app_status", json!({})));
    let replies = exchange(&mut child, &lines);
    assert_eq!(
        by_id(&replies, 2)["error"]["code"],
        -32601,
        "an unknown method is method not found"
    );
    assert!(
        by_id(&replies, 3).get("error").is_some(),
        "an unknown tool is a protocol error"
    );
    assert_eq!(by_id(&replies, 4)["result"]["isError"], true);
    assert_eq!(
        by_id(&replies, 6)["result"]["isError"],
        false,
        "the garbage line and the non-request did not stop the server"
    );
    assert!(
        !replies.iter().any(|reply| reply["id"] == 5),
        "a response is not a request: it is ignored, not answered"
    );
}

#[test]
fn an_oversized_line_is_refused_and_the_next_line_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = start(dir.path());
    let mut lines = handshake();
    // A line under the server's 16 MiB cap is held and answered.
    lines.push(format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"{}\"}}",
        "x".repeat(2 * 1024 * 1024)
    ));
    // A line over the cap is refused: the server answers with a parse error and
    // keeps the connection.
    lines.push(format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"{}\"}}",
        "x".repeat(17 * 1024 * 1024)
    ));
    lines.push(call(10, "app_status", json!({})));
    let replies = exchange(&mut child, &lines);
    assert_eq!(
        by_id(&replies, 8)["error"]["code"],
        -32601,
        "the long line under the cap was answered"
    );
    assert!(
        replies
            .iter()
            .any(|reply| reply["error"]["code"] == -32700),
        "the oversized line is answered with a parse error: {replies:?}"
    );
    assert_eq!(
        by_id(&replies, 10)["result"]["isError"],
        false,
        "the next line still works"
    );
}

/// The server may be given its status file, so a missing home directory (a service, a
/// container) must not stop it: the plugin catalogue is then empty, the other tools work.
#[test]
fn the_server_does_not_need_a_home_directory_when_the_status_file_is_given() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.path().join("logs"))
        .arg("mcp")
        .arg("--status-file")
        .arg(dir.path().join("status.json"))
        .env_remove("HOME")
        .env_remove("XDG_STATE_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = handshake();
    lines.push(call(2, "app_status", json!({})));
    lines.push(call(3, "plugins_list", json!({})));
    let replies = exchange(&mut child, &lines);
    assert_eq!(by_id(&replies, 2)["result"]["isError"], false);
    assert_eq!(
        by_id(&replies, 3)["result"]["isError"], false,
        "the empty catalogue lists nothing, but it does not fail"
    );
}

/// The server opens the plugin catalogue read-only, like `plugin list`: it must never
/// touch the crash ledger of a running application, and it must not need a writable
/// home directory.
#[test]
fn the_server_leaves_the_plugin_crash_ledger_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let config = dir.path().join("config");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    // The app is running: a third-party plugin is active right now, recorded in the ledger.
    let state_file = config.join("infamous-audio/plugins-state.json");
    std::fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    let ledger = br#"{"active": ["com.example.running"], "enabled": ["com.example.running"]}"#;
    std::fs::write(&state_file, ledger).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.path().join("logs"))
        .arg("mcp")
        .arg("--status-file")
        .arg(dir.path().join("status.json"))
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = handshake();
    lines.push(call(2, "plugins_list", json!({})));
    let replies = exchange(&mut child, &lines);
    assert_eq!(by_id(&replies, 2)["result"]["isError"], false);
    assert_eq!(
        std::fs::read(&state_file).unwrap(),
        ledger,
        "the plugin crash ledger was rewritten by the MCP server"
    );
    assert!(
        std::fs::read_dir(&home).unwrap().next().is_none(),
        "the server wrote to the home directory"
    );
}
```

Run `cargo test -p infamous-cli --test mcp` (FAIL: no `mcp` subcommand).

**What the server does with a bad line — the finding Step 5 asked for.** rmcp 3.6's stdio transport
reads through `AsyncRwTransport`, whose line reader is **bounded**:
`DEFAULT_MAX_LINE_LENGTH = 16 MiB` (`src/transport/async_rw.rs:56`). Measured on the built server:

| Input | What the server does |
|---|---|
| A line that is not JSON (`{ this is not json`) | **ignored**, no reply, the connection stays open (the SDK drops unparsable input, as the other MCP SDKs do) |
| A 2 MiB line | held (under the 16 MiB cap), answered with `-32601 method not found` for the unknown method; the next line is served |
| A 17 MiB line | **refused**: the server's bounded reader drops it and answers `-32700 parse error` (the SDK drops it in silence — see Step 4b) |
| Well-formed JSON that is not a request (a bare response) | ignored, no reply |
| An unknown method | `-32601 method not found` |
| An unknown tool | `-32602 invalid params` (`unknown tool "play"`) |
| Bad tool arguments | a normal result with `"isError": true` and the message as text |

So the SDK already holds the line; what it does **not** do is answer it, which is why this task brings
its own bounded transport (Step 4b). All the tests stay.

`apps/cli/Cargo.toml`: `infamous-adapter-mcp.workspace = true`. In `main.rs` add `TopLevel::Mcp(McpArgs)`
(`--status-file`), `status_file_path` with unit tests (Linux with/without `XDG_STATE_HOME`, relative value
ignored, macOS `~/Library/Application Support/infamous-audio/status.json`) and the arm in `run`, after
`app` exists:

```rust
/// Serves the diagnostics MCP server over stdio until the client disconnects.
///
/// The protocol runs on a worker thread with its own current-thread runtime, because the
/// SDK is async and the application is not `Send`: the worker only speaks the protocol and
/// every tool call travels to this thread, which owns the application and runs it.
fn serve_mcp(app: &mut Application, args: McpArgs) -> anyhow::Result<()> {
    let status = match args.status_file {
        Some(path) => path,
        None => {
            let home = std::env::var("HOME").context("HOME is not set")?;
            status_file_path(
                std::env::consts::OS,
                &home,
                std::env::var("XDG_STATE_HOME").ok().as_deref(),
            )?
        }
    };
    let tools = infamous_adapter_mcp::ToolSet::new(status);
    let listed = tools.list();
    let (bridge, requests) = infamous_adapter_mcp::ToolBridge::channel();
    let worker = std::thread::Builder::new()
        .name("mcp-stdio".into())
        .spawn(move || {
            infamous_adapter_mcp::run_stdio(
                listed,
                bridge,
                "infamous-audio",
                env!("CARGO_PKG_VERSION"),
            )
        })
        .context("cannot start the MCP worker thread")?;
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    };
    // The main thread owns the application and answers the tool calls until the client
    // leaves; nothing in this arm may write to stdout but the protocol itself.
    infamous_adapter_mcp::serve_requests(&tools, requests, &now, &mut |command| {
        app.execute(command)
    });
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("the MCP worker panicked"))?
        .context("the MCP connection failed")?;
    Ok(())
}
```

`run_stdio` drops its `ToolBridge` clones when the client disconnects, which ends `serve_requests`,
which lets `join` return. The `mcp` subcommand opens the plugin catalog like `plugin list`
(`FolderCatalog::open_read_only_scanning`): it lists plugins with their real status but never touches the
crash ledger of a running app. Nothing in the arm may print to stdout.

**stdout is protected by the lint, not by review.** The crate-level
`#![allow(clippy::print_stdout)]` is gone: the subcommands that print their results (`logs query`,
`logs settings`, `plugin …`) carry `#[allow(clippy::print_stdout)]` on their own function, and the
`mcp` path carries nothing — so a `println!` in it fails the build
(`error: use of `println!` … clippy::print_stdout`).

**A missing home directory does not stop the server.** `catalog_config` gives the `mcp` arm the
plugin folders of the platform when there are any, and *empty* folders when there are not (no home
directory, or an unknown platform). The catalogue then lists nothing — the other four tools still
work — and the server says so on stderr:

```rust
        // The MCP server may be given its status file explicitly, so a missing home
        // directory must not stop it: without one there are no plugin folders to look
        // in, and the catalog lists nothing. The other tools still work.
        TopLevel::Mcp(_) => match plugin_dirs() {
            Ok(dirs) => dirs,
            Err(reason) => {
                eprintln!("note: no plugin catalogue ({reason}); the plugin tools list nothing");
                empty_plugin_dirs()
            }
        },
```

- [x] **Step 6: Run to verify it passes**

Run: `cargo test -p infamous-cli` and `cargo test -p infamous-adapter-mcp` — Expected: all pass. By hand
once: `echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}' | cargo run -q -p infamous-cli -- --log-dir /tmp/l mcp`
prints a JSON line with `serverInfo`. With a real MCP client at hand register it
(`claude mcp add infamous-audio -- target/debug/infamous-audio mcp`) and ask for `app_status`.

- [x] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates/adapters/mcp apps/cli Cargo.lock
git commit -m "feat(mcp): rmcp stdio server forwarding to the read-only tools, and the infamous-audio mcp subcommand"
```

## Deviations from the plan (this task)

1. **rmcp is 3.6.0, not 3.5.x**, and the `ServerHandler` trait moved on (Step 0's table above):
   `get_info` returns `ServerConfig` (not `ServerInfo`); `list_tools` and `call_tool` take a
   `RequestContext<RoleServer>` and return `ListToolsResult` / `CallToolResponse` (the result is
   wrapped in `CallToolResponse::Complete`); the content type is `ContentBlock` (not `Content`); `Tool`
   is `#[non_exhaustive]` and is built with `Tool::new`, its `input_schema` being an
   `Arc<serde_json::Map<String, Value>>`, so a schema that is not an object becomes an empty one.
2. **The trait's methods are RPITIT** (`-> impl Future + MaybeSendFuture`), not `async fn` in the
   trait. The implementation writes them as `async fn`; the futures are `Send`, as the bound requires.
3. **The conversion helpers are public** (`tool_result`, `text_of`, `protocol_error`, `tool_list`) and
   re-exported from `lib.rs`: `text_of` is used by the tests only, and rustc reports an unreachable
   public item as dead code; the other three are used by the handler as well. The plan did not say
   whether they are public.
4. **`listed[0].name.as_ref()`** (the plan's assertion) is ambiguous in rmcp 3.6 — `Cow<str>` has
   several `AsRef` impls (`str`, `Path`, `OsStr`) — so the test reads `&*listed[0].name`.
5. **The CLI arm is a function**, `serve_mcp(app, args)`, called from `run`, instead of an inline arm:
   the arm in `run` would have to borrow `app` mutably for the whole call.
6. **`status_file_path` returns `anyhow::Result<PathBuf>`** and refuses an unknown platform (the plan
   only described Linux and macOS).
7. **The `mcp` subcommand does not need a home directory**: `catalog_config` gives it the plugin
   directories of the platform when there are any and empty ones when there are not, and the catalogue
   is opened read-only and scanning, so the server lists the real plugins without touching the crash
   ledger of a running app (proved by `the_server_leaves_the_plugin_crash_ledger_untouched`).
8. **`apps/cli/tests/mcp.rs` needs `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`**:
   the workspace denies `unwrap`, `expect` and `panic`, and `clippy.toml` exempts only `#[test]`
   functions, not the helpers of a `tests/*.rs` file.
9. **Task 23's tool layer changed after the plan was written** (unknown arguments are rejected, the
   layer is strictly read-only, the result shape is the same whether the app runs or not). The server
   only forwards to it; no tool is re-implemented here.
10. **The two end-to-end tests carry the names the shared constraints' review focus uses**
    (`unknown_methods_garbage_and_non_requests_get_the_standard_errors` and
    `an_oversized_line_is_refused_and_the_next_line_still_works`) instead of the ones this file
    sketched, because a reviewer looks for those names. The second test sends **both** a 2 MiB line
    (under the cap: held and answered) and a 17 MiB line (over the cap: refused), so the
    "refused" in the name is true.
11. **The transport is ours, not the SDK's** (Step 4b): rmcp's `Transport` trait is public, so
    `crates/adapters/mcp/src/transport.rs` implements it and answers an oversized line with a parse
    error instead of dropping it in silence. The crate gains tokio's `io-util` feature (the transport
    reads and writes byte streams); the tool layer stays SDK-free.
12. **The crate-level `#![allow(clippy::print_stdout)]` in `apps/cli/src/main.rs` is gone**: the
    subcommands that print carry the allowance themselves, so the `mcp` path is guarded by the lint
    again.
