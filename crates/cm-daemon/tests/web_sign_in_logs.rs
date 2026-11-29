//! A sign-in in the browser, with every log line of the daemon captured: the state, the
//! challenge, the code and the tokens never appear. A file of its own, because the log
//! subscriber is process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use cm_daemon::auth::fake::{FakeAccountServer, FakeWebSignIn};
use cm_proto::method;
use cm_proto::{AuthState, StartWebSignIn, WebSignInMethod};
use common::fast_timing;
use common::membership::{self, EMAIL};
use url::Url;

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

#[tokio::test]
async fn codes_states_and_tokens_never_reach_the_log() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=trace,cm_client=trace")
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_web_sign_in(FakeWebSignIn::As(EMAIL.into()));
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    let link = client
        .call::<method::AuthStartWebSignIn>(StartWebSignIn {
            method: WebSignInMethod::Github,
        })
        .await
        .unwrap();
    let start = Url::parse(&link.url).unwrap();
    let browser = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let answer = browser.get(start.as_str()).send().await.unwrap();
    let back = Url::parse(answer.headers()["location"].to_str().unwrap()).unwrap();
    let code = back
        .query_pairs()
        .find(|(key, _)| key == "code")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(
        browser.get(back.as_str()).send().await.unwrap().status(),
        200
    );
    common::eventually(|| async {
        client
            .call::<method::AuthStatusGet>(())
            .await
            .unwrap()
            .state
            == AuthState::SignedIn
    })
    .await;
    daemon.stop().await;

    let logs = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    assert!(logs.contains("signing in in the browser"), "{logs}");
    assert!(
        logs.contains("signed in to Claude Manager in the browser"),
        "{logs}"
    );
    let pairs: std::collections::HashMap<String, String> =
        start.query_pairs().into_owned().collect();
    for secret in [&pairs["state"], &pairs["challenge"], &code] {
        assert!(
            !logs.contains(secret.as_str()),
            "the log shows {secret}:\n{logs}"
        );
    }
    for token_prefix in ["cma_", "cmr_", "cmc_"] {
        assert!(
            !logs.contains(token_prefix),
            "the log shows a {token_prefix} token:\n{logs}"
        );
    }
}
