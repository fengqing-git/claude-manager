//! Failed requests: an error code, the HTTP status it travels with, and the
//! `{"error": {code, message, params}}` body.

use std::collections::BTreeMap;

use hyper::StatusCode;
use serde_json::Value;

use crate::auth::wire::{ErrorBody, ErrorDetail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Failure {
    pub(super) status: StatusCode,
    detail: ErrorDetail,
    /// Answered as `{"error": "code"}`, as the app token endpoint does.
    is_plain: bool,
}

impl Failure {
    pub(super) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            status: status_of(code),
            detail: ErrorDetail {
                code: code.to_owned(),
                message: Some(message.into()),
                params: BTreeMap::new(),
            },
            is_plain: false,
        }
    }

    /// `{"error": "code"}` without a message or parameters.
    pub(super) fn plain(code: &str) -> Self {
        Self {
            is_plain: true,
            ..Self::new(code, "")
        }
    }

    pub(super) fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_request", message)
    }

    pub(super) fn unauthorized() -> Self {
        Self::new("unauthorized", "the token is missing, unknown or expired")
    }

    pub(super) fn not_found() -> Self {
        Self::new("not_found", "no such resource")
    }

    pub(super) fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }

    /// Parameter values are always strings, as the real server sends them.
    pub(super) fn with_param(mut self, key: &str, value: impl std::fmt::Display) -> Self {
        self.detail
            .params
            .insert(key.to_owned(), Value::String(value.to_string()));
        self
    }

    pub(super) fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    pub(super) fn body(&self) -> Vec<u8> {
        if self.is_plain {
            return serde_json::to_vec(&serde_json::json!({"error": self.detail.code}))
                .unwrap_or_else(|_| br#"{"error":"internal"}"#.to_vec());
        }
        let body = ErrorBody {
            error: self.detail.clone(),
        };
        serde_json::to_vec(&body).unwrap_or_else(|_| br#"{"error":{"code":"internal"}}"#.to_vec())
    }
}

/// The status each error code is answered with; codes the fake doesn't know are 400.
pub(super) fn status_of(code: &str) -> StatusCode {
    match code {
        "unauthorized" | "session_revoked" => StatusCode::UNAUTHORIZED,
        // The last two only as an older server sends them, for tests that inject them.
        "user_banned" | "turnstile_failed" | "subscription_expired" | "account_limit_reached" => {
            StatusCode::FORBIDDEN
        }
        "email_not_registered" | "account_unknown" | "not_found" => StatusCode::NOT_FOUND,
        "email_taken" | "conflict" => StatusCode::CONFLICT,
        "page_locked" | "page_quota_exceeded" | "page_limit_reached" => StatusCode::FORBIDDEN,
        "page_file_rejected" => StatusCode::UNPROCESSABLE_ENTITY,
        "page_too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        "disk_space_low" => StatusCode::INSUFFICIENT_STORAGE,
        "email_code_expired" => StatusCode::GONE,
        "rate_limited" => StatusCode::TOO_MANY_REQUESTS,
        "update_required" => StatusCode::UPGRADE_REQUIRED,
        "internal" => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_follow_the_error_kind() {
        for (code, status) in [
            ("invalid_request", 400),
            ("email_code_invalid", 400),
            ("avatar_invalid", 400),
            ("unauthorized", 401),
            ("session_revoked", 401),
            ("user_banned", 403),
            ("subscription_expired", 403),
            ("account_unknown", 404),
            ("account_limit_reached", 403),
            ("email_taken", 409),
            ("email_code_expired", 410),
            ("rate_limited", 429),
            ("internal", 500),
        ] {
            assert_eq!(status_of(code).as_u16(), status, "{code}");
        }
    }
}
