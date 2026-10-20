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
    assert_eq!(
        by_id(&replies, 1)["result"]["serverInfo"]["name"],
        "infamous-audio"
    );
    assert_eq!(
        by_id(&replies, 2)["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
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
    // A line under the SDK's 16 MiB cap is held and answered.
    lines.push(format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"{}\"}}",
        "x".repeat(2 * 1024 * 1024)
    ));
    // A line over the cap is refused: the SDK drops it and keeps the connection.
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
        !replies.iter().any(|reply| reply["id"] == 9),
        "the oversized line was refused, not answered"
    );
    assert_eq!(
        by_id(&replies, 10)["result"]["isError"],
        false,
        "the next line still works"
    );
}
