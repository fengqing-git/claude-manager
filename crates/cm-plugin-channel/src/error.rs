//! Why a call or an invoke failed. [`ApiError`] is the WIT `api-error` of the plugin API, field
//! for field.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// What every failed call says first; the WIT `error-code`, spelled as there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// The plugin was not granted what the call needs, the call is not open to plugins, or it is
    /// about an account the plugin is not attached to.
    Denied,
    /// What the call is about does not exist.
    NotFound,
    /// The call does not fit, such as parameters that cannot be read.
    Invalid,
    /// Too many calls in a short time; `retryAfterMs` says when to try again.
    RateLimited,
    /// Not in this version of the app, or not there right now.
    Unavailable,
    /// The app failed.
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::NotFound => "not-found",
            Self::Invalid => "invalid",
            Self::RateLimited => "rate-limited",
            Self::Unavailable => "unavailable",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A failed call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{code}: {message}")]
pub struct ApiError {
    pub code: ErrorCode,
    /// For a person to read; programs go by the codes.
    pub message: String,
    /// The app's own code when the daemon refused the call, such as `proxy_in_use`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_code: Option<String>,
    /// What the app's code leaves open, by name, such as `reason`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// How long to wait before the next try, with [`ErrorCode::RateLimited`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            app_code: None,
            params: BTreeMap::new(),
            retry_after_ms: None,
        }
    }

    pub fn denied(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Denied, message)
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Invalid, message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unavailable, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn rate_limited(retry_after_ms: u64) -> Self {
        Self {
            retry_after_ms: Some(retry_after_ms),
            ..Self::new(ErrorCode::RateLimited, "too many calls; try again later")
        }
    }

    #[must_use]
    pub fn with_app_code(mut self, app_code: impl Into<String>) -> Self {
        self.app_code = Some(app_code.into());
        self
    }

    #[must_use]
    pub fn with_param(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }
}

/// Why an export of the plugin did not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportErrorCode {
    /// The export ran and returned its error: the `string` of `lifecycle.start`, the message of
    /// a `tool-error`.
    Failed,
    /// The plugin has no such export, or does not know the invoke.
    Unavailable,
    /// The export could not finish: the plugin trapped, panicked or ran out of its time.
    Crashed,
}

impl ExportErrorCode {
    /// The code as it is written on the wire, such as `failed`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Unavailable => "unavailable",
            Self::Crashed => "crashed",
        }
    }
}

/// A failed invoke.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct ExportError {
    pub code: ExportErrorCode,
    pub message: String,
}

impl ExportError {
    pub fn new(code: ExportErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn codes_are_spelled_as_in_the_wit() {
        let codes = [
            ErrorCode::Denied,
            ErrorCode::NotFound,
            ErrorCode::Invalid,
            ErrorCode::RateLimited,
            ErrorCode::Unavailable,
            ErrorCode::Internal,
        ];
        assert_eq!(
            serde_json::to_value(codes).unwrap(),
            json!([
                "denied",
                "not-found",
                "invalid",
                "rate-limited",
                "unavailable",
                "internal"
            ])
        );
        for code in codes {
            assert_eq!(serde_json::to_value(code).unwrap(), json!(code.as_str()));
        }
    }

    #[test]
    fn an_error_leaves_out_what_it_does_not_have() {
        assert_eq!(
            serde_json::to_value(ApiError::denied("no")).unwrap(),
            json!({"code": "denied", "message": "no"})
        );
        let full = ApiError::rate_limited(1500)
            .with_app_code("proxy_in_use")
            .with_param("reason", "busy");
        let value = serde_json::to_value(&full).unwrap();
        assert_eq!(
            value,
            json!({"code": "rate-limited", "message": "too many calls; try again later",
                   "appCode": "proxy_in_use", "params": {"reason": "busy"},
                   "retryAfterMs": 1500})
        );
        assert_eq!(serde_json::from_value::<ApiError>(value).unwrap(), full);
    }

    #[test]
    fn export_errors_have_their_own_codes() {
        let error = ExportError::new(ExportErrorCode::Failed, "no city");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({"code": "failed", "message": "no city"})
        );
        assert_eq!(
            serde_json::to_value([ExportErrorCode::Unavailable, ExportErrorCode::Crashed]).unwrap(),
            json!(["unavailable", "crashed"])
        );
    }
}
