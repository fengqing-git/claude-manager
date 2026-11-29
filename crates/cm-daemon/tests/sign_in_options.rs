//! Whether sending a code needs Turnstile and which sign-ins in the browser the server offers
//! (`auth.signInOptions`), through the daemon's protocol, against the in-process stand-in for
//! the account server answering as servers of different ages would. Only a clear "no" turns
//! the check off, and only a clear "yes" offers signing in in the browser.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_daemon::auth::fake::{FakeAccountServer, FakeSignInOptions, TURNSTILE_TOKEN};
use cm_proto::method;
use cm_proto::{
    AuthPurpose, AuthState, ErrorCode, SendAuthCode, SignIn, SignInMethods, SignInOptions,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, fast_timing};

const OPTIONS_PATH: &str = "/v1/auth/options";
const CODE_PATH: &str = "/v1/auth/code";

struct Setup {
    server: FakeAccountServer,
    daemon: TestDaemon,
    client: Client,
}

/// A signed-out daemon and a server where `EMAIL` may sign in.
async fn setup() -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    Setup {
        server,
        daemon,
        client,
    }
}

async fn options(client: &Client) -> SignInOptions {
    client.call::<method::AuthSignInOptions>(()).await.unwrap()
}

/// Requests the server saw for `method` and `path`.
fn count(server: &FakeAccountServer, method: &str, path: &str) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.method == method && request.path == path)
        .count()
}

fn login_code(token: &str) -> SendAuthCode {
    SendAuthCode {
        email: EMAIL.into(),
        purpose: AuthPurpose::Login,
        turnstile_token: token.into(),
    }
}

#[tokio::test]
async fn follows_the_servers_switch_and_sends_codes_without_a_token_while_it_is_off() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    assert!(options(&client).await.turnstile);
    // Refused here, as the server would refuse it: only an explicit "off" lets it through.
    let refused = client
        .call::<method::AuthSendCode>(login_code(""))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::TurnstileFailed);
    assert_eq!(count(&server, "POST", CODE_PATH), 0);

    server.set_sign_in_options(FakeSignInOptions::Turnstile(false));
    assert!(!options(&client).await.turnstile);
    client
        .call::<method::AuthSendCode>(login_code(""))
        .await
        .unwrap();
    let code = server.code_for(EMAIL).unwrap();
    let status = client
        .call::<method::AuthLogin>(SignIn {
            email: EMAIL.into(),
            code,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn);
    client.call::<method::AuthLogout>(()).await.unwrap();

    // An administrator switched it back on: the server refuses the empty token, and the daemon
    // stops sending one until the server says "off" again.
    server.set_sign_in_options(FakeSignInOptions::Turnstile(true));
    for _ in 0..2 {
        let refused = client
            .call::<method::AuthSendCode>(login_code(""))
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::TurnstileFailed);
    }
    assert_eq!(count(&server, "POST", CODE_PATH), 2);
    assert!(options(&client).await.turnstile);
    client
        .call::<method::AuthSendCode>(login_code(TURNSTILE_TOKEN))
        .await
        .unwrap();

    // The options need no sign-in, so they are asked for without a token.
    let asked: Vec<_> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == OPTIONS_PATH)
        .collect();
    assert_eq!(asked.len(), 5);
    assert!(
        asked
            .iter()
            .all(|request| request.method == "GET" && !request.authorized)
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_code_without_a_token_asks_the_server_first() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    // The daemon restarted, or the client never asked: it learns the answer itself.
    server.set_sign_in_options(FakeSignInOptions::Turnstile(false));
    client
        .call::<method::AuthSendCode>(login_code(""))
        .await
        .unwrap();
    assert_eq!(count(&server, "GET", OPTIONS_PATH), 1);
    assert!(server.code_for(EMAIL).is_some());
    daemon.stop().await;
}

#[tokio::test]
async fn an_older_server_without_the_switch_keeps_turnstile() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    server.set_sign_in_options(FakeSignInOptions::Missing);
    assert!(options(&client).await.turnstile);
    // Such a server requires a token: an empty one never reaches it.
    let refused = client
        .call::<method::AuthSendCode>(login_code(""))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::TurnstileFailed);
    assert_eq!(count(&server, "POST", CODE_PATH), 0);
    client
        .call::<method::AuthSendCode>(login_code(TURNSTILE_TOKEN))
        .await
        .unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn a_broken_answer_keeps_turnstile() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    server.set_sign_in_options(FakeSignInOptions::Malformed);
    assert!(options(&client).await.turnstile);
    // Neither does a failure in place of the answer turn it off.
    server.set_sign_in_options(FakeSignInOptions::Turnstile(false));
    server.fail_next(OPTIONS_PATH, "internal");
    assert!(options(&client).await.turnstile);
    assert!(!options(&client).await.turnstile);
    daemon.stop().await;
}

#[tokio::test]
async fn an_unreachable_server_keeps_turnstile() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    server.set_sign_in_options(FakeSignInOptions::Turnstile(false));
    server.set_unreachable(true);
    assert!(options(&client).await.turnstile);
    server.set_unreachable(false);
    assert!(!options(&client).await.turnstile);
    daemon.stop().await;
}

const ALL: SignInMethods = SignInMethods {
    github: true,
    google: true,
    passkey: true,
};

#[tokio::test]
async fn offers_the_sign_ins_in_the_browser_the_server_offers() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    assert_eq!(options(&client).await.methods, ALL);
    let github_only = SignInMethods {
        github: true,
        ..SignInMethods::default()
    };
    server.set_web_sign_in_methods(Some(github_only));
    server.set_sign_in_options(FakeSignInOptions::Turnstile(false));
    assert_eq!(
        options(&client).await,
        SignInOptions {
            turnstile: false,
            methods: github_only,
        }
    );
    daemon.stop().await;
}

#[tokio::test]
async fn an_older_server_or_none_at_all_offers_none() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    // A server from before signing in in the browser leaves `methods` out.
    server.set_web_sign_in_methods(None);
    assert_eq!(options(&client).await.methods, SignInMethods::default());
    server.set_web_sign_in_methods(Some(ALL));
    for broken in [FakeSignInOptions::Missing, FakeSignInOptions::Malformed] {
        server.set_sign_in_options(broken);
        assert_eq!(options(&client).await.methods, SignInMethods::default());
    }
    server.set_sign_in_options(FakeSignInOptions::Turnstile(true));
    server.set_unreachable(true);
    assert_eq!(options(&client).await.methods, SignInMethods::default());
    server.set_unreachable(false);
    assert_eq!(options(&client).await.methods, ALL);
    daemon.stop().await;
}
