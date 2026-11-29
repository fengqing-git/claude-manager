use super::*;
use std::os::unix::net::UnixStream;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn transport() -> (
    Cdp,
    BufReader<tokio::net::UnixStream>,
    tokio::net::UnixStream,
) {
    let (read, server_write) = UnixStream::pair().unwrap();
    let (write, server_read) = UnixStream::pair().unwrap();
    server_read.set_nonblocking(true).unwrap();
    server_write.set_nonblocking(true).unwrap();
    (
        Cdp::new(read, write),
        BufReader::new(tokio::net::UnixStream::from_std(server_read).unwrap()),
        tokio::net::UnixStream::from_std(server_write).unwrap(),
    )
}

async fn command(
    reader: &mut BufReader<tokio::net::UnixStream>,
    writer: &mut tokio::net::UnixStream,
    method: &str,
    session: Option<&str>,
    fail: bool,
) -> Value {
    let mut bytes = Vec::new();
    assert!(reader.read_until(0, &mut bytes).await.unwrap() > 0);
    bytes.pop();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["method"], method);
    assert_eq!(value["sessionId"].as_str(), session);
    let response = if fail {
        json!({"id":value["id"],"error":{"code":-32000,"message":"dedicated target rejected"}})
    } else {
        json!({"id":value["id"],"result":{}})
    };
    let mut response = serde_json::to_vec(&response).unwrap();
    response.push(0);
    writer.write_all(&response).await.unwrap();
    value
}

fn interceptor() -> Interceptor {
    Interceptor {
        rules: vec![Rule::new(
            "https://example.org/?cm_fingerprint=owned".into(),
            "text/html; charset=utf-8",
            vec![0],
            1,
        )],
    }
}

#[tokio::test]
async fn existing_page_gets_its_own_fetch_enable_and_factory_refresh() {
    let (mut cdp, mut reader, mut writer) = transport();
    let fixture = interceptor();
    let server = async {
        let browser = command(&mut reader, &mut writer, "Fetch.enable", None, false).await;
        let page = command(
            &mut reader,
            &mut writer,
            "Fetch.enable",
            Some("main"),
            false,
        )
        .await;
        assert_eq!(browser["params"], page["params"]);
        assert_eq!(
            page["params"]["patterns"][0]["urlPattern"],
            "https://example.org/\\?cm_fingerprint=owned"
        );
        command(&mut reader, &mut writer, "Fetch.disable", None, false).await;
        command(
            &mut reader,
            &mut writer,
            "Fetch.disable",
            Some("main"),
            false,
        )
        .await;
    };
    let client = async {
        fixture.enable(&mut cdp, "main").await.unwrap();
        disable(&mut cdp, "main").await.unwrap();
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn failed_page_enable_cleans_up_both_target_scopes() {
    let (mut cdp, mut reader, mut writer) = transport();
    let fixture = interceptor();
    let server = async {
        command(&mut reader, &mut writer, "Fetch.enable", None, false).await;
        command(&mut reader, &mut writer, "Fetch.enable", Some("main"), true).await;
        command(&mut reader, &mut writer, "Fetch.disable", None, false).await;
        command(
            &mut reader,
            &mut writer,
            "Fetch.disable",
            Some("main"),
            false,
        )
        .await;
    };
    let client = async {
        assert!(fixture.enable(&mut cdp, "main").await.is_err());
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn page_cleanup_runs_even_if_browser_cleanup_fails() {
    let (mut cdp, mut reader, mut writer) = transport();
    let server = async {
        command(&mut reader, &mut writer, "Fetch.disable", None, true).await;
        command(
            &mut reader,
            &mut writer,
            "Fetch.disable",
            Some("main"),
            false,
        )
        .await;
    };
    let client = async {
        assert!(disable(&mut cdp, "main").await.is_err());
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn failed_browser_enable_also_attempts_both_scope_cleanups() {
    let (mut cdp, mut reader, mut writer) = transport();
    let fixture = interceptor();
    let server = async {
        command(&mut reader, &mut writer, "Fetch.enable", None, true).await;
        command(&mut reader, &mut writer, "Fetch.disable", None, false).await;
        command(
            &mut reader,
            &mut writer,
            "Fetch.disable",
            Some("main"),
            false,
        )
        .await;
    };
    let client = async {
        assert!(fixture.enable(&mut cdp, "main").await.is_err());
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn paused_page_request_is_fulfilled_on_its_actual_session() {
    let (mut cdp, mut reader, mut writer) = transport();
    let mut fixture = interceptor();
    let server = async {
        let mut bytes = Vec::new();
        reader.read_until(0, &mut bytes).await.unwrap();
        bytes.pop();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let event = json!({"method":"Fetch.requestPaused","sessionId":"main","params":{
            "requestId":"owned-request","request":{"url":"https://example.org/?cm_fingerprint=owned","method":"GET"}}});
        let mut event = serde_json::to_vec(&event).unwrap();
        event.push(0);
        writer.write_all(&event).await.unwrap();
        let mut response = serde_json::to_vec(&json!({"id":value["id"],"result":{}})).unwrap();
        response.push(0);
        writer.write_all(&response).await.unwrap();
        let fulfilled = command(
            &mut reader,
            &mut writer,
            "Fetch.fulfillRequest",
            Some("main"),
            false,
        )
        .await;
        assert_eq!(fulfilled["params"]["requestId"], "owned-request");
        assert_eq!(fulfilled["params"]["responseCode"], 200);
    };
    let client = async {
        cdp.call("Target.getTargets", json!({}), None)
            .await
            .unwrap();
        fixture.drain(&mut cdp).await.unwrap();
        assert_eq!(
            fixture.count("https://example.org/?cm_fingerprint=owned"),
            1
        );
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}
