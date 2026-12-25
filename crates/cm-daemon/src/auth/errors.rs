//! What can go wrong talking to the account server, and the protocol errors clients see.
//! The server's own error codes pass through under the same names; its messages don't.

use std::collections::BTreeMap;

use cm_proto::{ApiError, ErrorCode};
use serde_json::Value;

use super::wire::ErrorDetail;

/// Codes the server and cm-proto share; they reach clients unchanged.
const SHARED: [ErrorCode; 12] = [
    ErrorCode::InvalidRequest,
    ErrorCode::EmailTaken,
    ErrorCode::EmailNotRegistered,
    ErrorCode::EmailCodeInvalid,
    ErrorCode::EmailCodeExpired,
    ErrorCode::RateLimited,
    ErrorCode::TurnstileFailed,
    ErrorCode::UserBanned,
    ErrorCode::AvatarInvalid,
    ErrorCode::NotFound,
    ErrorCode::UpdateRequired,
    ErrorCode::PhoneRemoteOff,
];
const MAX_PARAMS: usize = 8;
const MAX_PARAM_LEN: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ServerError {
    /// No connection: nothing of the request went out.
    #[error("the account server could not be reached: {0}")]
    Unconnected(String),
    /// No answer: a timeout, a connection that broke, or a gateway in front of the server failing.
    #[error("the account server could not be reached: {0}")]
    Unreachable(String),
    #[error("the account server answered {status} {code}")]
    Answer {
        status: u16,
        code: String,
        params: BTreeMap<String, String>,
    },
    #[error("the account server's answer was not understood: {0}")]
    Malformed(String),
}

impl ServerError {
    pub(crate) fn answer(status: u16, detail: ErrorDetail) -> Self {
        let params = detail
            .params
            .into_iter()
            .filter(|(key, _)| key.len() <= 64)
            .filter_map(|(key, value)| {
                let text = match value {
                    Value::String(text) => text,
                    Value::Number(number) => number.to_string(),
                    Value::Bool(flag) => flag.to_string(),
                    _ => return None,
                };
                (text.chars().count() <= MAX_PARAM_LEN && !text.chars().any(char::is_control))
                    .then_some((key, text))
            })
            .take(MAX_PARAMS)
            .collect();
        Self::Answer {
            status,
            code: detail.code,
            params,
        }
    }

    pub(crate) fn code(&self) -> Option<&str> {
        match self {
            Self::Answer { code, .. } => Some(code),
            _ => None,
        }
    }

    pub(crate) fn is(&self, wanted: &str) -> bool {
        self.code() == Some(wanted)
    }

    pub(crate) fn is_unreachable(&self) -> bool {
        matches!(self, Self::Unconnected(_) | Self::Unreachable(_))
    }

    /// The session is over: the person has to sign in again.
    pub(crate) fn ends_session(&self) -> bool {
        self.is("unauthorized") || self.is("session_revoked") || self.is("user_banned")
    }
}

/// Why a request on behalf of whoever is signed in failed.
#[derive(Debug)]
pub(crate) enum Failed {
    /// It never went out: nobody is signed in, or the sign-in could not be renewed.
    Unsent(ApiError),
    Server(ServerError),
}

/// What a client sees for a failed server request.
pub(crate) fn api(error: &ServerError) -> ApiError {
    match error {
        ServerError::Unconnected(_) | ServerError::Unreachable(_) => unreachable(),
        ServerError::Malformed(detail) => {
            tracing::warn!(%detail, "the account server's answer was not understood");
            ApiError::internal("the account server's answer was not understood")
        }
        ServerError::Answer { code, params, .. } => {
            let known = serde_json::from_value::<ErrorCode>(Value::String(code.clone()))
                .ok()
                .filter(|known| SHARED.contains(known));
            match (known, code.as_str()) {
                (Some(known), _) => {
                    let mut error =
                        ApiError::new(known, format!("the account server answered {code}"));
                    error.params = params.clone();
                    error
                }
                (None, "unauthorized" | "session_revoked") => auth_required(),
                (None, "account_unknown") => ApiError::new(
                    ErrorCode::NotFound,
                    "the account server doesn't know the account",
                ),
                (None, code) => {
                    // Ordinary answers about the store, which is asked again and again: it is
                    // closed to the person, or they are not one of its developers.
                    if !matches!(code, "store_closed" | "not_developer") {
                        tracing::warn!(%code, "the account server failed a request");
                    }
                    ApiError::internal("the account server could not complete the request")
                }
            }
        }
    }
}

pub(crate) fn unreachable() -> ApiError {
    ApiError::new(
        ErrorCode::ServerUnreachable,
        "the Claude Manager server could not be reached",
    )
}

pub(crate) fn auth_required() -> ApiError {
    ApiError::new(ErrorCode::AuthRequired, "sign in to Claude Manager first")
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn answer(code: &str, params: &[(&str, Value)]) -> ServerError {
        ServerError::answer(
            400,
            ErrorDetail {
                code: code.into(),
                message: Some("details for logs".into()),
                params: params
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone()))
                    .collect(),
            },
        )
    }

    #[test]
    fn shared_codes_pass_through_with_their_params() {
        let error = api(&answer(
            "rate_limited",
            &[("retryAfter", Value::from("60"))],
        ));
        assert_eq!(error.code, ErrorCode::RateLimited);
        assert_eq!(error.param("retryAfter"), Some("60"));
        assert!(!error.message.contains("details for logs"));
        let error = api(&answer("avatar_invalid", &[("limit", Value::from(3))]));
        assert_eq!(error.code, ErrorCode::AvatarInvalid);
        assert_eq!(error.param("limit"), Some("3"));
        // The server's switch for phone remote control, with when to ask again.
        let error = api(&answer(
            "phone_remote_off",
            &[("retryAfter", Value::from("3600"))],
        ));
        assert_eq!(error.code, ErrorCode::PhoneRemoteOff);
        assert_eq!(error.param("retryAfter"), Some("3600"));
        for code in SHARED {
            assert_eq!(api(&answer(code.as_str(), &[])).code, code);
        }
    }

    #[test]
    fn server_only_codes_become_the_daemons_own() {
        assert_eq!(
            api(&answer("unauthorized", &[])).code,
            ErrorCode::AuthRequired
        );
        assert_eq!(
            api(&answer("session_revoked", &[])).code,
            ErrorCode::AuthRequired
        );
        assert_eq!(
            api(&answer("account_unknown", &[])).code,
            ErrorCode::NotFound
        );
        assert_eq!(api(&answer("internal", &[])).code, ErrorCode::Internal);
        assert_eq!(api(&answer("brand_new", &[])).code, ErrorCode::Internal);
        // An older server's subscription and gift card codes mean nothing to this app.
        for code in [
            "subscription_expired",
            "account_limit_reached",
            "card_invalid",
        ] {
            assert_eq!(api(&answer(code, &[])).code, ErrorCode::Internal, "{code}");
        }
        // A daemon code the server has no business sending.
        assert_eq!(
            api(&answer("keychain_denied", &[])).code,
            ErrorCode::Internal
        );
        assert_eq!(
            api(&ServerError::Unreachable("refused".into())).code,
            ErrorCode::ServerUnreachable
        );
    }

    #[test]
    fn a_closed_store_or_not_being_a_developer_is_refused_without_a_warning() {
        let logged = |code: &str| {
            let buffer = Buffer::default();
            let writer = buffer.clone();
            let subscriber = tracing_subscriber::fmt()
                .without_time()
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .finish();
            tracing::subscriber::with_default(subscriber, || {
                assert_eq!(api(&answer(code, &[])).code, ErrorCode::Internal, "{code}");
            });
            String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap()
        };
        for code in ["store_closed", "not_developer"] {
            assert_eq!(logged(code), "", "{code}");
        }
        assert!(logged("brand_new").contains("the account server failed a request"));
    }

    #[test]
    fn params_are_short_plain_text() {
        let error = answer(
            "rate_limited",
            &[
                ("retryAfter", Value::from("60")),
                ("detail", Value::from("x".repeat(500))),
                ("nested", serde_json::json!({"a": 1})),
                ("line", Value::from("a\nb")),
            ],
        );
        let ServerError::Answer { params, .. } = &error else {
            panic!()
        };
        assert_eq!(params.keys().collect::<Vec<_>>(), ["retryAfter"]);
        assert!(!error.ends_session());
        assert!(answer("session_revoked", &[]).ends_session());
    }
}
