//! Signing in in the browser (`auth.startWebSignIn`), and the passkeys and linked accounts of
//! whoever is signed in, through the daemon's protocol against the in-process stand-in for the
//! account server. The "browser" is a plain HTTP client: it opens the start address and
//! follows the server's redirect back to the daemon's loopback listener.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::auth::fake::{FakeAccountServer, FakeWebSignIn};
use cm_proto::method;
use cm_proto::{
    AuthState, AuthStatus, ErrorCode, Event, IdentityProvider, PasskeyTarget, StartWebSignIn,
    WebSignIn, WebSignInMethod, WebSignInProblem, WebSignInState,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, fast_timing};
use tempfile::TempDir;
use url::Url;

const TOKEN_PATH: &str = "/v1/auth/app/token";

struct Setup {
    server: FakeAccountServer,
    daemon: TestDaemon,
    client: Client,
}

async fn setup() -> Setup {
    setup_with(membership::quick()).await
}

/// A signed-out daemon that gives the browser as long as `intervals` say, and a server where
/// `EMAIL` is registered.
async fn setup_with(intervals: cm_daemon::Intervals) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon_with_wrapped_secrets(
        TempDir::new().unwrap(),
        std::sync::Arc::new(cm_platform::MemoryStore::new()),
        |secrets| secrets,
        &server,
        intervals,
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    Setup {
        server,
        daemon,
        client,
    }
}

async fn start(client: &Client, method: WebSignInMethod) -> Url {
    let link = client
        .call::<method::AuthStartWebSignIn>(StartWebSignIn { method })
        .await
        .unwrap();
    Url::parse(&link.url).unwrap()
}

fn query(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

/// Where the browser comes back to, from the start address.
fn redirect(url: &Url) -> Url {
    Url::parse(&query(url)["redirect"]).unwrap()
}

/// Opens `url` as a browser does, following redirects; the last page's status and text.
async fn browse(url: &str) -> (u16, String) {
    let browser = reqwest::Client::builder().no_proxy().build().unwrap();
    let response = browser.get(url).send().await.unwrap();
    let status = response.status().as_u16();
    (status, response.text().await.unwrap())
}

/// The daemon's loopback as a browser reaches it, with a query of our own.
async fn come_back(start: &Url, pairs: &[(&str, &str)]) -> (u16, String) {
    let mut url = redirect(start);
    url.query_pairs_mut().extend_pairs(pairs);
    browse(url.as_str()).await
}

async fn status(client: &Client) -> AuthStatus {
    client.call::<method::AuthStatusGet>(()).await.unwrap()
}

/// Waits until the sign-in in the browser stands as `wanted`.
async fn until_web(client: &Client, wanted: Option<WebSignIn>) -> AuthStatus {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let status = status(client).await;
        if status.web_sign_in == wanted {
            return status;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never became {wanted:?}: {status:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn failed(method: WebSignInMethod, problem: WebSignInProblem) -> Option<WebSignIn> {
    Some(WebSignIn {
        method,
        state: WebSignInState::Failed,
        problem: Some(problem),
    })
}

fn waiting(method: WebSignInMethod) -> Option<WebSignIn> {
    Some(WebSignIn {
        method,
        state: WebSignInState::Waiting,
        problem: None,
    })
}

/// Waits until nothing listens at the loopback any more.
async fn until_closed(start: &Url) {
    let back = redirect(start);
    let address = format!("127.0.0.1:{}", back.port().unwrap());
    common::eventually(|| {
        let address = address.clone();
        async move { tokio::net::TcpStream::connect(address).await.is_err() }
    })
    .await;
}

fn exchanges(server: &FakeAccountServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.method == "POST" && request.path == TOKEN_PATH)
        .count()
}

#[tokio::test]
async fn signs_in_once_the_browser_comes_back_with_a_code() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    let mut events = client.subscribe(None).await.unwrap();
    server.set_web_sign_in(FakeWebSignIn::As(EMAIL.into()));
    let url = start(&client, WebSignInMethod::Github).await;

    // The start address is on the server and carries what the contract asks for.
    assert_eq!(url.origin(), server.url().origin());
    assert_eq!(url.path(), "/auth/app");
    let pairs = query(&url);
    assert_eq!(pairs["method"], "github");
    assert_eq!(pairs["challenge"].len(), 43);
    assert_eq!(pairs["state"].len(), 43);
    assert!(["zh-TW", "zh-CN", "en", "ja"].contains(&pairs["lang"].as_str()));
    let back = redirect(&url);
    assert_eq!(
        (back.scheme(), back.host_str(), back.path()),
        ("http", Some("127.0.0.1"), "/callback")
    );
    assert_eq!(
        status(&client).await.web_sign_in,
        waiting(WebSignInMethod::Github)
    );
    common::next_event(&mut events, |event| {
        matches!(event, Event::AuthChanged(status)
            if status.web_sign_in == waiting(WebSignInMethod::Github))
    })
    .await;

    let (code, page) = browse(url.as_str()).await;
    assert_eq!(code, 200, "{page}");
    assert!(page.contains("Claude Manager"));
    let signed_in = until_web(&client, None).await;
    assert_eq!(signed_in.state, AuthState::SignedIn);
    assert_eq!(signed_in.user.unwrap().email, EMAIL);
    assert_eq!(exchanges(&server), 1);
    assert_eq!(server.web_sign_in_codes(), 0);
    // One valid return is all the listener takes.
    until_closed(&url).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_new_person_is_registered_on_the_way() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    server.set_web_sign_in(FakeWebSignIn::As("new@example.com".into()));
    let url = start(&client, WebSignInMethod::Passkey).await;
    assert_eq!(query(&url)["method"], "passkey");
    browse(url.as_str()).await;
    let status = until_web(&client, None).await;
    assert_eq!(status.user.unwrap().email, "new@example.com");
    daemon.stop().await;
}

#[tokio::test]
async fn an_error_from_the_browser_fails_without_signing_in() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    for (error, problem) in [
        ("access_denied", WebSignInProblem::AccessDenied),
        ("no_verified_email", WebSignInProblem::NoVerifiedEmail),
        ("account_banned", WebSignInProblem::AccountBanned),
        ("expired", WebSignInProblem::Expired),
        ("server_error", WebSignInProblem::ServerError),
        ("something_new", WebSignInProblem::ServerError),
    ] {
        server.set_web_sign_in(FakeWebSignIn::Fails(error.into()));
        let url = start(&client, WebSignInMethod::Google).await;
        let (code, page) = browse(url.as_str()).await;
        assert_eq!(code, 200, "{page}");
        let status = until_web(&client, failed(WebSignInMethod::Google, problem)).await;
        assert_eq!(status.state, AuthState::SignedOut);
        until_closed(&url).await;
    }
    assert_eq!(exchanges(&server), 0);

    // A failure stays until it is dismissed.
    let status = client
        .call::<method::AuthCancelWebSignIn>(())
        .await
        .unwrap();
    assert_eq!(status.web_sign_in, None);
    daemon.stop().await;
}

#[tokio::test]
async fn a_return_with_another_state_is_ignored() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    server.set_web_sign_in(FakeWebSignIn::WrongState);
    let url = start(&client, WebSignInMethod::Github).await;
    let (code, _) = browse(url.as_str()).await;
    assert_eq!(code, 400);
    // Neither are other paths, nor a return without any state.
    let mut elsewhere = redirect(&url);
    elsewhere.set_path("/favicon.ico");
    assert_eq!(browse(elsewhere.as_str()).await.0, 404);
    assert_eq!(come_back(&url, &[("code", "x")]).await.0, 400);
    assert_eq!(
        come_back(&url, &[("error", "access_denied"), ("state", "nope")])
            .await
            .0,
        400
    );
    assert_eq!(
        status(&client).await.web_sign_in,
        waiting(WebSignInMethod::Github)
    );
    assert_eq!(exchanges(&server), 0);
    assert_eq!(
        server.web_sign_in_codes(),
        1,
        "the stray code was exchanged"
    );

    // Still listening: the right state is taken.
    let state = query(&url)["state"].clone();
    let (code, _) = come_back(&url, &[("error", "access_denied"), ("state", &state)]).await;
    assert_eq!(code, 200);
    until_web(
        &client,
        failed(WebSignInMethod::Github, WebSignInProblem::AccessDenied),
    )
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_code_the_server_refuses_fails() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    let url = start(&client, WebSignInMethod::Github).await;
    let state = query(&url)["state"].clone();
    let (code, page) = come_back(&url, &[("code", "cmc_made_up"), ("state", &state)]).await;
    assert_eq!(code, 200, "{page}");
    let status = until_web(
        &client,
        failed(WebSignInMethod::Github, WebSignInProblem::InvalidCode),
    )
    .await;
    assert_eq!(status.state, AuthState::SignedOut);
    assert_eq!(exchanges(&server), 1);
    until_closed(&url).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_banned_person_gets_no_session() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    server.set_web_sign_in(FakeWebSignIn::As(EMAIL.into()));
    let url = start(&client, WebSignInMethod::Google).await;
    // Banned between the browser's return and the exchange.
    let (_, location) = {
        let browser = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let response = browser.get(url.as_str()).send().await.unwrap();
        let location = response.headers()["location"].to_str().unwrap().to_owned();
        (response.status(), location)
    };
    server.ban(EMAIL);
    browse(&location).await;
    let status = until_web(
        &client,
        failed(WebSignInMethod::Google, WebSignInProblem::AccountBanned),
    )
    .await;
    assert_eq!(status.state, AuthState::SignedOut);
    daemon.stop().await;
}

#[tokio::test]
async fn cancelling_or_starting_again_stops_listening() {
    let Setup {
        server: _server,
        daemon,
        client,
    } = setup().await;
    let first = start(&client, WebSignInMethod::Github).await;
    let second = start(&client, WebSignInMethod::Google).await;
    assert_ne!(query(&first)["state"], query(&second)["state"]);
    until_closed(&first).await;
    assert_eq!(
        status(&client).await.web_sign_in,
        waiting(WebSignInMethod::Google)
    );

    let status = client
        .call::<method::AuthCancelWebSignIn>(())
        .await
        .unwrap();
    assert_eq!(status.web_sign_in, None);
    assert_eq!(status.state, AuthState::SignedOut);
    until_closed(&second).await;
    daemon.stop().await;
}

#[tokio::test]
async fn gives_up_when_the_browser_never_comes_back() {
    let Setup {
        server: _server,
        daemon,
        client,
    } = setup_with(cm_daemon::Intervals {
        web_sign_in: Duration::from_millis(300),
        ..membership::quick()
    })
    .await;
    let url = start(&client, WebSignInMethod::Passkey).await;
    until_web(
        &client,
        failed(WebSignInMethod::Passkey, WebSignInProblem::TimedOut),
    )
    .await;
    until_closed(&url).await;
    daemon.stop().await;
}

#[tokio::test]
async fn signing_in_with_a_code_ends_the_wait_for_the_browser() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    let url = start(&client, WebSignInMethod::Github).await;
    let status = membership::sign_in(&client, &server, EMAIL).await;
    assert_eq!(status.state, AuthState::SignedIn);
    assert_eq!(status.web_sign_in, None);
    until_closed(&url).await;
    daemon.stop().await;
}

#[tokio::test]
async fn passkeys_and_linked_accounts_of_whoever_is_signed_in() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    let refused = client.call::<method::AuthPasskeys>(()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
    membership::sign_in(&client, &server, EMAIL).await;

    let first = server.add_passkey(EMAIL, "MacBook Pro\n");
    let listed = client.call::<method::AuthPasskeys>(()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, first);
    assert_eq!(listed[0].name, "MacBook Pro");
    assert_eq!(listed[0].last_used_at, None);

    // A new one is added in the browser, on a one-time page of the server's.
    let link = client.call::<method::AuthAddPasskey>(()).await.unwrap();
    let page = Url::parse(&link.url).unwrap();
    assert_eq!(page.origin(), server.url().origin());
    assert_eq!(browse(&link.url).await.0, 200);
    assert_eq!(browse(&link.url).await.0, 400, "the page works once");
    let listed = client.call::<method::AuthPasskeys>(()).await.unwrap();
    assert_eq!(listed.len(), 2);

    client
        .call::<method::AuthRemovePasskey>(PasskeyTarget { id: first.clone() })
        .await
        .unwrap();
    assert_eq!(server.passkey_names(EMAIL), ["Passkey 1"]);
    let gone = client
        .call::<method::AuthRemovePasskey>(PasskeyTarget { id: first })
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let bad = client
        .call::<method::AuthRemovePasskey>(PasskeyTarget { id: "../me".into() })
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::InvalidRequest);

    assert!(
        client
            .call::<method::AuthIdentities>(())
            .await
            .unwrap()
            .is_empty()
    );
    server.link_identity(EMAIL, IdentityProvider::Github, "zoe@users.github.example");
    let identities = client.call::<method::AuthIdentities>(()).await.unwrap();
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0].provider, IdentityProvider::Github);
    assert_eq!(identities[0].email, "zoe@users.github.example");
    daemon.stop().await;
}
