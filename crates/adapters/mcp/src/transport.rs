//! The stdio transport of the diagnostics server.
//!
//! It is the MCP line protocol over two byte streams, with one difference to the SDK's
//! own stdio transport: a line that is longer than [`MAX_LINE_LENGTH`] is **answered**
//! with a JSON-RPC parse error instead of being dropped in silence. The SDK's reader
//! throws such a line away, so a client that sends one waits for an answer that never
//! comes; here the client learns that its line was too long and the connection stays
//! open.
//!
//! The replies go through one queue that one task empties, so two replies can never
//! interleave on the wire. Queuing a line is synchronous: the SDK drops the transport's
//! read future whenever another event comes in, and a queued line is never lost that
//! way.

use rmcp::RoleServer;
use rmcp::model::ErrorData;
use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::Transport;
use serde_json::error::Category;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// The longest line the server reads, in bytes.
///
/// The SDK's own stdio transport uses the same limit.
pub const MAX_LINE_LENGTH: usize = 16 * 1024 * 1024;

/// The transport of the diagnostics server.
pub struct LineTransport<R> {
    reader: BufReader<R>,
    /// The bytes of the current line that were read but not framed yet.
    buffer: Vec<u8>,
    /// Where the search for the next newline continues.
    scan_from: usize,
    /// The lines to write. One task empties the queue, so the output stays in order.
    lines: mpsc::UnboundedSender<Vec<u8>>,
    /// The longest line that is accepted.
    max_line_length: usize,
    /// True while the tail of an oversized line is being thrown away.
    discarding: bool,
}

/// What the reader found.
enum Line {
    /// A complete line, without its newline.
    Complete(Vec<u8>),
    /// The line was longer than the limit and has been dropped.
    Oversized,
    /// The stream ended.
    Eof,
}

/// What a line turned out to be.
enum Parsed {
    /// A message for the service.
    Message(Box<RxJsonRpcMessage<RoleServer>>),
    /// Nothing to say: the line is not a message of this protocol. The SDK ignores
    /// those too (a notification of another protocol, say).
    Ignore,
    /// The line is JSON but not a message: the client gets an "invalid request" error.
    Invalid,
    /// The line is JSON that cannot be read: the client gets a "parse error".
    Broken,
}

/// Writes the queued lines to the output, one line at a time.
///
/// The task ends when the queue is closed and empty, or when it is told to stop; then
/// it writes what is left, so the last line is written before the process leaves.
///
/// A broken output is an error: the client closed its read end of the pipe, so the
/// line that could not be written is lost. The caller ends the server then, instead
/// of waiting for a client that will never read the answer (D2).
pub async fn write_lines<W>(
    mut writer: W,
    mut lines: mpsc::UnboundedReceiver<Vec<u8>>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    loop {
        let line = tokio::select! {
            line = lines.recv() => match line {
                Some(line) => line,
                // The queue is closed and empty: the client is gone.
                None => break,
            },
            _ = &mut stop => {
                // No more lines will come: write what is left and stop.
                while let Ok(line) = lines.try_recv() {
                    writer.write_all(&line).await?;
                    writer.flush().await?;
                }
                break;
            }
        };
        writer.write_all(&line).await?;
        // The pipe breaks on the write or on the flush, whichever comes first: both
        // errors mean the same thing — the client is not reading any more.
        writer.flush().await?;
    }
    Ok(())
}

impl<R> LineTransport<R>
where
    R: AsyncRead + Send + Unpin + 'static,
{
    /// A transport that reads from `reader` and writes the lines it is given.
    pub fn new(reader: R, lines: mpsc::UnboundedSender<Vec<u8>>) -> Self {
        Self::with_max_line_length(reader, lines, MAX_LINE_LENGTH)
    }

    /// A transport that accepts lines of at most `max_line_length` bytes.
    pub fn with_max_line_length(
        reader: R,
        lines: mpsc::UnboundedSender<Vec<u8>>,
        max_line_length: usize,
    ) -> Self {
        Self {
            reader: BufReader::new(reader),
            buffer: Vec::new(),
            scan_from: 0,
            lines,
            max_line_length,
            discarding: false,
        }
    }

    /// The next line of the stream.
    ///
    /// The bytes of a line are only kept until its end is known, so a line that never
    /// ends cannot make the server grow without bound.
    async fn next_line(&mut self) -> Line {
        loop {
            // Is there a newline in what has been read? The search starts where the
            // last one stopped, so a long line is scanned once and not once per chunk.
            if let Some(offset) = self.buffer[self.scan_from..]
                .iter()
                .position(|byte| *byte == b'\n')
            {
                let index = self.scan_from + offset;
                if index > self.max_line_length {
                    // The line is too long: throw it away and let the caller say so.
                    self.buffer.drain(..=index);
                    self.scan_from = 0;
                    return Line::Oversized;
                }
                let line: Vec<u8> = self.buffer.drain(..index).collect();
                self.buffer.drain(..1); // the newline itself
                self.scan_from = 0;
                return Line::Complete(line);
            }
            // Everything before the end of the buffer holds no newline.
            self.scan_from = self.buffer.len();
            if self.buffer.len() > self.max_line_length {
                // The line is too long and its end is not in sight: forget what was
                // read and wait for the newline that ends it.
                self.buffer.clear();
                self.scan_from = 0;
                self.discarding = true;
            }
            let mut chunk = [0u8; 64 * 1024];
            let read = match self.reader.read(&mut chunk).await {
                Ok(read) => read,
                Err(_) => return Line::Eof,
            };
            if read == 0 {
                // The stream ended. A last line without a newline is still a line.
                if self.buffer.is_empty() {
                    return Line::Eof;
                }
                let line = std::mem::take(&mut self.buffer);
                self.scan_from = 0;
                return Line::Complete(line);
            }
            if self.discarding {
                // Throw the chunk away, but keep what follows the newline that ends
                // the oversized line.
                if let Some(index) = chunk[..read].iter().position(|byte| *byte == b'\n') {
                    self.discarding = false;
                    self.buffer.extend_from_slice(&chunk[index + 1..read]);
                    self.scan_from = 0;
                    return Line::Oversized;
                }
                continue;
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        }
    }

    /// What a line turned out to be.
    fn parse(&self, line: &[u8]) -> Parsed {
        let line = strip_carriage_return(strip_byte_order_mark(line));
        match serde_json::from_slice::<RxJsonRpcMessage<RoleServer>>(line) {
            Ok(message) => Parsed::Message(Box::new(message)),
            Err(error) => match error.classify() {
                // The parser could not read the line. A line that is not JSON at all is
                // ignored (the SDK ignores such a line, and so do we), but a line that
                // IS JSON and cannot be read is a request the client is waiting for:
                // it is answered with a parse error.
                Category::Syntax | Category::Eof => {
                    if is_json(line) {
                        Parsed::Broken
                    } else {
                        Parsed::Ignore
                    }
                }
                // JSON, but not a message of this protocol.
                Category::Data | Category::Io => {
                    if looks_like_a_notification(line) {
                        // A notification of another protocol (an LSP-style client, say):
                        // ignored, like the SDK ignores it.
                        Parsed::Ignore
                    } else {
                        Parsed::Invalid
                    }
                }
            },
        }
    }

    /// Queues one message as a line.
    ///
    /// Queuing is synchronous, so a queued line is written even when the caller is
    /// dropped before it can wait for the write.
    fn queue(&self, message: &TxJsonRpcMessage<RoleServer>) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.lines.send(line).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the output is closed")
        })
    }

    /// Answers the client with a protocol error.
    ///
    /// The error carries no id: the request could not be read, so there is no id to
    /// answer (JSON-RPC 2.0, and MCP 2026-07-28 §Error Responses).
    fn answer(&self, error: ErrorData) {
        let message = TxJsonRpcMessage::<RoleServer>::error(error, None);
        let _ = self.queue(&message);
    }
}

/// The UTF-8 byte order mark, which RFC 8259 §8.1 allows a JSON parser to ignore.
const BYTE_ORDER_MARK: &[u8; 3] = b"\xEF\xBB\xBF";

/// The line without its byte order mark.
fn strip_byte_order_mark(line: &[u8]) -> &[u8] {
    line.strip_prefix(BYTE_ORDER_MARK).unwrap_or(line)
}

/// The line without the carriage return of a CRLF ending.
fn strip_carriage_return(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// The nesting depth at which the JSON parser gives up.
///
/// `serde_json` reads a document that nests 127 levels deep and refuses a deeper one.
/// The limit here is lower, so that a line that is too deep is recognised before the
/// parser is asked to read it.
const MAX_JSON_DEPTH: usize = 100;

/// True when the line is JSON, even though it could not be read as a message.
///
/// Only a line that is not JSON at all may be ignored in silence: a line that is JSON
/// but broken — a byte that is not UTF-8, or a nesting deeper than the parser's limit
/// — is a request the client is waiting for, so it must be answered.
fn is_json(line: &[u8]) -> bool {
    // JSON text is UTF-8. The bytes that are not are replaced, so that a line with one
    // broken byte is still read: the line is JSON, only one character is not.
    let text = String::from_utf8_lossy(line);
    if nests_too_deeply(&text) {
        // The parser would give up on the depth, but the line is JSON: it is answered.
        return true;
    }
    serde_json::from_str::<serde_json::Value>(&text).is_ok()
}

/// True when the line nests deeper than the JSON parser can read.
///
/// The brackets inside a string do not count: the line is scanned the way JSON is read.
fn nests_too_deeply(text: &str) -> bool {
    let mut depth = 0usize;
    let mut deepest = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest > MAX_JSON_DEPTH
}

/// True when the line looks like a notification of another protocol: it has a method
/// but no id.
fn looks_like_a_notification(line: &[u8]) -> bool {
    match serde_json::from_slice::<serde_json::Value>(line) {
        Ok(value) => value.get("method").is_some() && value.get("id").is_none(),
        Err(_) => false,
    }
}

impl<R> Transport<RoleServer> for LineTransport<R>
where
    R: AsyncRead + Send + Unpin + 'static,
{
    type Error = std::io::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let lines = self.lines.clone();
        async move {
            let mut line = serde_json::to_vec(&item)?;
            line.push(b'\n');
            lines.send(line).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the output is closed")
            })
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        loop {
            match self.next_line().await {
                Line::Eof => return None,
                Line::Oversized => {
                    let error = ErrorData::parse_error(
                        format!(
                            "the request line is longer than {} bytes",
                            self.max_line_length
                        ),
                        None,
                    );
                    self.answer(error);
                }
                Line::Complete(line) => match self.parse(&line) {
                    Parsed::Message(message) => return Some(*message),
                    Parsed::Ignore => {}
                    Parsed::Invalid => {
                        self.answer(ErrorData::invalid_request("Invalid request", None));
                    }
                    Parsed::Broken => {
                        // The line is JSON that could not be read: the client waits for
                        // an answer, so it gets a parse error.
                        self.answer(ErrorData::parse_error(
                            "the request is not valid JSON",
                            None,
                        ));
                    }
                },
            }
        }
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        // The queued lines are written by the writer task.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use tokio::io::AsyncBufReadExt;
    use tokio::io::BufReader;

    /// The client's end of both pipes and the transport between them.
    type Pipes = (
        tokio::io::DuplexStream,
        BufReader<tokio::io::DuplexStream>,
        LineTransport<tokio::io::DuplexStream>,
    );

    /// A transport over two in-memory pipes, with the client's end of both.
    fn pipes() -> Pipes {
        pipes_with_limit(MAX_LINE_LENGTH)
    }

    /// The same, with a line limit the test chooses.
    fn pipes_with_limit(max_line_length: usize) -> Pipes {
        let (client_in, server_in) = tokio::io::duplex(64 * 1024);
        let (server_out, client_out) = tokio::io::duplex(64 * 1024);
        let (lines, queue) = mpsc::unbounded_channel();
        let (_stop, stopped) = tokio::sync::oneshot::channel();
        tokio::spawn(write_lines(server_out, queue, stopped));
        (
            client_in,
            BufReader::new(client_out),
            LineTransport::with_max_line_length(server_in, lines, max_line_length),
        )
    }

    /// The next line the client reads from the server.
    async fn read_reply(client_out: &mut BufReader<tokio::io::DuplexStream>) -> Value {
        let mut line = String::new();
        client_out.read_line(&mut line).await.unwrap();
        assert!(!line.is_empty(), "the server answered");
        serde_json::from_str(&line).unwrap()
    }

    /// The next line the client reads from the server, but not forever: a server that
    /// stays silent must fail the test instead of hanging it.
    async fn read_reply_within(
        client_out: &mut BufReader<tokio::io::DuplexStream>,
        limit: std::time::Duration,
    ) -> Value {
        let mut line = String::new();
        tokio::time::timeout(limit, client_out.read_line(&mut line))
            .await
            .expect("the server answered within the deadline")
            .unwrap();
        assert!(!line.is_empty(), "the server answered");
        serde_json::from_str(&line).unwrap()
    }

    /// A reply the transport sends, so that the test can see what came first.
    fn reply(id: i64) -> TxJsonRpcMessage<RoleServer> {
        TxJsonRpcMessage::<RoleServer>::response(
            rmcp::model::ServerResult::empty(()),
            rmcp::model::RequestId::Number(id),
        )
    }

    #[tokio::test]
    async fn a_line_is_read_and_parsed() {
        let (mut client_in, mut client_out, mut transport) = pipes();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        // The service answers, not the transport.
        transport.send(reply(42)).await.unwrap();
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["id"], 42, "{line}");
    }

    #[tokio::test]
    async fn an_oversized_line_is_answered_with_a_parse_error_and_the_next_line_is_read() {
        let (mut client_in, mut client_out, mut transport) = pipes_with_limit(64);
        let mut oversized = vec![b'x'; 4096];
        oversized.push(b'\n');
        client_in.write_all(&oversized).await.unwrap();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["error"]["code"], -32700, "{line}");
        assert!(
            line.get("id").is_none(),
            "the request could not be read, so there is no id to answer: {line}"
        );
    }

    #[tokio::test]
    async fn a_line_that_is_not_json_is_ignored() {
        let (mut client_in, mut client_out, mut transport) = pipes();
        client_in.write_all(b"{ this is not json\n").await.unwrap();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        // Nothing was answered for the garbage line: the reply comes first.
        transport.send(reply(43)).await.unwrap();
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["id"], 43, "{line}");
    }

    /// A line that is JSON but that the parser cannot read is a request the client is
    /// waiting for: it is answered with a parse error, not dropped in silence.
    #[tokio::test]
    async fn a_request_with_an_invalid_utf8_byte_is_answered_with_a_parse_error() {
        let (mut client_in, mut client_out, mut transport) = pipes();
        // The argument holds a byte that is not UTF-8: the line is JSON, but the
        // parser cannot read it.
        let mut line = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"app_status","arguments":{"note":""#
            .to_vec();
        line.push(0xff);
        line.extend_from_slice(br#""}}}"#);
        line.push(b'\n');
        client_in.write_all(&line).await.unwrap();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        // The service answers the ping; the answer to the broken line comes first.
        transport.send(reply(43)).await.unwrap();
        let answer = read_reply_within(&mut client_out, std::time::Duration::from_secs(5)).await;
        assert_eq!(answer["error"]["code"], -32700, "{answer}");
        assert!(
            answer.get("id").is_none(),
            "the request could not be read, so there is no id to answer: {answer}"
        );
    }

    /// The same, for a request that nests deeper than the JSON parser reads.
    #[tokio::test]
    async fn a_request_nested_too_deeply_is_answered_with_a_parse_error() {
        let (mut client_in, mut client_out, mut transport) = pipes();
        let line = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"app_status\",\"arguments\":{{\"deep\":{}}}}}}}\n",
            "[".repeat(2000) + &"]".repeat(2000)
        );
        client_in.write_all(line.as_bytes()).await.unwrap();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        transport.send(reply(44)).await.unwrap();
        let answer = read_reply_within(&mut client_out, std::time::Duration::from_secs(5)).await;
        assert_eq!(answer["error"]["code"], -32700, "{answer}");
        assert!(
            answer.get("id").is_none(),
            "the request could not be read, so there is no id to answer: {answer}"
        );
    }

    #[tokio::test]
    async fn a_line_that_is_not_a_message_is_answered_with_an_invalid_request() {
        let (mut client_in, mut client_out, mut transport) = pipes();
        client_in
            .write_all(b"{\"hello\":\"there\"}\n")
            .await
            .unwrap();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["error"]["code"], -32600, "{line}");
    }

    #[tokio::test]
    async fn a_notification_of_another_protocol_is_not_answered() {
        // The SDK's transport drops such a notification before the service sees it;
        // this one hands it over, and the service ignores it (the default handler
        // does nothing). Either way the client gets no answer.
        let (mut client_in, mut client_out, mut transport) = pipes();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"window/logMessage\",\"params\":{}}\n")
            .await
            .unwrap();
        client_in
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Notification(_)
        ));
        transport.send(reply(44)).await.unwrap();
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["id"], 44, "{line}");
    }

    #[tokio::test]
    async fn the_end_of_the_stream_ends_the_transport() {
        let (client_in, _client_out, mut transport) = pipes();
        drop(client_in);
        assert!(transport.receive().await.is_none());
    }

    #[tokio::test]
    async fn a_message_is_written_as_one_line() {
        let (_client_in, mut client_out, mut transport) = pipes();
        let message =
            TxJsonRpcMessage::<RoleServer>::error(ErrorData::parse_error("too long", None), None);
        transport.send(message).await.unwrap();
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["error"]["code"], -32700, "{line}");
        assert_eq!(line["jsonrpc"], "2.0");
    }

    #[tokio::test]
    async fn the_tail_of_an_oversized_line_is_dropped() {
        let (mut client_in, mut client_out, mut transport) = pipes_with_limit(64);
        let mut oversized = vec![b'x'; 4096];
        oversized.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"ping\"}\n");
        client_in.write_all(&oversized).await.unwrap();
        let message = transport.receive().await.unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
        let line = read_reply(&mut client_out).await;
        assert_eq!(line["error"]["code"], -32700, "{line}");
    }

    #[test]
    fn the_error_of_an_oversized_line_names_the_limit() {
        assert_eq!(MAX_LINE_LENGTH, 16 * 1024 * 1024);
        let error = ErrorData::parse_error(
            format!("the request line is longer than {} bytes", MAX_LINE_LENGTH),
            None,
        );
        assert_eq!(error.code.0, -32700);
        assert!(error.message.contains("16777216"), "{}", error.message);
    }

    #[test]
    fn a_line_with_a_carriage_return_and_a_byte_order_mark_is_read() {
        let mut line = Vec::new();
        line.extend_from_slice(BYTE_ORDER_MARK);
        line.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\r");
        let line = strip_carriage_return(strip_byte_order_mark(&line));
        let message = serde_json::from_slice::<RxJsonRpcMessage<RoleServer>>(line).unwrap();
        assert!(matches!(
            message,
            RxJsonRpcMessage::<RoleServer>::Request(_)
        ));
    }
}
