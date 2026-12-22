//! What each outcome of the search says about a route. The search itself needs the proxy engine
//! and runs in `proxy_core::real_tests`.

use std::time::Duration;

use cm_netstack::{ConnectError, Stage, log_in};
use cm_proto::ErrorCode;
use cm_proxy_link::LinkSecret;
use tokio::time::Instant;
use url::Url;

use super::segments::{Findings, Login};
use super::*;
use crate::proxy_core::{ProxyCores, core_failed};
use crate::proxy_upstream::{CoreUpstream, ServerName, key_of};

const NAME: &str = "Home IP";
const WORKS: Option<bool> = Some(true);
const FAILS: Option<bool> = Some(false);

const CHAIN: &str = r#"{"outbounds":[
    {"tag":"exit","protocol":"socks","settings":{"address":"203.0.113.10","port":1080,
     "user":"exit-user","pass":"exit-pass"},
     "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
    {"tag":"front","protocol":"shadowsocks","settings":{"address":"front.example.com",
     "port":8388,"method":"aes-256-gcm","password":"front-secret-pass"}}]}"#;
const ALONE: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com";

fn saved(name: &str) -> ServerName {
    ServerName::Proxy(name.to_owned())
}

/// What the check of the whole route failed with.
fn failure() -> ApiError {
    ApiError::new(ErrorCode::ProxyTimeout, "no answer").with_param("proxy", NAME)
}

/// The code of the answer and the front node it names, when the route as far as each front node
/// did as in `fronts`, the one next to the exit first.
fn told(
    servers: &[ServerName],
    fronts: &[Option<bool>],
    login: Login,
) -> (ErrorCode, Option<String>) {
    let mut found = Findings::new(fronts.len(), true);
    found.works[1..].copy_from_slice(fronts);
    found.login = login;
    let answer = found.answer(NAME, servers, failure());
    assert_eq!(answer.param("proxy"), Some(NAME), "{answer:?}");
    (answer.code, answer.param("front").map(str::to_owned))
}

#[test]
fn the_first_server_on_the_way_that_does_not_answer_is_to_blame() {
    use ErrorCode::{ProxyExitUnreachable, ProxyFrontUnreachable, ProxyTimeout};
    let servers = [saved(NAME), saved("Far"), saved("Near")];
    for (far, near, code, front) in [
        (WORKS, WORKS, ProxyExitUnreachable, Some("Far")),
        (FAILS, WORKS, ProxyFrontUnreachable, Some("Far")),
        (FAILS, FAILS, ProxyFrontUnreachable, Some("Near")),
        (None, FAILS, ProxyFrontUnreachable, Some("Near")),
        // The far one was reached through the near one, whatever that did on its own.
        (WORKS, FAILS, ProxyExitUnreachable, Some("Far")),
        (WORKS, None, ProxyExitUnreachable, Some("Far")),
        // Nobody knows which: the answer stays what it was.
        (FAILS, None, ProxyTimeout, None),
        (None, WORKS, ProxyTimeout, None),
        (None, None, ProxyTimeout, None),
    ] {
        for login in [Login::Pending, Login::Silent] {
            assert_eq!(
                told(&servers, &[far, near], login),
                (code, front.map(str::to_owned)),
                "far {far:?}, near {near:?}, login {login:?}"
            );
        }
    }
}

#[test]
fn what_the_exit_says_counts_more_than_how_its_front_node_did() {
    let servers = [saved(NAME), saved("Near")];
    for front in [WORKS, FAILS, None] {
        assert_eq!(
            told(&servers, &[front], Login::Refused),
            (ErrorCode::ProxyAuthFailed, None),
            "{front:?}"
        );
        assert_eq!(
            told(&servers, &[front], Login::Accepted),
            (ErrorCode::ProxyExitNoInternet, None),
            "{front:?}"
        );
    }
}

#[test]
fn a_pasted_front_node_goes_by_the_proxy_it_came_with() {
    let with_the_exit = [saved(NAME), ServerName::Pasted];
    assert_eq!(
        told(&with_the_exit, &[FAILS], Login::Silent),
        (ErrorCode::ProxyFrontUnreachable, None)
    );
    assert_eq!(
        told(&with_the_exit, &[WORKS], Login::Silent),
        (ErrorCode::ProxyExitUnreachable, None)
    );

    let with_its_front = [saved(NAME), saved("Near"), ServerName::Pasted];
    for fronts in [[FAILS, FAILS], [FAILS, WORKS]] {
        assert_eq!(
            told(&with_its_front, &fronts, Login::Silent),
            (ErrorCode::ProxyFrontUnreachable, Some("Near".to_owned())),
            "{fronts:?}"
        );
    }
}

#[test]
fn an_engine_that_does_not_start_is_the_answer_when_there_is_no_better_one() {
    let servers = [saved(NAME), saved("Near")];
    let mut found = Findings::new(1, true);
    assert_eq!(found.answer(NAME, &servers, failure()), failure());

    let engine = core_failed("no engine");
    found.engine = Some(engine.clone());
    assert_eq!(found.answer(NAME, &servers, failure()), engine);

    found.login = Login::Refused;
    let answer = found.answer(NAME, &servers, failure());
    assert_eq!(answer.code, ErrorCode::ProxyAuthFailed);
}

#[test]
fn the_search_ends_once_the_rest_can_change_nothing() {
    for front in [WORKS, FAILS, None] {
        for (login, is_decided) in [
            (Login::Pending, false),
            (Login::Silent, front == WORKS),
            (Login::Refused, true),
            (Login::Accepted, true),
        ] {
            let mut found = Findings::new(2, true);
            found.works[1] = front;
            found.login = login;
            assert_eq!(found.is_decided(), is_decided, "{front:?} {login:?}");
        }
    }

    let mut without_a_login = Findings::new(1, false);
    assert!(!without_a_login.is_decided());
    without_a_login.works[1] = WORKS;
    assert!(without_a_login.is_decided());
}

/// `text` as the route of one proxy.
fn route(text: &str) -> CoreUpstream {
    let LinkSecret::Core(spec) = cm_proxy_link::parse(text).unwrap().secret else {
        panic!("a node runs in the engine");
    };
    let mut servers = vec![saved(NAME)];
    servers.resize(spec.server_count(), ServerName::Pasted);
    CoreUpstream {
        key: key_of(&spec),
        spec,
        label: NAME.to_owned(),
        servers,
    }
}

#[tokio::test]
async fn only_a_route_of_several_servers_that_gave_no_answer_is_searched() {
    // Without an engine every search ends in `proxy_core_failed`.
    let cores = ProxyCores::unavailable();
    let url = Url::parse("http://trace.cm-test.invalid/").unwrap();
    let service = ExitIpService {
        claude_url: url.clone(),
        trace_url: url.clone(),
        fallback_url: url.clone(),
        second_fallback_url: url,
    };
    let located = async |text: &str, error: &ApiError| {
        locate_failure(&cores, &service, &route(text), NAME, error.clone()).await
    };
    for code in [ErrorCode::ProxyUnreachable, ErrorCode::ProxyTimeout] {
        let error = ApiError::new(code, "no answer");
        assert_eq!(
            located(CHAIN, &error).await.code,
            ErrorCode::ProxyCoreFailed
        );
        assert_eq!(located(ALONE, &error).await, error);
    }
    for code in [
        ErrorCode::ExitIpUnavailable,
        ErrorCode::ProxyAuthFailed,
        ErrorCode::ProxyRejected,
    ] {
        let error = ApiError::new(code, "something else");
        assert_eq!(located(CHAIN, &error).await, error);
    }
}

#[tokio::test(start_paused = true)]
async fn a_login_nobody_answers_ends() {
    let (mut exit, _silent) = tokio::io::duplex(64);
    let started = Instant::now();
    let error = log_in(&mut exit, None).await.unwrap_err();
    assert!(
        matches!(error, ConnectError::Timeout(Stage::Handshake)),
        "{error:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}
