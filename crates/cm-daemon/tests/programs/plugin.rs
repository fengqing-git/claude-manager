//! A native plugin for tests with a whole daemon, which runs it as it runs an installed one: a
//! process of its own on the plugin channel. It does nothing by itself; a test has it call the
//! daemon, say what it heard, and use a granted session's endpoint, each as one of its tools.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_platform::ipc;
use cm_plugin_channel::testing::{Answers, Delivery, FakePlugin, Subscription, lifecycle_answers};
use cm_plugin_channel::{Invoke, PROTOCOL, PluginKind, exports, official};
use cm_proto::{ClientHello, ClientKind, Frame, FrameCodec, Hello, Request, VERSION};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio_util::codec::Framed;

/// As the daemon's `testing::run_plugin` names it.
const SLUG: &str = "test-plugin";

type Connection = Framed<ipc::Stream, FrameCodec>;

struct Program {
    plugin: FakePlugin,
    /// How its sessions go, once it listens.
    changes: Option<Subscription>,
    /// The connections it made to the endpoint, in the order they were made.
    connections: Vec<Connection>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let stopping = Arc::new(Notify::new());
    let stopped = Arc::clone(&stopping);
    let lifecycle = lifecycle_answers();
    let answers: Answers = Arc::new(move |invoke: &Invoke| {
        if invoke.export == exports::LIFECYCLE_STOP {
            stopped.notify_one();
        }
        lifecycle(invoke)
    });
    let hello = cm_plugin_channel::Hello {
        protocol: PROTOCOL,
        plugin: SLUG.to_owned(),
        version: "1.0.0".to_owned(),
        kind: PluginKind::Native,
        extensions: Vec::new(),
    };
    let (input, output) = (tokio::io::stdin(), tokio::io::stdout());
    let Ok(plugin) = FakePlugin::connect(input, output, hello, answers).await else {
        return;
    };
    let mut program = Program {
        plugin,
        changes: None,
        connections: Vec::new(),
    };
    loop {
        let invoke = tokio::select! {
            () = stopping.notified() => break,
            invoke = program.plugin.next_invoke() => invoke,
        };
        let Some(invoke) = invoke else {
            return;
        };
        let name = invoke.args["name"].as_str().unwrap_or_default().to_owned();
        let answer = program.tool(&name, &invoke.args["arguments"]).await;
        program.plugin.reply(invoke.id, Ok(answer));
    }
    // The answer to the stop goes out first.
    tokio::time::sleep(Duration::from_millis(50)).await;
}

impl Program {
    async fn tool(&mut self, name: &str, arguments: &Value) -> Value {
        match name {
            // Calls the daemon's `name` with `params`.
            "call" => {
                let name = arguments["name"].as_str().unwrap_or_default();
                match self.plugin.call(name, arguments["params"].clone()).await {
                    Ok(result) => json!({"result": result}),
                    Err(error) => json!({"error": error}),
                }
            }
            "listen" => match self.plugin.subscribe(&[official::SESSIONS_CHANGED]).await {
                Ok(changes) => {
                    self.changes = Some(changes);
                    json!({"result": null})
                }
                Err(error) => json!({"error": error}),
            },
            // The next it hears of its sessions.
            "heard" => match &mut self.changes {
                Some(changes) => match changes.next().await {
                    Some(Delivery::Event(event)) => {
                        serde_json::from_str(&event.json).unwrap_or_default()
                    }
                    Some(Delivery::Ended(_)) | None => Value::Null,
                },
                None => Value::Null,
            },
            // The daemon's answer to a hello at `endpoint`, or `null` when it closed instead.
            "connect" => {
                let endpoint = arguments["endpoint"].as_str().unwrap_or_default();
                let protocol = arguments["protocol"].as_u64().unwrap_or_default();
                let protocol = u32::try_from(protocol).unwrap_or_default();
                match connect(Path::new(endpoint), protocol).await {
                    Some((connection, answer)) => {
                        self.connections.push(connection);
                        answer
                    }
                    None => Value::Null,
                }
            }
            // The answer to a request on one of its connections, or `null` when that closed.
            "request" => match self.connection(arguments) {
                Some(connection) => ask(connection, arguments).await.unwrap_or_default(),
                None => Value::Null,
            },
            // Sends requests on one of its connections, all at once, and waits for no answer.
            "send" => {
                if let Some(connection) = self.connection(arguments) {
                    for request in arguments["requests"].as_array().into_iter().flatten() {
                        if send(connection, request).await.is_none() {
                            return json!({"error": "it could not be sent"});
                        }
                    }
                }
                Value::Null
            }
            // The names of the events that come on a connection, up to `until`.
            "events" => {
                let until = arguments["until"].as_str().unwrap_or_default();
                let mut names = Vec::new();
                if let Some(connection) = self.connection(arguments) {
                    while let Some(message) = next(connection).await {
                        if let Some(name) = message["event"].as_str() {
                            names.push(name.to_owned());
                            if name == until {
                                break;
                            }
                        }
                    }
                }
                json!(names)
            }
            // Answers once a connection has closed.
            "closed" => {
                if let Some(connection) = self.connection(arguments) {
                    while next(connection).await.is_some() {}
                }
                Value::Null
            }
            "quit" => std::process::exit(3),
            _ => json!({"error": "no such tool"}),
        }
    }

    fn connection(&mut self, arguments: &Value) -> Option<&mut Connection> {
        let number = usize::try_from(arguments["connection"].as_u64().unwrap_or_default()).ok()?;
        self.connections.get_mut(number)
    }
}

/// Says hello as a window of the app, which the daemon must not take it for.
async fn connect(endpoint: &Path, protocol: u32) -> Option<(Connection, Value)> {
    let stream = ipc::connect(endpoint).await.ok()?;
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = ClientHello::Hello(Hello {
        protocol,
        client: ClientKind::Gui,
        version: VERSION.to_owned(),
    });
    connection.send(Frame::control(&hello).ok()?).await.ok()?;
    let answer = next(&mut connection).await?;
    Some((connection, answer))
}

/// What every request is called; one is answered before the next that is.
const ID: u32 = 7;

async fn send(connection: &mut Connection, arguments: &Value) -> Option<()> {
    let request = Request {
        id: ID,
        method: arguments["method"].as_str()?.to_owned(),
        params: arguments["params"].clone(),
    };
    let frame = Frame::control(&request).ok()?;
    connection.send(frame).await.ok()
}

async fn ask(connection: &mut Connection, arguments: &Value) -> Option<Value> {
    send(connection, arguments).await?;
    loop {
        let message = next(connection).await?;
        if message["id"] == ID {
            return Some(message);
        }
    }
}

/// The next message on `connection`; `None` once it closed.
async fn next(connection: &mut Connection) -> Option<Value> {
    let frame = connection.next().await?.ok()?;
    frame.decode_control()?.ok()
}
