use super::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, DuplexStream};
use tokio::sync::mpsc;

use crate::browser::devtools::Hub;

/// The account browser's side of the private DevTools channel, driven by the test.
struct Browser {
    hub: Arc<Hub>,
    commands: mpsc::Receiver<Vec<Vec<u8>>>,
}

impl Browser {
    fn new() -> Self {
        let (hub, commands) = Hub::new(CancellationToken::new());
        Self { hub, commands }
    }

    /// The next command the daemon sent, skipping detaches of connections it dropped.
    async fn command(&mut self) -> Value {
        loop {
            let frames = self.commands.recv().await.unwrap();
            let frame: Value = serde_json::from_slice(&frames[0]).unwrap();
            if frame["op"] != "devtools_detach" {
                return frame;
            }
        }
    }

    async fn accept(&mut self) -> String {
        let attach = self.command().await;
        assert_eq!(attach["op"], "devtools_attach");
        let generation = attach["generation"].as_str().unwrap().to_owned();
        self.hub
            .handle(&json!({"v":1,"event":"devtools_attached","generation":generation}))
            .unwrap();
        generation
    }

    async fn connect(&mut self) -> (Connection, String) {
        let opening = tokio::spawn({
            let hub = Arc::clone(&self.hub);
            async move { hub.connect().await }
        });
        let generation = self.accept().await;
        (opening.await.unwrap().unwrap(), generation)
    }

    fn deliver(&self, generation: &str, message: &Value) {
        let data = STANDARD.encode(message.to_string());
        self.hub
            .handle(&json!({"v":1,"event":"devtools","generation":generation,"index":0,"last":true,"data":data}))
            .unwrap();
    }
}

struct Node {
    input: tokio::io::BufReader<DuplexStream>,
    output: DuplexStream,
}

impl Node {
    async fn frame(&mut self) -> Value {
        let mut line = String::new();
        self.input.read_line(&mut line).await.unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn send(&mut self, channel: &str, message: Value) {
        self.output
            .write_all(&protocol::wrap(channel, message).unwrap())
            .await
            .unwrap();
    }
}

struct Carried {
    node: Node,
    _guest: (mpsc::Sender<Bytes>, mpsc::Receiver<ToGuest>),
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<io::Result<()>>,
}

fn carry_with(access: Access, connection: Option<Connection>, capacity: usize) -> Carried {
    let (input, responses) = mpsc::channel(1);
    let (requests, output) = mpsc::channel(1);
    let (writer, node_input) = tokio::io::duplex(capacity);
    let (node_output, reader) = tokio::io::duplex(capacity);
    let cancel = CancellationToken::new();
    let task = tokio::spawn({
        let cancel = cancel.clone();
        async move {
            carry(
                access,
                GuestPipe { input, output },
                reader,
                writer,
                &cancel,
                connection,
            )
            .await
        }
    });
    Carried {
        node: Node {
            input: tokio::io::BufReader::new(node_input),
            output: node_output,
        },
        _guest: (requests, responses),
        cancel,
        task,
    }
}

fn access(browser: Option<&Browser>) -> Access {
    let access = Access::new(
        Service::new(std::env::temp_dir()),
        InstanceId::generate(),
        Vec::new(),
    );
    match browser {
        Some(browser) => access.with_browser(Arc::clone(&browser.hub)),
        None => access,
    }
}

#[tokio::test]
async fn a_replayed_console_log_reaches_a_node_that_reads_slowly() {
    let mut browser = Browser::new();
    let (connection, generation) = browser.connect().await;
    let mut carried = carry_with(access(Some(&browser)), Some(connection), 4096);
    let line = "x".repeat(200);
    for index in 0..1000 {
        browser.deliver(
            &generation,
            &json!({"method":"Runtime.consoleAPICalled","params":{
                "type":"log","args":[{"type":"string","value":format!("{index} {line}")}]}}),
        );
    }
    for index in 0..1000 {
        let frame = carried.node.frame().await;
        assert_eq!(frame["channel"], "cdp");
        assert_eq!(
            frame["message"]["params"]["args"][0]["value"],
            format!("{index} {line}")
        );
    }
    assert!(!carried.task.is_finished());
    carried.cancel.cancel();
    carried.task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_lost_browser_connection_fails_only_the_call_in_flight() {
    let mut browser = Browser::new();
    let (connection, lost) = browser.connect().await;
    let mut carried = carry_with(access(Some(&browser)), Some(connection), 64 * 1024);
    browser
        .hub
        .handle(&json!({"v":1,"event":"devtools_detached","generation":lost,"reason":"limit"}))
        .unwrap();
    assert_eq!(
        carried.node.frame().await,
        json!({"v":1,"channel":"closed","message":{}})
    );

    // Sent before Node saw the close: it belongs to the lost connection and goes nowhere.
    carried
        .node
        .send(
            "cdp",
            json!({"id":9,"sessionId":"OLD","method":"Runtime.enable"}),
        )
        .await;
    carried.node.send("closed", json!({})).await;

    let call = json!({"id":1,"method":"Target.getBrowserContexts"});
    carried.node.send("cdp", call.clone()).await;
    let generation = browser.accept().await;
    assert_ne!(generation, lost);
    let forwarded = browser.command().await;
    assert_eq!(forwarded["generation"], generation);
    let forwarded: Value = serde_json::from_slice(
        &STANDARD
            .decode(forwarded["data"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(forwarded, call);

    let reply = json!({"id":1,"result":{"browserContextIds":[]}});
    browser.deliver(&generation, &reply);
    assert_eq!(
        carried.node.frame().await,
        json!({"v":1,"channel":"cdp","message":reply})
    );
    assert!(!carried.task.is_finished());
    carried.cancel.cancel();
    carried.task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_browser_that_cannot_open_fails_only_the_call_in_flight() {
    let mut carried = carry_with(access(None), None, 64 * 1024);
    carried
        .node
        .send("cdp", json!({"id":1,"method":"Target.getBrowserContexts"}))
        .await;
    assert_eq!(
        carried.node.frame().await,
        json!({"v":1,"channel":"closed","message":{}})
    );
    carried.node.send("closed", json!({})).await;
    carried
        .node
        .send("mcp", json!({"jsonrpc":"2.0","id":3,"result":{}}))
        .await;
    let Some(ToGuest::Data(reply)) = carried._guest.1.recv().await else {
        panic!("the MCP side stopped");
    };
    assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["id"], 3);
    carried.cancel.cancel();
    carried.task.await.unwrap().unwrap();
}

#[tokio::test]
async fn node_cannot_confirm_a_close_that_was_never_sent() {
    let mut carried = carry_with(access(None), None, 64 * 1024);
    carried.node.send("closed", json!({})).await;
    assert_eq!(
        carried.task.await.unwrap().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

fn decoded(frame: &Value) -> Value {
    serde_json::from_slice(&STANDARD.decode(frame["data"].as_str().unwrap()).unwrap()).unwrap()
}

#[tokio::test]
async fn runtime_is_enabled_only_after_the_page_history_is_cleared() {
    let mut browser = Browser::new();
    let (connection, generation) = browser.connect().await;
    let mut carried = carry_with(access(Some(&browser)), Some(connection), 64 * 1024);
    let enable = json!({"id":3,"method":"Runtime.enable","sessionId":"PAGE"});
    let later = json!({"id":4,"method":"Page.enable","sessionId":"PAGE"});
    let other = json!({"id":5,"method":"Runtime.enable","sessionId":"WORKER"});
    carried.node.send("cdp", enable.clone()).await;
    carried.node.send("cdp", later.clone()).await;
    carried.node.send("cdp", other).await;
    let clear = decoded(&browser.command().await);
    assert_eq!(
        clear,
        json!({"id":i32::MAX,"method":"Runtime.discardConsoleEntries","sessionId":"PAGE"})
    );
    let worker = decoded(&browser.command().await);
    assert_eq!(worker["method"], "Runtime.discardConsoleEntries");
    assert_eq!(worker["sessionId"], "WORKER");

    // A refused clearing is only logged; the page's commands follow in their order.
    browser.deliver(
        &generation,
        &json!({"id":i32::MAX,"sessionId":"PAGE","error":{"code":-32601,"message":"fixture"}}),
    );
    assert_eq!(decoded(&browser.command().await), enable);
    assert_eq!(decoded(&browser.command().await), later);

    let event = json!({"method":"Runtime.executionContextCreated","sessionId":"PAGE","params":{}});
    browser.deliver(&generation, &event);
    assert_eq!(
        carried.node.frame().await,
        json!({"v":1,"channel":"cdp","message":event})
    );
    carried.cancel.cancel();
    carried.task.await.unwrap().unwrap();
}
