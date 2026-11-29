//! A hidden proxy that fails: starting its account and checking it give the usual errors,
//! naming the proxy only by its neutral name, never by its address, port or user name, in
//! the message, the parameters or the log. A file of its own, because the log subscriber is
//! process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use cm_instance::testing::MockSocks;
use cm_proto::{ApiError, ErrorCode, ProxyTarget, StartInstance, method};
use common::real::RealDaemon;

const USER: &str = "hidden-errors-user";
const PASSWORD: &str = "hidden-errors-pass";

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn secret(port: u16) -> String {
    format!(r#"{{"host":"127.0.0.1","port":{port},"username":"{USER}","password":"{PASSWORD}"}}"#)
}

fn assert_hidden(error: &ApiError, port: u16) {
    let shown = format!("{} {:?}", error.message, error.params);
    for secret in [
        "127.0.0.1".to_owned(),
        format!(":{port}"),
        port.to_string(),
        USER.to_owned(),
        PASSWORD.to_owned(),
    ] {
        assert!(!shown.contains(&secret), "{secret} shows in {shown}");
    }
    if let Some(proxy) = error.param("proxy") {
        assert!(proxy.starts_with("managed-"), "{proxy}");
    }
}

/// Starts the account and checks its proxy; both fail with `expected`.
async fn fails_quietly(secret: &str, port: u16, expected: ErrorCode) {
    let (daemon, account) = RealDaemon::start_with_hidden_proxy("Work", secret).await;
    let client = daemon.client().await;
    let view = client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: account.id.to_string(),
        })
        .await
        .unwrap();
    assert!(view.proxy_hidden);
    let started = client
        .call::<method::InstanceStart>(StartInstance {
            instance: account.id.to_string(),
            wait: true,
        })
        .await
        .unwrap_err();
    assert_eq!(started.code, expected, "{started:?}");
    assert_hidden(&started, port);
    let checked = client
        .call::<method::ProxyTest>(ProxyTarget {
            id: account.proxy_id.unwrap(),
        })
        .await
        .unwrap_err();
    assert!(
        matches!(
            checked.code,
            ErrorCode::ProxyUnreachable | ErrorCode::ProxyAuthFailed | ErrorCode::ProxyTimeout
        ),
        "{checked:?}"
    );
    assert_hidden(&checked, port);
    let status = client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: account.id.to_string(),
        })
        .await
        .unwrap()
        .status;
    let status = serde_json::to_string(&status).unwrap();
    assert!(!status.contains(&format!(":{port}")), "{status}");
    assert!(!status.contains(USER), "{status}");
    daemon.stop().await;
}

#[tokio::test]
async fn failing_hidden_proxies_never_show_where_they_are() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=trace,cm_instance=trace,cm_netstack=trace")
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .without_time()
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    // Nothing listens there any more.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    fails_quietly(&secret(port), port, ErrorCode::ProxyUnreachable).await;

    // It answers, but refuses the stored user name and password.
    let socks = MockSocks::with_credentials("someone-else", "other-password").await;
    let port = socks.address().port();
    fails_quietly(&secret(port), port, ErrorCode::ProxyAuthFailed).await;

    let log = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    for secret in [USER, PASSWORD] {
        assert!(!log.contains(secret), "the log shows {secret}");
    }
    assert!(log.contains("a proxy check failed"), "the log is captured");
}
