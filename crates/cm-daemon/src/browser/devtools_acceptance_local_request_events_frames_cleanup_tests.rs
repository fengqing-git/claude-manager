use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::super::{Expected, Kind, Matcher};
use super::Frames;
use crate::browser::devtools::{Connection, Hub};

async fn connection() -> (
    Arc<Hub>,
    tokio::sync::mpsc::Receiver<Vec<Vec<u8>>>,
    Connection,
    Value,
) {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let opened = tokio::spawn({
        let hub = Arc::clone(&hub);
        async move { hub.connect().await }
    });
    let attach: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    let generation = attach["generation"].clone();
    hub.handle(&json!({"v":1,"event":"devtools_attached","generation":generation}))
        .unwrap();
    (hub, outgoing, opened.await.unwrap().unwrap(), generation)
}

fn reply(hub: &Hub, generation: &Value, command: &Value) {
    let packet = json!({"id":command["id"],"sessionId":command["sessionId"],"result":{}});
    hub.handle(
        &json!({"v":1,"event":"devtools","generation":generation,"index":0,
        "last":true,"data":STANDARD.encode(packet.to_string())}),
    )
    .unwrap();
}

async fn command(outgoing: &mut tokio::sync::mpsc::Receiver<Vec<Vec<u8>>>) -> Value {
    let outer: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    serde_json::from_slice(&STANDARD.decode(outer["data"].as_str().unwrap()).unwrap()).unwrap()
}

fn setup() -> (Frames, Matcher) {
    let expected = [Expected {
        kind: Kind::Iframe,
        url: "http://host.cm.localhost:32145/cm-local-owned/frame".into(),
    }];
    let mut frames = Frames::new("parent", &expected, 100);
    frames.children.insert("child".into(), "frame".into());
    (frames, Matcher::new(&expected).unwrap())
}

#[tokio::test(start_paused = true)]
async fn failed_collection_resumes_then_detaches_only_its_owned_child() {
    let (hub, mut outgoing, mut conn, generation) = connection().await;
    let (mut frames, mut matcher) = setup();
    let replies = async {
        let resume = command(&mut outgoing).await;
        assert_eq!(resume["method"], "Runtime.runIfWaitingForDebugger");
        assert_eq!(resume["sessionId"], "child");
        reply(&hub, &generation, &resume);
        let detach = command(&mut outgoing).await;
        assert_eq!(detach["method"], "Target.detachFromTarget");
        assert_eq!(detach["sessionId"], "parent");
        assert_eq!(detach["params"]["sessionId"], "child");
        reply(&hub, &generation, &detach);
    };
    let ((), cleaned) = tokio::join!(replies, frames.finish(&mut conn, &mut matcher));
    cleaned.unwrap();
    assert!(frames.resumed.contains("child") && frames.detached.contains("child"));
    assert!(!matcher.complete());
}

#[tokio::test(start_paused = true)]
async fn a_missing_resume_reply_still_attempts_detach_and_remains_failed() {
    let (hub, mut outgoing, mut conn, generation) = connection().await;
    let (mut frames, mut matcher) = setup();
    let replies = async {
        assert_eq!(
            command(&mut outgoing).await["method"],
            "Runtime.runIfWaitingForDebugger"
        );
        let detach = command(&mut outgoing).await;
        assert_eq!(detach["method"], "Target.detachFromTarget");
        reply(&hub, &generation, &detach);
    };
    let ((), cleaned) = tokio::join!(replies, frames.finish(&mut conn, &mut matcher));
    assert!(cleaned.is_err());
    assert!(frames.detached.contains("child"));
    assert!(!matcher.complete());
}
