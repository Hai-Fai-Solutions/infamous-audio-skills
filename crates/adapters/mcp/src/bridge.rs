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
        serve_requests(&set, requests, &|| NOW, &mut |c| {
            executed.push(c);
            Ok(vec![Event::LogsQueried(LogQueryResult::default())])
        });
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
