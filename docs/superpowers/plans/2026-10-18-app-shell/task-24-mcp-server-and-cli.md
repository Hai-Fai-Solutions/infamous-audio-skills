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
tool is a protocol error (invalid params); the server exits when stdin closes. How oversized or garbage
lines are handled is now the SDK's behaviour — Step 5 **tests** it and, if the SDK does not hold the
line, wraps stdin in a bounded reader.

**Files:**
- Create: `crates/adapters/mcp/src/bridge.rs`, `crates/adapters/mcp/src/handler.rs`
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
    current-thread runtime, serves `DiagnosticsServer` over `rmcp`'s stdio transport, returns when the client disconnects.
  - CLI: `infamous-audio mcp [--status-file <path>]`; default status file
    `<state dir>/infamous-audio/status.json` via `status_file_path(os, home, xdg_state_home)`.

- [ ] **Step 0: Read the pinned SDK (no code yet)**

`rmcp` changes quickly (this plan was written against 3.5.x, from its README and docs page, without
compiling anything). Before writing code open the pinned version's source in
`~/.cargo/registry/src/*/rmcp-<version>/` and record in `api-inventory.md`, with file and line: the
`ServerHandler` trait (exact signatures of `get_info`, `list_tools`, `call_tool` and what they return),
the types `Tool`, `CallToolResult`, `Content`, `ErrorData`, `ServerInfo`/`ServerCapabilities` and their
builders, `ServiceExt::serve`, `transport::stdio` and `RunningService::waiting`. The shapes below
(`DiagnosticsServer` forwards to `ToolSet`) are fixed by this plan; the SDK type names inside them are
what Step 0 confirms. If `rmcp` cannot be used without its macro crates, or its licence turned out
unacceptable in Task 1, **STOP**: the fallback is a hand-written newline-delimited JSON-RPC loop over the
same `ToolBridge` (`initialize`, `ping`, `tools/list`, `tools/call`, notifications ignored); say so and ask.

- [ ] **Step 1: Write the failing bridge tests**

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
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    /// Runs `serve_requests` on this thread while `client` runs on another, like the real CLI.
    fn with_main_loop<T: Send + 'static>(
        client: impl FnOnce(ToolBridge) -> T + Send + 'static,
        executed: &mut Vec<Command>,
    ) -> T {
        let (set, _dir) = tools();
        let (bridge, requests) = ToolBridge::channel();
        let handle = std::thread::spawn(move || client(bridge));
        serve_requests(&set, requests, &|| NOW, &mut |c| {
            executed.push(c);
            Ok(vec![Event::LogsQueried(LogQueryResult::default())])
        });
        handle.join().unwrap()
    }

    #[test]
    fn a_tool_call_runs_on_the_main_thread_and_the_answer_comes_back() {
        let mut executed = Vec::new();
        let answer = with_main_loop(|bridge| block_on(bridge.call("logs_query", json!({"limit": 3}))), &mut executed);
        assert_eq!(answer.unwrap()["truncated"], false);
        assert!(matches!(executed.as_slice(), [Command::QueryLogs(q)] if q.limit == 3));
    }

    #[test]
    fn errors_travel_back_unchanged() {
        let mut executed = Vec::new();
        let (unknown, invalid) = with_main_loop(
            |bridge| (block_on(bridge.call("play", json!({}))), block_on(bridge.call("logs_query", json!({"limit": 0})))),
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
            |bridge| (0..50).filter(|_| block_on(bridge.call("logs_query", json!({}))).is_ok()).count(),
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

- [ ] **Step 2: Run to verify they fail** — `cargo test -p infamous-adapter-mcp bridge` (FAIL: compile).

- [ ] **Step 3: Implement the bridge**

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
        self.requests.send(ToolRequest { name: name.to_owned(), arguments, reply }).map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }
}

/// Answers requests on the calling (main) thread until every [`ToolBridge`] is dropped.
pub fn serve_requests(tools: &ToolSet, requests: Receiver<ToolRequest>, now: &dyn Fn() -> i64, execute: &mut Executor<'_>) {
    while let Ok(request) = requests.recv() {
        let result = tools.call(&request.name, &request.arguments, now(), execute);
        // the client may have gone away while the tool ran; nobody to tell
        let _ = request.reply.send(result);
    }
}
```

Run: `cargo test -p infamous-adapter-mcp bridge` — Expected: 5 passed.

- [ ] **Step 4: The handler — failing tests for the conversions, then the SDK glue**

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
        let result = tool_result(Err(ToolError::InvalidArguments("limit must be at least 1".into())));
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
        assert_eq!(listed[0].name.as_ref(), "logs_query");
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
pub fn run_stdio(tools: Vec<ToolInfo>, bridge: ToolBridge, name: &str, version: &str) -> std::io::Result<()> {
    let server = DiagnosticsServer::new(tools, bridge, name, version);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async move {
        let running = server.serve(rmcp::transport::stdio()).await.map_err(std::io::Error::other)?;
        running.waiting().await.map(|_| ()).map_err(std::io::Error::other)
    })
}
```

(adapt method and type names to Step 0). Run `cargo test -p infamous-adapter-mcp` — Expected: all pass.

- [ ] **Step 5: The CLI subcommand — failing end-to-end tests first**

`apps/cli/tests/mcp.rs`:

```rust
//! The `infamous-audio mcp` subcommand over real pipes.

#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

fn start(dir: &std::path::Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir").arg(dir.join("logs"))
        .arg("mcp").arg("--status-file").arg(dir.join("status.json"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().unwrap()
}

/// Sends `lines` (raw text), closes stdin and returns every stdout line parsed as JSON.
fn exchange(child: &mut Child, lines: &[String]) -> Vec<Value> {
    let mut stdin = child.stdin.take().unwrap();
    for line in lines {
        writeln!(stdin, "{line}").unwrap();
    }
    drop(stdin);
    let out = BufReader::new(child.stdout.take().unwrap());
    let replies = out.lines().map(|l| serde_json::from_str(&l.unwrap()).expect("stdout carries only JSON-RPC")).collect();
    assert!(child.wait().unwrap().success(), "the server exits cleanly at the end of input");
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
    replies.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("no reply for {id}: {replies:?}"))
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
    let status: Value = serde_json::from_str(by_id(&replies, 3)["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(status["running"], false, "no app wrote a status file");
    assert_eq!(by_id(&replies, 4)["result"]["isError"], false);
    assert_eq!(by_id(&replies, 5)["result"]["isError"], false);
}

#[test]
fn bad_calls_are_errors_and_the_server_keeps_serving() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = start(dir.path());
    let mut lines = handshake();
    lines.push(call(2, "play", json!({})));
    lines.push(call(3, "logs_query", json!({"limit": 0})));
    lines.push("{ this is not json".to_owned());
    lines.push(call(4, "app_status", json!({})));
    let replies = exchange(&mut child, &lines);
    assert!(by_id(&replies, 2).get("error").is_some(), "an unknown tool is a protocol error");
    assert_eq!(by_id(&replies, 3)["result"]["isError"], true);
    assert_eq!(by_id(&replies, 4)["result"]["isError"], false, "the garbage line did not stop the server");
}

#[test]
fn a_very_long_line_does_not_stop_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = start(dir.path());
    let mut lines = handshake();
    lines.push(format!("{{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"{}\"}}", "x".repeat(2 * 1024 * 1024)));
    lines.push(call(4, "app_status", json!({})));
    let replies = exchange(&mut child, &lines);
    assert_eq!(by_id(&replies, 4)["result"]["isError"], false);
}
```

Run `cargo test -p infamous-cli --test mcp` (FAIL: no `mcp` subcommand). Note: how the SDK reacts to a
non-JSON line (ignore, error reply, or end the session) is its behaviour; if the second test shows it
ends the session, that is a **finding to record**, and the fix is a bounded, line-validating reader in
front of the SDK's transport — keep both tests. Likewise for the 2 MiB line.

`apps/cli/Cargo.toml`: `infamous-adapter-mcp.workspace = true`. In `main.rs` add `TopLevel::Mcp(McpArgs)`
(`--status-file`), `status_file_path` with unit tests (Linux with/without `XDG_STATE_HOME`, relative value
ignored, macOS `~/Library/Application Support/infamous-audio/status.json`) and the arm in `run`, after
`app` exists:

```rust
        TopLevel::Mcp(args) => {
            let status = match args.status_file {
                Some(path) => path,
                None => {
                    let home = std::env::var("HOME").context("HOME is not set")?;
                    status_file_path(std::env::consts::OS, &home, std::env::var("XDG_STATE_HOME").ok().as_deref())
                }
            };
            let tools = infamous_adapter_mcp::ToolSet::new(status);
            let (bridge, requests) = infamous_adapter_mcp::ToolBridge::channel();
            let listed = tools.list();
            let worker = std::thread::Builder::new()
                .name("mcp-stdio".into())
                .spawn(move || infamous_adapter_mcp::run_stdio(listed, bridge, "infamous-audio", env!("CARGO_PKG_VERSION")))
                .context("cannot start the MCP worker thread")?;
            let now = || {
                SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            };
            // the main thread owns the Application and answers tool calls until the client leaves
            infamous_adapter_mcp::serve_requests(&tools, requests, &now, &mut |command| app.execute(command));
            worker.join().map_err(|_| anyhow::anyhow!("the MCP worker panicked"))?.context("the MCP connection failed")?;
            Ok(())
        }
```

`run_stdio` drops its `ToolBridge` clones when the client disconnects, which ends `serve_requests`,
which lets `join` return. The `mcp` subcommand opens the plugin catalog like `plugin list`
(`FolderCatalog::open_read_only_scanning`): it lists plugins with their real status but never touches the
crash ledger of a running app. Nothing in the arm may print to stdout.

- [ ] **Step 6: Run to verify it passes**

Run: `cargo test -p infamous-cli` and `cargo test -p infamous-adapter-mcp` — Expected: all pass. By hand
once: `echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}' | cargo run -q -p infamous-cli -- --log-dir /tmp/l mcp`
prints a JSON line with `serverInfo`. With a real MCP client at hand register it
(`claude mcp add infamous-audio -- target/debug/infamous-audio mcp`) and ask for `app_status`.

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates/adapters/mcp apps/cli Cargo.lock
git commit -m "feat(mcp): rmcp stdio server forwarding to the read-only tools, and the infamous-audio mcp subcommand"
```
