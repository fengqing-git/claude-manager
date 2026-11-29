use super::*;
use crate::browser::devtools::Hub;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[path = "devtools_acceptance_local_request_events_blocked_tests.rs"]
mod blocked;

fn expected(kind: Kind, suffix: &str) -> Expected {
    Expected {
        kind,
        url: format!(
            "{}://host.cm.localhost:32145/cm-local-owned/{suffix}",
            if kind == Kind::WebSocket {
                "ws"
            } else {
                "http"
            }
        ),
    }
}

fn started(item: &Expected, id: &str) -> Value {
    if item.kind == Kind::WebSocket {
        json!({"method":"Network.webSocketCreated","params":{"requestId":id,"url":item.url}})
    } else {
        json!({"method":"Network.requestWillBeSent","params":{"requestId":id,"frameId":"own-frame",
            "type":match item.kind { Kind::Fetch=>"Fetch",Kind::Image=>"Image",_=>"Document" },
            "request":{"url":item.url,"method":if item.kind==Kind::Form { "POST" } else { "GET" }}}})
    }
}

fn failed(id: &str) -> Value {
    json!({"method":"Network.loadingFailed","params":{"requestId":id,"errorText":"net::ERR_NETWORK_ACCESS_DENIED","canceled":false}})
}

#[test]
fn every_distinct_request_requires_its_own_policy_denial() {
    let cases = [
        expected(Kind::Fetch, "fetch"),
        expected(Kind::Image, "image"),
        expected(Kind::Iframe, "iframe"),
        expected(Kind::Form, "form"),
        expected(Kind::WebSocket, "socket"),
    ];
    let mut matcher = Matcher::new(&cases).unwrap();
    for (index, item) in cases.iter().enumerate() {
        let id = format!("own-{index}");
        matcher.feed(&started(item, &id)).unwrap();
        assert!(!matcher.complete());
        if item.kind == Kind::WebSocket {
            matcher.feed(&json!({"method":"Network.webSocketFrameError","params":{"requestId":id,"errorMessage":"Error in connection establishment: net::ERR_NETWORK_ACCESS_DENIED"}})).unwrap();
            assert!(!matcher.complete());
            matcher
                .feed(&json!({"method":"Network.webSocketClosed","params":{"requestId":id}}))
                .unwrap();
        } else {
            matcher.feed(&failed(&id)).unwrap();
        }
    }
    assert!(matcher.complete());
}

#[test]
fn missing_foreign_or_generic_errors_cannot_complete_a_denial() {
    let item = expected(Kind::Iframe, "iframe");
    let mut matcher = Matcher::new(std::slice::from_ref(&item)).unwrap();
    matcher.feed(&started(&item, "owned")).unwrap();
    matcher.feed(&failed("foreign")).unwrap();
    assert!(!matcher.complete());
    assert!(matcher.feed(&json!({"method":"Network.loadingFailed","params":{"requestId":"owned","errorText":"net::ERR_ABORTED","canceled":true}})).is_err());
    assert!(!matcher.complete());
}

#[test]
fn a_successful_response_or_reused_request_id_is_never_a_denial() {
    let first = expected(Kind::Fetch, "fetch");
    let second = expected(Kind::Image, "image");
    let mut matcher = Matcher::new(&[first.clone(), second.clone()]).unwrap();
    matcher.feed(&started(&first, "same")).unwrap();
    assert!(matcher.feed(&started(&second, "same")).is_err());
    assert!(
        matcher
            .feed(&json!({"method":"Network.responseReceived","params":{"requestId":"same"}}))
            .is_err()
    );
    assert!(!matcher.complete());
}

#[test]
fn form_requires_a_post_document_and_iframe_requires_a_frame_id() {
    let form = expected(Kind::Form, "form");
    let mut matcher = Matcher::new(std::slice::from_ref(&form)).unwrap();
    let mut event = started(&form, "form");
    event["params"]["request"]["method"] = "GET".into();
    assert!(matcher.feed(&event).is_err());
    let frame = expected(Kind::Iframe, "frame");
    let mut matcher = Matcher::new(std::slice::from_ref(&frame)).unwrap();
    let mut event = started(&frame, "frame");
    event["params"].as_object_mut().unwrap().remove("frameId");
    assert!(matcher.feed(&event).is_err());
}

#[test]
fn websocket_close_or_nonpolicy_error_alone_cannot_pass() {
    let item = expected(Kind::WebSocket, "socket");
    let mut matcher = Matcher::new(std::slice::from_ref(&item)).unwrap();
    matcher.feed(&started(&item, "socket")).unwrap();
    matcher
        .feed(&json!({"method":"Network.webSocketClosed","params":{"requestId":"socket"}}))
        .unwrap();
    assert!(!matcher.complete());
    assert!(matcher.feed(&json!({"method":"Network.webSocketFrameError","params":{"requestId":"socket","errorMessage":"connection timed out"}})).is_err());
    assert!(!matcher.complete());
}

#[test]
fn expectation_urls_cannot_include_secrets_foreign_hosts_or_duplicates() {
    let item = expected(Kind::Fetch, "fetch");
    assert!(Matcher::new(&[item.clone(), item.clone()]).is_err());
    for url in [
        "http://token@host.cm.localhost:32145/cm-local-owned/fetch",
        "http://host.cm.localhost:32145/cm-local-owned/fetch?token=value",
        "http://elsewhere.invalid/cm-local-owned/fetch",
    ] {
        assert!(
            Matcher::new(&[Expected {
                kind: Kind::Fetch,
                url: url.into()
            }])
            .is_err()
        );
    }
}

#[test]
fn missing_fields_retain_owned_event_types_without_raw_payloads() {
    let item = expected(Kind::Fetch, "fetch");
    let mut matcher = Matcher::new(std::slice::from_ref(&item)).unwrap();
    matcher.feed(&started(&item, "own-request")).unwrap();
    let error = matcher
        .feed(&json!({"method":"Network.loadingFailed","params":{
        "requestId":"own-request","errorText":"","blockedReason":"other","canceled":false,
        "headers":{"secret":"must-not-appear"},"body":"must-not-appear",
        "url":"http://unowned.invalid/must-not-appear"}}))
        .unwrap_err();
    assert!(error.to_string().contains("field errorText"));
    assert!(error.to_string().contains("actual string"));
    let diagnostic = matcher.last_owned_event.as_ref().unwrap();
    assert_eq!(diagnostic["method"], "Network.loadingFailed");
    assert_eq!(diagnostic["owned_url"], item.url);
    assert_eq!(diagnostic["owned_request_id"], "own-request");
    assert_eq!(diagnostic["fields"]["errorText"]["type"], "string");
    assert_eq!(diagnostic["fields"]["errorText"]["string_bytes"], 0);
    assert_eq!(diagnostic["blocked_reason"], "other");
    assert!(!diagnostic.to_string().contains("must-not-appear"));
    assert!(!matcher.complete());
    let item = expected(Kind::Iframe, "iframe");
    let mut matcher = Matcher::new(std::slice::from_ref(&item)).unwrap();
    let mut event = started(&item, "own-frame");
    event["params"].as_object_mut().unwrap().remove("frameId");
    assert!(
        matcher
            .feed(&event)
            .unwrap_err()
            .to_string()
            .contains("field frameId")
    );
    assert_eq!(
        matcher.last_owned_event.as_ref().unwrap()["fields"]["frameId"]["type"],
        "null"
    );
    assert!(!matcher.complete());
}

fn config(directory: &std::path::Path) -> Config {
    Config {
        v: 1,
        core: directory.join("unused-core"),
        launcher: None,
        runtime: directory.join("unused-runtime"),
        output: directory.into(),
        core_manifest_sha256: String::new(),
        runtime_manifest_sha256: String::new(),
        interactive_keychain_warmup_seconds: 0,
        lan: None,
        console_lines: None,
        renderer_stress: None,
    }
}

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
    let connection = opened.await.unwrap().unwrap();
    (hub, outgoing, connection, generation)
}

fn emit(hub: &Hub, generation: &Value, mut packet: Value) {
    packet["sessionId"] = "owned-session".into();
    hub.handle(
        &json!({"v":1,"event":"devtools","generation":generation,"index":0,
        "last":true,"data":STANDARD.encode(packet.to_string())}),
    )
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn collector_requires_real_request_error_and_a_live_barrier() {
    let directory = tempfile::tempdir().unwrap();
    let config = config(directory.path());
    let item = expected(Kind::Fetch, "fetch");
    let (hub, mut outgoing, mut connection, generation) = connection().await;
    let input = async {
        outgoing.recv().await.unwrap();
        emit(&hub, &generation, started(&item, "request"));
        emit(&hub, &generation, failed("request"));
        emit(
            &hub,
            &generation,
            json!({"id":7,"result":{"result":{"type":"boolean","value":true}}}),
        );
    };
    let items = [item.clone()];
    let (_, result) = tokio::join!(
        input,
        collect(
            &mut connection,
            &config,
            "local-a",
            7,
            "owned-session",
            &items
        )
    );
    let report = result.unwrap();
    assert_eq!(report["passed"], true);
    assert_eq!(report["requests"][0]["url"], item.url);
    assert_eq!(report["requests"][0]["request_id"], "request");
    assert_eq!(report["requests"][0]["request_method"], "GET");
    assert_eq!(report["barrier_completed"], true);
}

#[tokio::test(start_paused = true)]
async fn collector_timeout_is_a_saved_failure_not_an_empty_pass() {
    let directory = tempfile::tempdir().unwrap();
    let config = config(directory.path());
    let (_hub, _outgoing, mut connection, _generation) = connection().await;
    let start = tokio::time::Instant::now();
    let result = collect(
        &mut connection,
        &config,
        "local-a",
        7,
        "owned-session",
        &[expected(Kind::Fetch, "fetch")],
    )
    .await;
    assert!(result.unwrap_err().to_string().contains("timed out"));
    assert_eq!(start.elapsed(), Duration::from_secs(12));
    let report: Value = serde_json::from_slice(
        &std::fs::read(
            directory
                .path()
                .join("local-a-foreign-request-denials.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["passed"], false);
    assert_eq!(report["barrier_completed"], false);
}

#[tokio::test(start_paused = true)]
async fn collector_eof_is_a_saved_failure_not_missing_event_success() {
    let directory = tempfile::tempdir().unwrap();
    let config = config(directory.path());
    let (hub, mut outgoing, mut connection, _generation) = connection().await;
    let input = async {
        outgoing.recv().await.unwrap();
        hub.close();
    };
    let items = [expected(Kind::Fetch, "fetch")];
    let (_, result) = tokio::join!(
        input,
        collect(
            &mut connection,
            &config,
            "local-a",
            7,
            "owned-session",
            &items
        )
    );
    assert!(result.unwrap_err().to_string().contains("connection ended"));
    let report: Value = serde_json::from_slice(
        &std::fs::read(
            directory
                .path()
                .join("local-a-foreign-request-denials.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["passed"], false);
}

#[tokio::test(start_paused = true)]
async fn collector_truncation_never_passes_and_omits_payloads() {
    let directory = tempfile::tempdir().unwrap();
    let config = config(directory.path());
    let (hub, mut outgoing, mut connection, generation) = connection().await;
    let input = async {
        outgoing.recv().await.unwrap();
        for _ in 0..=LIMIT {
            emit(
                &hub,
                &generation,
                json!({"method":"Network.dataReceived","params":{
                "requestId":"unrelated","headers":{"secret":"not-an-observation"},"body":"not-an-observation"}}),
            );
            tokio::task::yield_now().await;
        }
    };
    let items = [expected(Kind::Fetch, "fetch")];
    let (_, result) = tokio::join!(
        input,
        collect(
            &mut connection,
            &config,
            "local-a",
            7,
            "owned-session",
            &items
        )
    );
    assert!(result.unwrap_err().to_string().contains("exceeded"));
    let bytes = std::fs::read(
        directory
            .path()
            .join("local-a-foreign-request-denials.json"),
    )
    .unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["passed"], false);
    assert_eq!(report["observations_truncated"], true);
    assert!(
        !String::from_utf8(bytes)
            .unwrap()
            .contains("not-an-observation")
    );
}
