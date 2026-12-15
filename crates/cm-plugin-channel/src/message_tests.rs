use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::error::{ErrorCode, ExportErrorCode};

fn payload(frame: &Frame) -> Value {
    serde_json::from_slice(&frame.payload).unwrap()
}

fn frame_of(tag: Tag, value: Value) -> Frame {
    Frame::new(tag, serde_json::to_vec(&value).unwrap())
}

#[test]
fn the_plugins_messages_have_these_shapes() {
    let cases = [
        (
            FromPlugin::Hello(Hello {
                protocol: PROTOCOL,
                plugin: "weather".into(),
                version: "1.2.0".into(),
                kind: PluginKind::Wasm,
                extensions: Vec::new(),
            }),
            Tag::Hello,
            json!({"protocol": 1, "plugin": "weather", "version": "1.2.0", "kind": "wasm",
                   "extensions": []}),
        ),
        (
            FromPlugin::Call(Call {
                id: 7,
                api: "accounts.get".into(),
                params: json!({"instance": "claude2"}),
                account: None,
            }),
            Tag::Call,
            json!({"id": 7, "api": "accounts.get", "params": {"instance": "claude2"}}),
        ),
        (
            FromPlugin::Subscribe(Subscribe {
                id: 8,
                events: vec!["instance.changed".into()],
            }),
            Tag::Subscribe,
            json!({"id": 8, "events": ["instance.changed"]}),
        ),
        (
            FromPlugin::Unsubscribe(Unsubscribe {
                subscription: 8,
                reason: None,
            }),
            Tag::Unsubscribe,
            json!({"subscription": 8}),
        ),
        (
            FromPlugin::Reply(Reply::new(3, Ok(Value::Null))),
            Tag::Reply,
            json!({"id": 3, "ok": null}),
        ),
        (
            FromPlugin::Reply(Reply::new(
                4,
                Err(ExportError::new(ExportErrorCode::Failed, "no city")),
            )),
            Tag::Reply,
            json!({"id": 4, "error": {"code": "failed", "message": "no city"}}),
        ),
        (
            FromPlugin::Log(LogLine {
                level: LogLevel::Warn,
                message: "slow".into(),
            }),
            Tag::Log,
            json!({"level": "warn", "message": "slow"}),
        ),
    ];
    for (message, tag, shape) in cases {
        let frame = message.to_frame().unwrap();
        assert_eq!(frame.tag, tag as u8);
        assert_eq!(payload(&frame), shape);
        assert_eq!(FromPlugin::from_frame(&frame).unwrap(), message);
    }
}

#[test]
fn the_daemons_messages_have_these_shapes() {
    let cases = [
        (
            FromDaemon::Welcome(Welcome {
                protocol: PROTOCOL,
                extensions: Vec::new(),
            }),
            Tag::Hello,
            json!({"protocol": 1, "extensions": []}),
        ),
        (
            FromDaemon::Result(CallResult::new(7, Ok(json!([{"id": "a"}])))),
            Tag::Result,
            json!({"id": 7, "ok": [{"id": "a"}]}),
        ),
        (
            FromDaemon::Result(CallResult::new(
                9,
                Err(ApiError::denied("not granted accounts.read")),
            )),
            Tag::Result,
            json!({"id": 9, "error": {"code": "denied", "message": "not granted accounts.read"}}),
        ),
        (
            FromDaemon::Unsubscribe(Unsubscribe {
                subscription: 8,
                reason: Some(EndReason::Lagged),
            }),
            Tag::Unsubscribe,
            json!({"subscription": 8, "reason": "lagged"}),
        ),
        (
            FromDaemon::Event(EventMessage {
                subscription: 8,
                name: "instance.removed".into(),
                account: Some("0b8c".into()),
                json: "{\"id\":\"0b8c\"}".into(),
            }),
            Tag::Event,
            json!({"subscription": 8, "name": "instance.removed", "account": "0b8c",
                   "json": "{\"id\":\"0b8c\"}"}),
        ),
        (
            FromDaemon::Invoke(Invoke {
                id: 1,
                export: "lifecycle.start".into(),
                args: json!({"config": "{}"}),
            }),
            Tag::Invoke,
            json!({"id": 1, "export": "lifecycle.start", "args": {"config": "{}"}}),
        ),
    ];
    for (message, tag, shape) in cases {
        let frame = message.to_frame().unwrap();
        assert_eq!(frame.tag, tag as u8);
        assert_eq!(payload(&frame), shape);
        assert_eq!(FromDaemon::from_frame(&frame).unwrap(), message);
    }
}

#[test]
fn what_one_side_leaves_out_has_its_default() {
    let call =
        FromPlugin::from_frame(&frame_of(Tag::Call, json!({"id": 1, "api": "prefs.get"}))).unwrap();
    assert_eq!(
        call,
        FromPlugin::Call(Call {
            id: 1,
            api: "prefs.get".into(),
            params: Value::Null,
            account: None,
        })
    );
    let hello = FromPlugin::from_frame(&frame_of(
        Tag::Hello,
        json!({"protocol": 1, "plugin": "p", "version": "1.0.0", "kind": "native",
               "later": true}),
    ))
    .unwrap();
    let FromPlugin::Hello(hello) = hello else {
        panic!("a hello");
    };
    assert_eq!(hello.kind, PluginKind::Native);
    assert!(hello.extensions.is_empty());
    let ended = FromDaemon::from_frame(&frame_of(
        Tag::Unsubscribe,
        json!({"subscription": 2, "reason": "somethingNew"}),
    ))
    .unwrap();
    assert_eq!(
        ended,
        FromDaemon::Unsubscribe(Unsubscribe {
            subscription: 2,
            reason: Some(EndReason::Other),
        })
    );
}

#[test]
fn an_answer_has_ok_or_error_and_never_both() {
    let both = frame_of(
        Tag::Result,
        json!({"id": 1, "ok": 1, "error": {"code": "internal", "message": "x"}}),
    );
    assert!(matches!(
        FromDaemon::from_frame(&both),
        Err(MessageError::Json {
            tag: Tag::Result,
            ..
        })
    ));
    let neither = frame_of(Tag::Reply, json!({"id": 1}));
    assert!(FromPlugin::from_frame(&neither).is_err());
    let error = FromDaemon::from_frame(&frame_of(
        Tag::Result,
        json!({"id": 5, "error": {"code": "rate-limited", "message": "slow down",
                                  "retryAfterMs": 250}}),
    ))
    .unwrap();
    let FromDaemon::Result(CallResult {
        id: 5,
        outcome: Err(error),
    }) = error
    else {
        panic!("a failed result");
    };
    assert_eq!(
        (error.code, error.retry_after_ms),
        (ErrorCode::RateLimited, Some(250))
    );
}

#[test]
fn each_side_refuses_the_others_frames_and_unknown_tags() {
    let call = frame_of(Tag::Call, json!({"id": 1, "api": "a.b"}));
    assert!(matches!(
        FromDaemon::from_frame(&call),
        Err(MessageError::WrongDirection(Tag::Call))
    ));
    let event = frame_of(
        Tag::Event,
        json!({"subscription": 1, "name": "a", "json": "null"}),
    );
    assert!(matches!(
        FromPlugin::from_frame(&event),
        Err(MessageError::WrongDirection(Tag::Event))
    ));
    let unknown = Frame {
        tag: 0x0a,
        payload: bytes::Bytes::from_static(b"{}"),
    };
    assert!(matches!(
        FromPlugin::from_frame(&unknown),
        Err(MessageError::UnknownTag(0x0a))
    ));
    assert!(matches!(
        FromDaemon::from_frame(&unknown),
        Err(MessageError::UnknownTag(0x0a))
    ));
}

#[test]
fn extension_frames_pass_as_they_came() {
    for tag in [0x40, 0x4f] {
        let frame = Frame {
            tag,
            payload: bytes::Bytes::from_static(b"\x00raw"),
        };
        assert_eq!(
            FromPlugin::from_frame(&frame).unwrap(),
            FromPlugin::Extension(frame.clone())
        );
        assert_eq!(
            FromDaemon::from_frame(&frame).unwrap(),
            FromDaemon::Extension(frame.clone())
        );
        assert_eq!(
            FromPlugin::Extension(frame.clone()).to_frame().unwrap(),
            frame
        );
    }
    let outside = Frame {
        tag: 0x50,
        payload: bytes::Bytes::new(),
    };
    assert!(FromPlugin::from_frame(&outside).is_err());
}
