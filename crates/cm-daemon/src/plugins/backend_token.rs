//! `official.backend.token`: what stands in for the signed-in member at one plugin's own service
//! on the account server, from this computer. The server makes a new one for each call; the
//! daemon checks its form and hands it on, and neither keeps nor logs it. The member's own
//! token never leaves the daemon.

use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::BackendToken;
use jiff::Timestamp;
use serde::Deserialize;

use super::errors;
use crate::auth::client::Call;
use crate::auth::{Auth, Failed, ServerError};

/// How long to wait after too many calls when the server does not say.
const RETRY_AFTER_MS: u64 = 60_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issued {
    token: String,
    expires_at: String,
}

/// A new token for the plugin called `slug` in the store.
pub(super) async fn issue(auth: &Auth, slug: &str) -> Result<BackendToken, ApiError> {
    let (Some(server), Some(device)) = (auth.server(), auth.device_id()) else {
        return Err(unreachable());
    };
    let call = Call::post_empty(format!("/v1/store/plugins/{slug}/token"));
    let answer = auth.authed_whole(call).await.map_err(|failed| {
        let error = refused(failed);
        let code = error.app_code.as_deref().unwrap_or_default();
        tracing::info!(plugin = slug, code, "no token for a plugin's service");
        error
    })?;
    let Some(Issued { token, expires_at }) = read(&answer) else {
        // Not what it was: it may hold a token all the same.
        tracing::warn!(
            plugin = slug,
            "a token for a plugin's service was not understood"
        );
        return Err(unreachable());
    };
    tracing::info!(plugin = slug, "gave a plugin a token for its service");
    Ok(BackendToken {
        token,
        expires_at,
        server: server.display_url(),
        device,
    })
}

/// The server's answer, if it is one. Its end is not compared with this computer's clock, which
/// may be wrong.
fn read(answer: &[u8]) -> Option<Issued> {
    serde_json::from_slice::<Issued>(answer)
        .ok()
        .filter(|issued| is_token(&issued.token) && issued.expires_at.parse::<Timestamp>().is_ok())
}

/// `cmpt_` and 32 bytes in base64url without padding.
fn is_token(text: &str) -> bool {
    text.strip_prefix("cmpt_").is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    })
}

fn unreachable() -> ApiError {
    errors::from_daemon(crate::auth::errors_unreachable())
}

/// What the plugin hears when there is none: `denied` where trying again does not help.
fn refused(failed: Failed) -> ApiError {
    let (status, code, params) = match failed {
        Failed::Unsent(error) => return errors::from_daemon(error),
        Failed::Server(ServerError::Answer {
            status,
            code,
            params,
        }) => (status, code, params),
        Failed::Server(
            ServerError::Unconnected(_) | ServerError::Unreachable(_) | ServerError::Malformed(_),
        ) => return unreachable(),
    };
    let message = format!("the account server answered {code}");
    let unavailable = || ApiError::unavailable(&message);
    let error = match (code.as_str(), status) {
        (_, 500..) => return unreachable(),
        ("unauthorized" | "session_revoked", _) => {
            return unavailable().with_app_code("auth_required");
        }
        ("rate_limited", _) => {
            let seconds = params.get("retryAfter").and_then(|wait| wait.parse().ok());
            let wait = seconds.map_or(RETRY_AFTER_MS, |seconds: u64| seconds.saturating_mul(1000));
            ApiError::rate_limited(wait).with_app_code(&code)
        }
        ("not_found" | "plugin_unavailable", _) => {
            unavailable().with_app_code("plugin_unavailable")
        }
        ("store_closed", _) => unavailable().with_app_code(&code),
        (_, 403) => ApiError::denied(&message).with_app_code(&code),
        _ => unavailable().with_app_code(&code),
    };
    match params.get("reason") {
        Some(reason) => error.with_param("reason", reason),
        None => error,
    }
}

#[cfg(test)]
#[path = "backend_token_tests.rs"]
mod tests;
