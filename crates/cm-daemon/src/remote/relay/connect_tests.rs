use std::time::Duration;

use super::*;
use crate::remote::testing::relay::{self, Answer};

fn url() -> Url {
    relay_url(&Url::parse("http://127.0.0.1:58080").unwrap()).unwrap()
}

#[test]
fn the_relay_lives_on_the_account_servers_origin() {
    let secure = relay_url(&Url::parse("https://example.com/").unwrap()).unwrap();
    assert_eq!(secure.as_str(), "wss://example.com/v1/relay");
    assert_eq!(url().as_str(), "ws://127.0.0.1:58080/v1/relay");
    assert!(relay_url(&Url::parse("ftp://example.com").unwrap()).is_none());
}

#[tokio::test(start_paused = true)]
async fn the_upgrade_carries_the_token_the_protocol_and_the_device() {
    let (transport, mut fake) = relay::pair();
    let token = Zeroizing::new("token-1".to_owned());
    let connecting = tokio::spawn(async move {
        let credentials = Credentials {
            token: &token,
            device: "c0c0c0c0-c0c0-c0c0-c0c0-c0c0c0c0c0c0",
        };
        connect(&transport, &url(), credentials).await.map(drop)
    });
    assert!(fake.accept().await.is_some());
    connecting.await.unwrap().unwrap();
    let upgrade = &fake.upgrades()[0];
    assert_eq!(upgrade.authorization.as_deref(), Some("Bearer token-1"));
    assert_eq!(upgrade.protocol.as_deref(), Some(PROTOCOL));
    assert_eq!(
        upgrade.device.as_deref(),
        Some("c0c0c0c0-c0c0-c0c0-c0c0-c0c0c0c0c0c0")
    );
}

#[tokio::test(start_paused = true)]
async fn a_refusal_brings_the_servers_code_and_wait() {
    for (answer, status, code, wait) in [
        (
            Answer::Refuse {
                status: 429,
                code: "rate_limited",
                retry_after: Some(42),
            },
            429,
            "rate_limited",
            Some(42),
        ),
        (
            Answer::Refuse {
                status: 401,
                code: "session_revoked",
                retry_after: None,
            },
            401,
            "session_revoked",
            None,
        ),
    ] {
        let (transport, mut fake) = relay::pair();
        fake.answer_next(answer);
        let connecting = tokio::spawn(async move {
            let token = Zeroizing::new("token".to_owned());
            let credentials = Credentials {
                token: &token,
                device: "d",
            };
            connect(&transport, &url(), credentials).await.map(drop)
        });
        assert!(fake.accept().await.is_none());
        let error = connecting.await.unwrap().unwrap_err();
        let ConnectError::Refused {
            status: got,
            code: got_code,
            retry_after,
        } = error
        else {
            panic!("refused: {error:?}");
        };
        assert_eq!(got, status);
        assert_eq!(got_code.as_deref(), Some(code));
        assert_eq!(retry_after, wait.map(Duration::from_secs));
    }
}

#[tokio::test(start_paused = true)]
async fn a_handshake_cut_short_is_a_lost_connection() {
    for answered in [
        b"".as_slice(),
        b"HTTP/1.1 101 Swi",
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n",
    ] {
        let (transport, mut fake) = relay::pair();
        fake.answer_next(Answer::Cut(answered));
        let connecting = tokio::spawn(async move {
            let token = Zeroizing::new("token".to_owned());
            let credentials = Credentials {
                token: &token,
                device: "d",
            };
            connect(&transport, &url(), credentials).await.map(drop)
        });
        assert!(fake.accept().await.is_none());
        let error = connecting.await.unwrap().unwrap_err();
        assert!(matches!(error, ConnectError::Unreachable(_)), "{error:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_dial_times_out() {
    let (transport, _fake) = relay::pair();
    let token = Zeroizing::new("token".to_owned());
    let credentials = Credentials {
        token: &token,
        device: "d",
    };
    let error = connect(&transport, &url(), credentials)
        .await
        .map(drop)
        .unwrap_err();
    assert!(matches!(error, ConnectError::Unreachable(_)), "{error:?}");
}
