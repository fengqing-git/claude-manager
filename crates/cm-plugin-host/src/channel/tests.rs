use std::sync::Arc;
use std::time::Duration;

use cm_plugin_channel::{
    ErrorCode, ExportErrorCode, FrameCodec, FromDaemon, Invoke, PROTOCOL, PluginKind, Welcome,
};
use futures::{SinkExt, StreamExt};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};
use tokio::task::JoinHandle;
use tokio_util::codec::{FramedRead, FramedWrite};

use super::reader::ReadError;
use super::*;

struct Daemon {
    frames: FramedRead<ReadHalf<DuplexStream>, FrameCodec>,
    sink: FramedWrite<WriteHalf<DuplexStream>, FrameCodec>,
}

impl Daemon {
    async fn next(&mut self) -> FromPlugin {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.frames.next())
            .await
            .expect("a frame in time")
            .expect("the channel is open")
            .unwrap();
        FromPlugin::from_frame(&frame).unwrap()
    }

    async fn send(&mut self, message: FromDaemon) {
        self.sink.send(message.to_frame().unwrap()).await.unwrap();
    }

    async fn call(&mut self) -> Call {
        match self.next().await {
            FromPlugin::Call(call) => call,
            other => panic!("not a call: {other:?}"),
        }
    }
}

fn hello() -> Hello {
    Hello {
        protocol: PROTOCOL,
        plugin: "weather".into(),
        version: "1.0.0".into(),
        kind: PluginKind::Wasm,
        extensions: Vec::new(),
    }
}

struct Connected {
    channel: Arc<Channel>,
    daemon: Daemon,
    invokes: mpsc::UnboundedReceiver<Invoke>,
    reader: JoinHandle<Result<(), ReadError>>,
}

async fn connect() -> Connected {
    let (host, daemon) = tokio::io::duplex(1 << 16);
    let (host_in, host_out) = tokio::io::split(host);
    let (daemon_in, daemon_out) = tokio::io::split(daemon);
    let (channel, outgoing) = Channel::new();
    let channel = Arc::new(channel);
    let (welcome, welcomed) = oneshot::channel();
    let (invoked, invokes) = mpsc::unbounded_channel();
    channel.hello(hello());
    tokio::spawn(write(outgoing, welcomed, host_out));
    let reader = tokio::spawn(read(Arc::clone(&channel), host_in, welcome, invoked));
    let mut daemon = Daemon {
        frames: FramedRead::new(daemon_in, FrameCodec::new()),
        sink: FramedWrite::new(daemon_out, FrameCodec::new()),
    };
    channel.log(LogLevel::Info, "before the welcome");
    assert_eq!(daemon.next().await, FromPlugin::Hello(hello()));
    daemon
        .send(FromDaemon::Welcome(Welcome {
            protocol: PROTOCOL,
            extensions: Vec::new(),
        }))
        .await;
    let FromPlugin::Log(line) = daemon.next().await else {
        panic!("the held log line");
    };
    assert_eq!(line.message, "before the welcome");
    Connected {
        channel,
        daemon,
        invokes,
        reader,
    }
}

#[tokio::test]
async fn calls_are_answered_by_their_ids() {
    let Connected {
        channel,
        mut daemon,
        ..
    } = connect().await;
    let first = tokio::spawn({
        let channel = Arc::clone(&channel);
        async move { channel.call("accounts.list", Value::Null).await }
    });
    let one = daemon.call().await;
    let second = tokio::spawn({
        let channel = Arc::clone(&channel);
        async move { channel.call("storage.get", json!({"key": "city"})).await }
    });
    let two = daemon.call().await;
    assert_eq!(
        (one.api.as_str(), two.params),
        ("accounts.list", json!({"key": "city"}))
    );
    daemon
        .send(FromDaemon::Result(CallResult::new(
            two.id,
            Ok(json!("Taipei")),
        )))
        .await;
    daemon
        .send(FromDaemon::Result(CallResult::new(
            one.id,
            Err(ApiError::denied("no")),
        )))
        .await;
    assert_eq!(second.await.unwrap(), Ok(json!("Taipei")));
    assert_eq!(first.await.unwrap().unwrap_err().code, ErrorCode::Denied);
}

#[tokio::test]
async fn too_many_open_calls_are_refused_here() {
    let Connected {
        channel,
        mut daemon,
        ..
    } = connect().await;
    let mut open = Vec::new();
    for _ in 0..MAX_CALLS {
        let channel = Arc::clone(&channel);
        open.push(tokio::spawn(async move {
            channel.call("accounts.list", Value::Null).await
        }));
        daemon.call().await;
    }
    let refused = channel
        .call("accounts.list", Value::Null)
        .await
        .unwrap_err();
    assert_eq!(
        (refused.code, refused.retry_after_ms),
        (ErrorCode::RateLimited, Some(RETRY_AFTER_MS))
    );
}

#[tokio::test]
async fn events_come_until_the_daemon_ends_the_subscription() {
    let Connected {
        channel,
        mut daemon,
        ..
    } = connect().await;
    let subscribing = tokio::spawn({
        let channel = Arc::clone(&channel);
        async move { channel.subscribe(vec!["accounts.changed".into()]).await }
    });
    let FromPlugin::Subscribe(subscribe) = daemon.next().await else {
        panic!("a subscribe");
    };
    assert_eq!(subscribe.events, ["accounts.changed"]);
    let event = |index: u32| EventMessage {
        subscription: subscribe.id,
        name: "accounts.changed".into(),
        account: None,
        json: format!("{{\"index\":{index}}}"),
    };
    daemon
        .send(FromDaemon::Result(CallResult::new(
            subscribe.id,
            Ok(Value::Null),
        )))
        .await;
    daemon.send(FromDaemon::Event(event(1))).await;
    daemon
        .send(FromDaemon::Unsubscribe(Unsubscribe {
            subscription: subscribe.id,
            reason: None,
        }))
        .await;
    let (id, mut events) = subscribing.await.unwrap().unwrap();
    assert_eq!(id, subscribe.id);
    assert_eq!(events.recv().await, Some(event(1)));
    assert_eq!(events.recv().await, None);
}

#[tokio::test]
async fn a_plugin_that_stops_reading_loses_its_subscription() {
    let Connected {
        channel,
        mut daemon,
        ..
    } = connect().await;
    let subscribing = tokio::spawn({
        let channel = Arc::clone(&channel);
        async move { channel.subscribe(vec!["accounts.changed".into()]).await }
    });
    let FromPlugin::Subscribe(subscribe) = daemon.next().await else {
        panic!("a subscribe");
    };
    daemon
        .send(FromDaemon::Result(CallResult::new(
            subscribe.id,
            Ok(Value::Null),
        )))
        .await;
    for _ in 0..=EVENT_QUEUE {
        daemon
            .send(FromDaemon::Event(EventMessage {
                subscription: subscribe.id,
                name: "accounts.changed".into(),
                account: None,
                json: "null".into(),
            }))
            .await;
    }
    assert_eq!(
        daemon.next().await,
        FromPlugin::Unsubscribe(Unsubscribe {
            subscription: subscribe.id,
            reason: None
        })
    );
    let (_, mut events) = subscribing.await.unwrap().unwrap();
    let mut read = 0;
    while events.recv().await.is_some() {
        read += 1;
    }
    assert_eq!(read, EVENT_QUEUE);
}

#[tokio::test]
async fn invokes_are_replied_to_once() {
    let Connected {
        channel,
        mut daemon,
        mut invokes,
        reader,
    } = connect().await;
    let invoke = Invoke {
        id: 1,
        export: "lifecycle.start".into(),
        args: json!({"config": "{}"}),
    };
    daemon.send(FromDaemon::Invoke(invoke.clone())).await;
    assert_eq!(invokes.recv().await, Some(invoke.clone()));
    channel.reply(1, Ok(Value::Null));
    channel.reply(1, Ok(json!("again")));
    channel.reply_all(&ExportError::new(ExportErrorCode::Crashed, "gone"));
    assert_eq!(
        daemon.next().await,
        FromPlugin::Reply(Reply::new(1, Ok(Value::Null)))
    );
    channel.log(LogLevel::Debug, "after");
    assert!(matches!(daemon.next().await, FromPlugin::Log(_)));
    // The same id while it is open breaks the protocol.
    daemon
        .send(FromDaemon::Invoke(Invoke {
            id: 2,
            ..invoke.clone()
        }))
        .await;
    daemon
        .send(FromDaemon::Invoke(Invoke { id: 2, ..invoke }))
        .await;
    assert!(matches!(reader.await.unwrap(), Err(ReadError::Protocol(_))));
}

#[tokio::test]
async fn what_is_too_large_to_send_is_refused_and_the_channel_goes_on() {
    let Connected {
        channel,
        mut daemon,
        mut invokes,
        ..
    } = connect().await;
    let huge = Value::String("x".repeat(MAX_FRAME_LEN));
    let refused = channel
        .call("storage.set", json!({"key": "a", "value": huge.clone()}))
        .await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::Invalid);
    let refused = channel.subscribe(vec!["x".repeat(MAX_FRAME_LEN)]).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::Invalid);
    let invoke = Invoke {
        id: 1,
        export: "tools.call".into(),
        args: Value::Null,
    };
    daemon.send(FromDaemon::Invoke(invoke.clone())).await;
    assert_eq!(invokes.recv().await, Some(invoke));
    channel.reply(1, Ok(huge));
    let FromPlugin::Reply(reply) = daemon.next().await else {
        panic!("a reply");
    };
    assert_eq!(reply.outcome.unwrap_err().code, ExportErrorCode::Failed);
    let call = tokio::spawn({
        let channel = Arc::clone(&channel);
        async move { channel.call("storage.get", json!({"key": "a"})).await }
    });
    let sent = daemon.call().await;
    daemon
        .send(FromDaemon::Result(CallResult::new(sent.id, Ok(json!("v")))))
        .await;
    assert_eq!(call.await.unwrap(), Ok(json!("v")));
}

#[tokio::test]
async fn calls_fail_when_the_daemon_goes_away() {
    let Connected {
        channel, daemon, ..
    } = connect().await;
    let calling = tokio::spawn({
        let channel = Arc::clone(&channel);
        async move { channel.call("accounts.list", Value::Null).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(daemon);
    let error = calling.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    let after = channel
        .call("accounts.list", Value::Null)
        .await
        .unwrap_err();
    assert_eq!(after.code, ErrorCode::Unavailable);
}
