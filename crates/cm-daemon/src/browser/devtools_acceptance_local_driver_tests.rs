use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::browser::devtools::Hub;

#[test]
fn navigation_observations_only_include_credential_free_fixture_urls() {
    for field in ["url", "request", "frame"] {
        let mut params = json!({});
        let url = "http://host.cm.localhost:31419/cm-local-owned/";
        if field == "url" {
            params["url"] = url.into();
        } else {
            params[field] = json!({"url":url});
        }
        let summary =
            summarize_packet(&json!({"method":"Network.requestWillBeSent","params":params}));
        assert_eq!(summary["url"], url);
    }
    for url in [
        "https://example.com/cm-local-owned/",
        "http://host.cm.localhost:31419/another-project/",
        "http://token@host.cm.localhost:31419/cm-local-owned/",
        "http://host.cm.localhost:31419/cm-local-owned/?secret=fixture",
        "http://host.cm.localhost:31419/cm-local-owned/#secret",
        "data:text/plain,not-an-observation",
    ] {
        let summary = summarize_packet(&json!({"method":"Network.requestWillBeSent",
            "params":{"request":{"url":url,"headers":{"secret":"fixture"}}}}));
        assert!(summary.get("url").is_none(), "{url}");
        assert!(summary.get("headers").is_none());
    }
    assert_eq!(observation_url("about:blank"), Some("about:blank".into()));
    assert_eq!(
        observation_url("http://trace.cm-local.invalid/"),
        Some("http://trace.cm-local.invalid/".into())
    );
}

#[tokio::test(start_paused = true)]
async fn a_matched_navigation_result_retains_bounded_events_even_with_error_text() {
    let output = tempfile::tempdir().unwrap();
    let config = Config {
        v: 1,
        core: output.path().join("unused-core"),
        launcher: None,
        runtime: output.path().join("unused-runtime"),
        output: output.path().to_owned(),
        core_manifest_sha256: String::new(),
        runtime_manifest_sha256: String::new(),
        interactive_keychain_warmup_seconds: 0,
        lan: None,
        console_lines: None,
        renderer_stress: None,
    };
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let opened = tokio::spawn({
        let hub = Arc::clone(&hub);
        async move { hub.connect().await }
    });
    let attach: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    let generation = &attach["generation"];
    hub.handle(&json!({"v":1,"event":"devtools_attached","generation":generation}))
        .unwrap();
    let mut connection = opened.await.unwrap().unwrap();
    let receiving = async {
        outgoing.recv().await.unwrap();
        for index in 0..140 {
            let event = json!({"method":"Network.loadingFailed","sessionId":"owned-session",
                "params":{"requestId":index.to_string(),"errorText":"ERR_NETWORK_ACCESS_DENIED",
                    "canceled":true,"headers":{"secret":"not-an-observation"},"body":"not-an-observation"}});
            hub.handle(
                &json!({"v":1,"event":"devtools","generation":generation,"index":0,
                "last":true,"data":STANDARD.encode(event.to_string())}),
            )
            .unwrap();
            tokio::task::yield_now().await;
        }
        let response = json!({"id":7,"result":{"frameId":"owned-frame","loaderId":"owned-loader",
            "errorText":"net::ERR_ABORTED"}});
        hub.handle(
            &json!({"v":1,"event":"devtools","generation":generation,"index":0,
            "last":true,"data":STANDARD.encode(response.to_string())}),
        )
        .unwrap();
    };
    let navigate = command(
        &mut connection,
        &config,
        "local-b-unpermitted-account",
        7,
        "Page.navigate",
        json!({"url":"http://host.cm.localhost:1234/cm-local-owned/"}),
        Some("owned-session"),
    );
    let (_, response) = tokio::join!(receiving, navigate);
    let response = response.unwrap();
    assert_eq!(response["result"]["errorText"], "net::ERR_ABORTED");
    let bytes = std::fs::read(
        output
            .path()
            .join("local-b-unpermitted-account-observations.json"),
    )
    .unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved["response_received"], true);
    assert_eq!(saved["response_has_protocol_error"], false);
    assert_eq!(saved["response_has_error_text"], true);
    assert_eq!(saved["other_packets"], 140);
    assert_eq!(saved["observed"].as_array().unwrap().len(), 128);
    assert_eq!(saved["observations_truncated"], true);
    assert_eq!(saved["observed"][0]["method"], "Network.loadingFailed");
    assert_eq!(
        saved["observed"][0]["errorText"],
        "ERR_NETWORK_ACCESS_DENIED"
    );
    assert!(
        !String::from_utf8(bytes)
            .unwrap()
            .contains("not-an-observation")
    );
    let raw: Value = serde_json::from_slice(
        &std::fs::read(output.path().join("local-b-unpermitted-account.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw, response);
    assert!(
        !output
            .path()
            .join("local-b-unpermitted-account-failure.json")
            .exists()
    );
}

#[tokio::test(start_paused = true)]
async fn a_missing_navigation_reply_keeps_the_exact_step_and_bounded_events() {
    let output = tempfile::tempdir().unwrap();
    let config = Config {
        v: 1,
        core: output.path().join("unused-core"),
        launcher: None,
        runtime: output.path().join("unused-runtime"),
        output: output.path().to_owned(),
        core_manifest_sha256: String::new(),
        runtime_manifest_sha256: String::new(),
        interactive_keychain_warmup_seconds: 0,
        lan: None,
        console_lines: None,
        renderer_stress: None,
    };
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let opened = tokio::spawn({
        let hub = Arc::clone(&hub);
        async move { hub.connect().await }
    });
    let attach: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    let generation = &attach["generation"];
    hub.handle(&json!({"v":1,"event":"devtools_attached","generation":generation}))
        .unwrap();
    let mut connection = opened.await.unwrap().unwrap();
    let receiving = async {
        outgoing.recv().await.unwrap();
        for index in 0..140 {
            let packet = json!({"method":"Network.loadingFailed","sessionId":"owned-session",
                "params":{"requestId":index.to_string(),"errorText":"ERR_NETWORK_ACCESS_DENIED",
                    "canceled":true,"headers":{"secret":"not-an-observation"},"body":"not-an-observation"}});
            hub.handle(
                &json!({"v":1,"event":"devtools","generation":generation,"index":0,
                "last":true,"data":STANDARD.encode(packet.to_string())}),
            )
            .unwrap();
            tokio::task::yield_now().await;
        }
    };
    let navigate = command(
        &mut connection,
        &config,
        "local-a-host-initial",
        6,
        "Page.navigate",
        json!({"url":"http://host.cm.localhost:1234/owned/"}),
        Some("owned-session"),
    );
    let (_, response) = tokio::join!(receiving, navigate);
    let error = response.unwrap_err().to_string();
    assert!(error.contains("local-a-host-initial (Page.navigate, id=6)"));
    assert!(error.contains("deadline has elapsed"));
    let request: Value = serde_json::from_slice(
        &std::fs::read(output.path().join("local-a-host-initial-request.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(request["has_session"], true);
    assert!(request.get("params").is_none());
    let bytes = std::fs::read(output.path().join("local-a-host-initial-failure.json")).unwrap();
    let failure: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(failure["other_packets"], 140);
    assert_eq!(failure["deadline_seconds"], 15);
    assert_eq!(failure["observed"].as_array().unwrap().len(), 128);
    assert_eq!(failure["observations_truncated"], true);
    assert_eq!(failure["observed"][0]["method"], "Network.loadingFailed");
    assert!(
        !String::from_utf8(bytes)
            .unwrap()
            .contains("not-an-observation")
    );
    assert!(!output.path().join("local-a-host-initial.json").exists());
}

#[cfg(target_os = "macos")]
#[tokio::test(start_paused = true)]
async fn the_opt_in_warmup_limit_does_not_change_the_next_command_deadline() {
    let output = tempfile::tempdir().unwrap();
    let config = Config {
        v: 1,
        core: output.path().join("unused-core"),
        launcher: None,
        runtime: output.path().join("unused-runtime"),
        output: output.path().to_owned(),
        core_manifest_sha256: String::new(),
        runtime_manifest_sha256: String::new(),
        interactive_keychain_warmup_seconds: 180,
        lan: None,
        console_lines: None,
        renderer_stress: None,
    };
    let (hub, mut outgoing) = Hub::new(CancellationToken::new());
    let opened = tokio::spawn({
        let hub = Arc::clone(&hub);
        async move { hub.connect().await }
    });
    let attach: Value = serde_json::from_slice(&outgoing.recv().await.unwrap()[0]).unwrap();
    let generation = &attach["generation"];
    hub.handle(&json!({"v":1,"event":"devtools_attached","generation":generation}))
        .unwrap();
    let mut connection = opened.await.unwrap().unwrap();
    let delayed = async {
        outgoing.recv().await.unwrap();
        tokio::time::sleep(Duration::from_secs(20)).await;
        hub.handle(&json!({"v":1,"event":"devtools","generation":generation,"index":0,"last":true,
            "data":STANDARD.encode(json!({"id":1,"result":{"frameId":"owned-frame"}}).to_string())}))
            .unwrap();
    };
    let start = tokio::time::Instant::now();
    let warmup = command_bounded(
        &mut connection,
        &config,
        "local-a-interactive-keychain-warmup",
        command_message(
            1,
            "Page.navigate",
            json!({"url":"http://host.cm.localhost:31419/cm-local-owned/interactive-keychain-warmup"}),
            Some("owned-session"),
        ),
        config.keychain_warmup_limit().unwrap().unwrap(),
    );
    let (_, reply) = tokio::join!(delayed, warmup);
    assert_eq!(reply.unwrap()["result"]["frameId"], "owned-frame");
    assert_eq!(start.elapsed(), Duration::from_secs(20));
    assert!(!output.path().join("local-services-receipt.json").exists());
    let start = tokio::time::Instant::now();
    let response = command(
        &mut connection,
        &config,
        "local-a-host-initial",
        2,
        "Page.navigate",
        json!({"url":"http://host.cm.localhost:31419/cm-local-owned/"}),
        Some("owned-session"),
    )
    .await;
    assert!(
        response
            .unwrap_err()
            .to_string()
            .contains("local-a-host-initial")
    );
    assert_eq!(start.elapsed(), Duration::from_secs(15));
    let failure: Value = serde_json::from_slice(
        &std::fs::read(output.path().join("local-a-host-initial-failure.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(failure["deadline_seconds"], 15);

    let start = tokio::time::Instant::now();
    let expired = command_bounded(
        &mut connection,
        &config,
        "local-a-interactive-keychain-warmup-expired",
        command_message(3, "Page.navigate", json!({}), Some("owned-session")),
        config.keychain_warmup_limit().unwrap().unwrap(),
    )
    .await;
    assert!(
        expired
            .unwrap_err()
            .to_string()
            .contains("local-a-interactive-keychain-warmup-expired")
    );
    assert_eq!(start.elapsed(), Duration::from_secs(180));
    let failure: Value = serde_json::from_slice(
        &std::fs::read(
            output
                .path()
                .join("local-a-interactive-keychain-warmup-expired-failure.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(failure["deadline_seconds"], 180);
    assert!(
        !output
            .path()
            .join("local-a-interactive-keychain-warmup-expired.json")
            .exists()
    );
    assert!(!output.path().join("local-services-receipt.json").exists());
}
