use std::collections::VecDeque;
use std::io;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

pub(super) struct Cdp {
    read: BufReader<tokio::net::UnixStream>,
    write: tokio::net::UnixStream,
    id: u32,
    events: VecDeque<Value>,
}

impl Cdp {
    pub(super) fn new(read: UnixStream, write: UnixStream) -> Self {
        read.set_nonblocking(true).unwrap();
        write.set_nonblocking(true).unwrap();
        Self {
            read: BufReader::new(tokio::net::UnixStream::from_std(read).unwrap()),
            write: tokio::net::UnixStream::from_std(write).unwrap(),
            id: 0,
            events: VecDeque::new(),
        }
    }

    pub(super) async fn call(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> io::Result<Value> {
        self.id += 1;
        let mut request = json!({"id":self.id,"method":method,"params":params});
        if let Some(session) = session {
            request["sessionId"] = session.into();
        }
        let mut bytes = serde_json::to_vec(&request)?;
        bytes.push(0);
        timeout(Duration::from_secs(30), async {
            self.write.write_all(&bytes).await?;
            loop {
                let mut buffer = Vec::new();
                let size = self.read.read_until(0, &mut buffer).await?;
                if size == 0 || size > 16 * 1024 * 1024 {
                    return Err(io::Error::other("invalid private CDP frame"));
                }
                buffer.pop();
                let mut response: Value = serde_json::from_slice(&buffer)?;
                if response["id"] == self.id {
                    if !response["error"].is_null() {
                        return Err(io::Error::other(response["error"].to_string()));
                    }
                    return Ok(response["result"].take());
                }
                if response["method"] == "Fetch.requestPaused" {
                    if self.events.len() >= 128 {
                        return Err(io::Error::other("private CDP event queue is full"));
                    }
                    self.events.push_back(response);
                }
            }
        })
        .await
        .map_err(io::Error::other)?
    }

    pub(super) fn take_event(&mut self, method: &str) -> Option<Value> {
        let index = self
            .events
            .iter()
            .position(|event| event["method"] == method)?;
        self.events.remove(index)
    }

    pub(super) async fn evaluate(&mut self, session: &str, expression: &str) -> io::Result<Value> {
        let result = self
            .call(
                "Runtime.evaluate",
                json!({"expression":expression,"awaitPromise":true,"returnByValue":true}),
                Some(session),
            )
            .await?;
        if !result["exceptionDetails"].is_null() {
            return Err(io::Error::other(result["exceptionDetails"].to_string()));
        }
        Ok(result["result"]["value"].clone())
    }
}

#[tokio::test]
async fn paused_fixture_requests_survive_intervening_command_responses() {
    let (read, server_write) = UnixStream::pair().unwrap();
    let (write, server_read) = UnixStream::pair().unwrap();
    server_write.set_nonblocking(true).unwrap();
    server_read.set_nonblocking(true).unwrap();
    let mut server_write = tokio::net::UnixStream::from_std(server_write).unwrap();
    let mut server_read = BufReader::new(tokio::net::UnixStream::from_std(server_read).unwrap());
    let mut cdp = Cdp::new(read, write);
    let server = async move {
        let mut request = Vec::new();
        server_read.read_until(0, &mut request).await.unwrap();
        server_write
            .write_all(
                concat!(
                    r#"{"method":"Network.requestWillBeSent","params":{}}"#,
                    "\0",
                    r#"{"method":"Fetch.requestPaused","sessionId":"fixture","params":{"requestId":"worker"}}"#,
                    "\0",
                    r#"{"id":1,"result":{"fixture":true}}"#,
                    "\0"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    };
    let command = cdp.call("Runtime.evaluate", json!({}), Some("fixture"));
    let (_, response) = tokio::join!(server, command);
    assert_eq!(response.unwrap(), json!({"fixture":true}));
    assert!(cdp.take_event("Network.requestWillBeSent").is_none());
    let event = cdp.take_event("Fetch.requestPaused").unwrap();
    assert_eq!(event["sessionId"], "fixture");
    assert_eq!(event["params"]["requestId"], "worker");
    assert!(cdp.take_event("Fetch.requestPaused").is_none());
}
