//! Tokens for plugins' own services: what becomes of each answer of the account server.

use std::collections::BTreeMap;

use cm_plugin_channel::ErrorCode;
use cm_proto::ApiError as DaemonError;
use pretty_assertions::assert_eq;

use super::*;
use crate::auth::wire::ErrorDetail;

const TOKEN: &str = "cmpt_0123456789abcdefghijklmnopqrstuvwxyzABC-_xY";

fn answered(status: u16, code: &str, params: &[(&str, &str)]) -> ApiError {
    let params = params
        .iter()
        .map(|(key, value)| ((*key).to_owned(), serde_json::Value::from(*value)))
        .collect::<BTreeMap<_, _>>();
    refused(Failed::Server(ServerError::answer(
        status,
        ErrorDetail {
            code: code.to_owned(),
            message: None,
            params,
        },
    )))
}

#[test]
fn every_refusal_says_whether_to_try_again() {
    use ErrorCode::{Denied, Unavailable};
    let cases = [
        (426, "update_required", Unavailable, "update_required"),
        (401, "unauthorized", Unavailable, "auth_required"),
        (401, "session_revoked", Unavailable, "auth_required"),
        (403, "user_banned", Denied, "user_banned"),
        (403, "forbidden", Denied, "forbidden"),
        (403, "store_closed", Unavailable, "store_closed"),
        (404, "not_found", Unavailable, "plugin_unavailable"),
        (500, "internal", Unavailable, "server_unreachable"),
        (503, "maintenance", Unavailable, "server_unreachable"),
        // Nothing this version knows.
        (403, "something_new", Denied, "something_new"),
        (409, "something_new", Unavailable, "something_new"),
    ];
    for (status, answer, code, app_code) in cases {
        let error = answered(status, answer, &[]);
        assert_eq!(
            (error.code, error.app_code.as_deref(), error.retry_after_ms),
            (code, Some(app_code), None),
            "{status} {answer}"
        );
        assert!(error.params.is_empty(), "{status} {answer}");
    }
    for (status, answer, code, reason) in [
        (403, "plugin_token_refused", Denied, "tier"),
        (403, "plugin_token_refused", Denied, "native"),
        (403, "plugin_token_refused", Denied, "scope"),
        (410, "plugin_unavailable", Unavailable, "disabled"),
        (410, "plugin_unavailable", Unavailable, "deleted"),
        (410, "plugin_unavailable", Unavailable, "delisted"),
    ] {
        let error = answered(status, answer, &[("reason", reason)]);
        assert_eq!(
            (error.code, error.app_code.as_deref()),
            (code, Some(answer)),
            "{answer} {reason}"
        );
        assert_eq!(error.params["reason"], reason);
    }
}

#[test]
fn too_many_say_how_long_to_wait() {
    for (params, wait) in [
        (&[("retryAfter", "42")][..], 42_000),
        (&[][..], 60_000),
        (&[("retryAfter", "soon")][..], 60_000),
    ] {
        let error = answered(429, "rate_limited", params);
        assert_eq!(
            (error.code, error.app_code.as_deref(), error.retry_after_ms),
            (ErrorCode::RateLimited, Some("rate_limited"), Some(wait))
        );
    }
}

#[test]
fn without_an_answer_the_server_is_not_there() {
    for failed in [
        Failed::Server(ServerError::Unreachable("refused".into())),
        Failed::Server(ServerError::Malformed("HTTP 500".into())),
        Failed::Unsent(crate::auth::errors_unreachable()),
    ] {
        let error = refused(failed);
        assert_eq!(
            (error.code, error.app_code.as_deref()),
            (ErrorCode::Unavailable, Some("server_unreachable"))
        );
    }
    for code in [
        cm_proto::ErrorCode::AuthRequired,
        cm_proto::ErrorCode::LoginExpired,
    ] {
        let error = refused(Failed::Unsent(DaemonError::new(code, "sign in first")));
        assert_eq!(
            (error.code, error.app_code.as_deref()),
            (ErrorCode::Unavailable, Some(code.as_str()))
        );
    }
}

#[test]
fn only_what_looks_like_a_token_is_handed_on() {
    let answer = |token: &str, until: &str| {
        serde_json::to_vec(&serde_json::json!({ "token": token, "expiresAt": until })).unwrap()
    };
    let until = "2026-12-15T15:20:00Z";
    assert!(read(&answer(TOKEN, until)).is_some());
    // Over by this computer's clock, which may be wrong.
    assert!(read(&answer(TOKEN, "2001-01-01T00:00:00Z")).is_some());
    let short = &TOKEN[..TOKEN.len() - 1];
    let member = TOKEN.replace("cmpt_", "cmat_");
    for token in [
        short,
        &member,
        &format!("{TOKEN}x"),
        &format!("{short} "),
        "",
    ] {
        assert!(read(&answer(token, until)).is_none(), "{token:?}");
    }
    assert!(read(&answer(TOKEN, "soon")).is_none());
    assert!(read(b"{}").is_none());
    assert!(read(b"<html>").is_none());
}

#[cfg(feature = "fake")]
mod with_a_server {
    use std::io::{self, Write};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use cm_model::{Preferences, Profile};
    use cm_platform::{MemoryStore, Paths, SecretStore};
    use cm_proto::{AuthPurpose, SendAuthCode, SignIn};
    use pretty_assertions::assert_eq;
    use tokio::sync::watch;

    use super::super::*;
    use super::ErrorCode;
    use crate::auth::fake::{FakeAccountServer, TURNSTILE_TOKEN};
    use crate::auth::{AuthSetup, Membership};
    use crate::events::EventBus;
    use crate::store_handle::StoreHandle;

    const EMAIL: &str = "zoe@example.com";
    const PATH: &str = "/v1/store/plugins/weather-helper/token";

    #[derive(Clone, Default)]
    struct Logged(Arc<Mutex<Vec<u8>>>);

    impl Write for Logged {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    async fn open(server: &FakeAccountServer, folder: &Path) -> Arc<Auth> {
        let paths = Paths::with_root(Profile::Dev, folder.join("data"));
        Auth::open(
            Membership::Server(server.config()),
            AuthSetup {
                paths: &paths,
                secrets: Arc::new(MemoryStore::new()) as Arc<dyn SecretStore>,
                store: StoreHandle::new(cm_store::Store::open_in_memory().unwrap()),
                events: EventBus::new(),
                preferences: watch::channel(Preferences::default()).1,
            },
        )
        .await
    }

    async fn sign_in(auth: &Auth, server: &FakeAccountServer) {
        server.create_user(EMAIL);
        auth.send_code(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
        let code = server.code_for(EMAIL).unwrap();
        auth.login(SignIn {
            email: EMAIL.into(),
            code,
        })
        .await
        .unwrap();
    }

    fn app_code(outcome: Result<BackendToken, ApiError>) -> (ErrorCode, Option<String>) {
        let error = outcome.unwrap_err();
        (error.code, error.app_code)
    }

    #[tokio::test]
    async fn each_call_gets_another_token_and_no_log_has_one() {
        let logged = Logged::default();
        let writer = logged.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _logging = tracing::subscriber::set_default(subscriber);
        let server = FakeAccountServer::start().await;
        let folder = tempfile::tempdir().unwrap();
        let auth = open(&server, folder.path()).await;
        let unavailable = |app_code: &str| (ErrorCode::Unavailable, Some(app_code.to_owned()));
        assert_eq!(
            app_code(issue(&auth, "weather-helper").await),
            unavailable("auth_required")
        );
        sign_in(&auth, &server).await;
        assert_eq!(
            app_code(issue(&auth, "weather-helper").await),
            unavailable("store_closed")
        );

        server.set_store_open(true);
        let before = server.requests().len();
        let first = issue(&auth, "weather-helper").await.unwrap();
        let second = issue(&auth, "weather-helper").await.unwrap();
        assert!(is_token(&first.token) && is_token(&second.token));
        assert_ne!(first.token, second.token);
        assert_eq!(first.server, server.url().as_str().trim_end_matches('/'));
        assert_eq!(Some(&first.device), auth.device_id().as_ref());
        let asked = &server.requests()[before..];
        assert_eq!(asked.len(), 2, "{asked:?}");
        for request in asked {
            assert_eq!(
                (request.method.as_str(), request.path.as_str()),
                ("POST", PATH)
            );
            assert_eq!(request.query, None);
            assert!(request.authorized);
            assert_eq!(request.device.as_ref(), Some(&first.device));
        }

        server.fail_next(PATH, "rate_limited");
        let limited = issue(&auth, "weather-helper").await.unwrap_err();
        assert_eq!(
            (limited.code, limited.retry_after_ms),
            (ErrorCode::RateLimited, Some(60_000))
        );
        server.set_unreachable(true);
        assert_eq!(
            app_code(issue(&auth, "weather-helper").await),
            unavailable("server_unreachable")
        );
        let logged = String::from_utf8(logged.0.lock().unwrap().clone()).unwrap();
        assert!(logged.contains("gave a plugin a token"), "{logged}");
        assert!(!logged.contains("cmpt_"), "{logged}");
    }

    #[tokio::test]
    async fn without_a_server_there_is_none() {
        assert_eq!(
            app_code(issue(&Auth::unchecked(), "weather-helper").await),
            (
                ErrorCode::Unavailable,
                Some("server_unreachable".to_owned())
            )
        );
    }
}
