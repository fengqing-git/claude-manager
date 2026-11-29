use super::*;
use serde_json::json;

async fn attach(hub: &Arc<Hub>, outgoing: &mut mpsc::Receiver<Frames>) -> Connection {
    let opened = tokio::spawn({
        let hub = Arc::clone(hub);
        async move { hub.connect().await }
    });
    let frame: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    hub.handle(&json!({"v":1,"event":"devtools_attached","generation":frame["generation"]}))
        .unwrap();
    opened.await.unwrap().unwrap()
}

#[tokio::test]
async fn generations_keep_parallel_connections_and_late_events_separate() {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let mut first = attach(&hub, &mut outgoing).await;
    let mut second = attach(&hub, &mut outgoing).await;
    assert_ne!(first.generation, second.generation);
    let message = json!({"id":7,"result":{"account":"fixture"}});
    let data = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        message.to_string(),
    );
    let event = json!({"v":1,"event":"devtools","generation":second.generation,"index":0,"last":true,"data":data});
    hub.handle(&event).unwrap();
    assert_eq!(second.output.recv().await.unwrap().message, message);
    assert!(first.output.try_recv().is_err());
    let old = first.generation.clone();
    drop(first);
    hub.handle(&json!({"v":1,"event":"devtools_detached","generation":old,"reason":"requested"}))
        .unwrap();
    hub.handle(&event).unwrap();
    assert_eq!(second.output.recv().await.unwrap().message, message);
}

#[tokio::test]
async fn cancelled_browser_closes_every_cdp_receiver() {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let mut connection = attach(&hub, &mut outgoing).await;
    hub.close();
    assert!(connection.output.recv().await.is_none());
}

#[tokio::test]
async fn malformed_generation_never_gets_a_connection() {
    let (hub, _) = Hub::new(CancellationToken::new());
    assert!(
        hub.handle(&json!({"v":1,"event":"devtools_attached","generation":"../other-account"}))
            .is_err()
    );
    assert!(hub.state.lock().unwrap().clients.is_empty());
}

#[tokio::test]
async fn target_discovery_bursts_do_not_disconnect_a_healthy_connection() {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let mut connection = attach(&hub, &mut outgoing).await;
    for index in 0..32 {
        let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD,
            json!({"method":"Target.targetCreated","params":{"targetInfo":{"targetId":index.to_string()}}}).to_string());
        hub.handle(&json!({"v":1,"event":"devtools","generation":connection.generation,"index":0,"last":true,"data":data})).unwrap();
    }
    for index in 0..32 {
        let message = connection.output.recv().await.unwrap().message;
        assert_eq!(
            message["params"]["targetInfo"]["targetId"],
            index.to_string()
        );
    }
    assert!(
        hub.state
            .lock()
            .unwrap()
            .clients
            .contains_key(&connection.generation)
    );
}

fn data(generation: &str, message: &Value) -> Value {
    let data = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        message.to_string(),
    );
    json!({"v":1,"event":"devtools","generation":generation,"index":0,"last":true,"data":data})
}

#[tokio::test]
async fn a_replayed_console_log_waits_for_a_client_that_has_not_read_yet() {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let mut connection = attach(&hub, &mut outgoing).await;
    let line = "x".repeat(200);
    for index in 0..1000 {
        let message = json!({"method":"Runtime.consoleAPICalled","params":{
            "type":"log","args":[{"type":"string","value":format!("message {index} {line}")}]}});
        hub.handle(&data(&connection.generation, &message)).unwrap();
    }
    assert!(
        hub.state
            .lock()
            .unwrap()
            .clients
            .contains_key(&connection.generation)
    );
    for index in 0..1000 {
        let message = connection.output.recv().await.unwrap().message;
        assert_eq!(
            message["params"]["args"][0]["value"],
            format!("message {index} {line}")
        );
    }
    assert!(connection.output.try_recv().is_err());
    assert_eq!(connection.ending(), None);
}

#[tokio::test]
async fn a_client_past_the_byte_budget_is_dropped_with_how_far_behind_it_was() {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let mut connection = attach(&hub, &mut outgoing).await;
    let large =
        json!({"method":"Network.dataReceived","params":{"data":"y".repeat(3 * 1024 * 1024)}});
    let size = large.to_string().len();
    let mut sent = 0;
    while connection.ending().is_none() {
        let frames = super::wire::encode(&connection.generation, &large).unwrap();
        for frame in &frames {
            let mut value: Value = serde_json::from_slice(frame).unwrap();
            value.as_object_mut().unwrap().remove("op");
            value["event"] = json!("devtools");
            hub.handle(&value).unwrap();
        }
        sent += 1;
        assert!(sent < 32, "the budget never ran out");
    }
    let Some(Ending::Overflow { packets, bytes }) = connection.ending() else {
        panic!("expected an overflow, got {:?}", connection.ending());
    };
    assert_eq!(packets, sent - 1);
    assert_eq!(bytes, packets * size);
    let detach: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    assert_eq!(detach["op"], "devtools_detach");
    for _ in 0..packets {
        assert!(connection.output.recv().await.is_some());
    }
    assert!(connection.output.recv().await.is_none());
}

#[tokio::test]
async fn the_browser_detach_reason_is_kept_for_the_log() {
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let mut limited = attach(&hub, &mut outgoing).await;
    let mut odd = attach(&hub, &mut outgoing).await;
    let mut closed = attach(&hub, &mut outgoing).await;
    hub.handle(&json!({"v":1,"event":"devtools_detached","generation":limited.generation,"reason":"limit"}))
        .unwrap();
    hub.handle(&json!({"v":1,"event":"devtools_error","generation":odd.generation,"reason":"Not A Word\n"}))
        .unwrap();
    assert!(limited.output.recv().await.is_none());
    assert!(odd.output.recv().await.is_none());
    let Some(Ending::Detached(reason)) = limited.ending() else {
        panic!("expected a detach");
    };
    assert_eq!(reason.as_str(), "limit");
    let Some(Ending::Detached(reason)) = odd.ending() else {
        panic!("expected a detach");
    };
    assert_eq!(reason.as_str(), "unrecognized");
    hub.close();
    assert!(closed.output.recv().await.is_none());
    assert_eq!(closed.ending(), Some(Ending::Closed));
}
