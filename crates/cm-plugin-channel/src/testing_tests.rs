use futures::{SinkExt, StreamExt};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};
use tokio_util::codec::{FramedRead, FramedWrite};

use super::*;
use crate::message::CallResult;

/// The daemon's end of a channel, driven by hand.
struct DaemonEnd {
    frames: FramedRead<ReadHalf<DuplexStream>, FrameCodec>,
    sink: FramedWrite<WriteHalf<DuplexStream>, FrameCodec>,
}

impl DaemonEnd {
    async fn next(&mut self) -> FromPlugin {
        let frame = self.frames.next().await.unwrap().unwrap();
        FromPlugin::from_frame(&frame).unwrap()
    }

    async fn send(&mut self, message: FromDaemon) {
        self.sink.send(message.to_frame().unwrap()).await.unwrap();
    }
}

async fn connected(answers: Answers) -> (FakePlugin, DaemonEnd) {
    let (plugin_side, daemon_side) = tokio::io::duplex(1 << 16);
    let (plugin_reader, plugin_writer) = tokio::io::split(plugin_side);
    let (daemon_reader, daemon_writer) = tokio::io::split(daemon_side);
    let mut daemon = DaemonEnd {
        frames: FramedRead::new(daemon_reader, FrameCodec::new()),
        sink: FramedWrite::new(daemon_writer, FrameCodec::new()),
    };
    let connecting = tokio::spawn(FakePlugin::connect(
        plugin_reader,
        plugin_writer,
        hello("weather"),
        answers,
    ));
    let FromPlugin::Hello(said) = daemon.next().await else {
        panic!("a hello first");
    };
    assert_eq!(said, hello("weather"));
    daemon
        .send(FromDaemon::Welcome(Welcome {
            protocol: PROTOCOL,
            extensions: Vec::new(),
        }))
        .await;
    let plugin = connecting.await.unwrap().ok().unwrap();
    (plugin, daemon)
}

#[tokio::test]
async fn calls_get_the_result_with_their_id() {
    let (plugin, mut daemon) = connected(lifecycle_answers()).await;
    let plugin = Arc::new(plugin);
    let calling = {
        let plugin = Arc::clone(&plugin);
        tokio::spawn(async move { plugin.call("accounts.list", Value::Null).await })
    };
    let denied = {
        let plugin = Arc::clone(&plugin);
        tokio::spawn(async move {
            plugin
                .call_for("accounts.get", json!({"instance": "a"}), Some("a"))
                .await
        })
    };
    let mut ids = Vec::new();
    for _ in 0..2 {
        let FromPlugin::Call(call) = daemon.next().await else {
            panic!("a call");
        };
        ids.push((call.api.clone(), call.id, call.account.clone()));
    }
    ids.sort();
    assert_eq!(ids[0].2, Some("a".to_owned()));
    daemon
        .send(FromDaemon::Result(CallResult::new(
            ids[0].1,
            Err(ApiError::denied("no")),
        )))
        .await;
    daemon
        .send(FromDaemon::Result(CallResult::new(ids[1].1, Ok(json!([])))))
        .await;
    assert_eq!(calling.await.unwrap(), Ok(json!([])));
    assert_eq!(denied.await.unwrap().unwrap_err().code, ErrorCode::Denied);
}

#[tokio::test]
async fn subscriptions_bring_their_events_and_their_end() {
    let (plugin, mut daemon) = connected(lifecycle_answers()).await;
    let plugin = Arc::new(plugin);
    let subscribing = {
        let plugin = Arc::clone(&plugin);
        tokio::spawn(async move { plugin.subscribe(&["instance.changed"]).await })
    };
    let FromPlugin::Subscribe(subscribe) = daemon.next().await else {
        panic!("a subscription");
    };
    assert_eq!(subscribe.events, ["instance.changed"]);
    daemon
        .send(FromDaemon::Result(CallResult::new(
            subscribe.id,
            Ok(Value::Null),
        )))
        .await;
    let mut subscription = subscribing.await.unwrap().unwrap();
    let event = EventMessage {
        subscription: subscribe.id,
        name: "instance.changed".into(),
        account: None,
        json: "{}".into(),
    };
    daemon.send(FromDaemon::Event(event.clone())).await;
    assert_eq!(subscription.next().await, Some(Delivery::Event(event)));
    daemon
        .send(FromDaemon::Unsubscribe(Unsubscribe {
            subscription: subscribe.id,
            reason: Some(EndReason::Lagged),
        }))
        .await;
    assert_eq!(
        subscription.next().await,
        Some(Delivery::Ended(Some(EndReason::Lagged)))
    );
    subscription.unsubscribe();
    assert_eq!(
        daemon.next().await,
        FromPlugin::Unsubscribe(Unsubscribe {
            subscription: subscribe.id,
            reason: None,
        })
    );
}

#[tokio::test]
async fn invokes_are_answered_by_the_script_or_by_the_test() {
    let (plugin, mut daemon) = connected(lifecycle_answers()).await;
    daemon
        .send(FromDaemon::Invoke(Invoke {
            id: 1,
            export: exports::LIFECYCLE_START.into(),
            args: json!({"config": "{}"}),
        }))
        .await;
    assert_eq!(
        daemon.next().await,
        FromPlugin::Reply(Reply::new(1, Ok(Value::Null)))
    );
    daemon
        .send(FromDaemon::Invoke(Invoke {
            id: 2,
            export: exports::TOOLS_LIST.into(),
            args: json!({}),
        }))
        .await;
    let invoke = plugin.next_invoke().await.unwrap();
    assert_eq!(invoke.id, 2);
    plugin.reply(
        2,
        Err(ExportError::new(ExportErrorCode::Unavailable, "no tools")),
    );
    let FromPlugin::Reply(reply) = daemon.next().await else {
        panic!("a reply");
    };
    assert_eq!(
        reply.outcome.unwrap_err().code,
        ExportErrorCode::Unavailable
    );
    plugin.log(LogLevel::Info, "hi");
    assert_eq!(
        daemon.next().await,
        FromPlugin::Log(LogLine {
            level: LogLevel::Info,
            message: "hi".into(),
        })
    );
}

#[tokio::test]
async fn calls_fail_once_the_daemon_closes_the_channel() {
    let (plugin, daemon) = connected(lifecycle_answers()).await;
    drop(daemon);
    plugin.closed().await;
    assert!(!plugin.is_open());
    let error = plugin.call("accounts.list", Value::Null).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
}

#[tokio::test]
async fn a_daemon_that_does_not_welcome_is_reported() {
    let (plugin_side, daemon_side) = tokio::io::duplex(1 << 16);
    let (plugin_reader, plugin_writer) = tokio::io::split(plugin_side);
    let (daemon_reader, daemon_writer) = tokio::io::split(daemon_side);
    let connecting = tokio::spawn(FakePlugin::connect(
        plugin_reader,
        plugin_writer,
        hello("weather"),
        lifecycle_answers(),
    ));
    let mut frames = FramedRead::new(daemon_reader, FrameCodec::new());
    assert!(frames.next().await.is_some());
    drop(frames);
    drop(daemon_writer);
    assert!(matches!(connecting.await.unwrap(), Err(None)));
}
