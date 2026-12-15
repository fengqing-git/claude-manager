//! Requests to the store as the signed-in person and what the app makes of the store's refusals
//! (`docs/app-store.md`〈錯誤代碼〉).

use cm_proto::{ApiError, ErrorCode};
use jiff::Timestamp;

use super::AppStore;
use crate::auth::Refusal;
use crate::auth::client::Call;

/// What a request is about, for `not_found`.
#[derive(Debug, Clone, Copy)]
pub(super) struct About<'a> {
    pub(super) what: &'static str,
    pub(super) reference: &'a str,
}

impl<'a> About<'a> {
    pub(super) fn plugin(slug: &'a str) -> Self {
        Self {
            what: "plugin",
            reference: slug,
        }
    }

    pub(super) fn comment(id: &'a str) -> Self {
        Self {
            what: "comment",
            reference: id,
        }
    }
}

impl AppStore {
    /// `call` while the store is open to the person: refused at once when nobody is signed in
    /// or the store is closed to them, which a `store_closed` answer also records.
    pub(super) async fn ask(&self, call: Call, about: About<'_>) -> Result<Vec<u8>, ApiError> {
        self.check_open()?;
        match self.auth.authed_detailed(call).await {
            Ok(bytes) => Ok(bytes),
            Err(refusal) => {
                if refusal.is("store_closed") {
                    self.closed_by_server().await;
                }
                Err(refused(&refusal, about))
            }
        }
    }

    /// Signed in, and the store is open to the person.
    pub(super) fn check_open(&self) -> Result<(), ApiError> {
        if !self.auth.is_signed_in() {
            return Err(ApiError::new(
                ErrorCode::AuthRequired,
                "sign in to Claude Manager first",
            ));
        }
        if !self.is_open() {
            return Err(closed());
        }
        Ok(())
    }
}

/// A parameter the app sent is not what the store takes.
pub(super) fn invalid(field: &str) -> ApiError {
    ApiError::invalid_request(format!("{field} is not valid")).with_param("field", field)
}

/// `path` with `pairs` as its query, each value encoded.
pub(super) fn with_query<V: AsRef<str>>(path: &str, pairs: &[(&str, V)]) -> String {
    if pairs.is_empty() {
        return path.to_owned();
    }
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    format!("{path}?{query}")
}

/// The store answered something the app can't read.
pub(super) fn not_understood(error: impl std::fmt::Display) -> ApiError {
    tracing::warn!(%error, "the store's answer was not understood");
    ApiError::internal("the store's answer was not understood")
}

pub(super) fn closed() -> ApiError {
    ApiError::new(
        ErrorCode::StoreClosed,
        "the plugin store is not open to this person",
    )
}

/// What the app says for a refusal of the store: its own codes for the store's, the account
/// server's usual ones for the rest.
pub(super) fn refused(refusal: &Refusal, about: About<'_>) -> ApiError {
    let Some(code) = refusal.code.as_deref() else {
        return refusal.error.clone();
    };
    match code {
        "store_closed" => closed(),
        "muted" => restricted(
            ErrorCode::Muted,
            "the store's staff stopped this person writing in the store for now",
            refusal,
        ),
        "store_suspended" => restricted(
            ErrorCode::StoreSuspended,
            "the store's staff suspended this person from the store",
            refusal,
        ),
        "plugin_unavailable" => {
            let reason = refusal
                .param("reason")
                .filter(|reason| matches!(*reason, "delisted" | "disabled" | "deleted"))
                .unwrap_or("disabled");
            ApiError::new(
                ErrorCode::PluginUnavailable,
                format!("the store no longer offers this plugin ({reason})"),
            )
            .with_param("reason", reason)
        }
        "plugin_maintenance" => ApiError::new(
            ErrorCode::PluginMaintenance,
            "the plugin's publisher is working on it",
        ),
        "not_installed" => ApiError::new(
            ErrorCode::PluginNotInstalled,
            "only people who installed the plugin can rate it",
        ),
        "not_found" => ApiError::not_found(about.what, about.reference),
        "version_not_found" => ApiError::not_found("version", about.reference),
        "comment_not_found" => ApiError::not_found("comment", about.reference),
        "forbidden" => ApiError::invalid_request("the store doesn't allow this to this person")
            .with_param("field", about.what),
        "own_plugin" => ApiError::invalid_request("developers can't rate their own plugins")
            .with_param("field", "slug"),
        _ => refusal.error.clone(),
    }
}

/// A mute or a suspension, with when it ends (`until`) if the store said a time.
fn restricted(code: ErrorCode, message: &str, refusal: &Refusal) -> ApiError {
    let error = ApiError::new(code, message);
    match refusal
        .param("until")
        .and_then(|until| until.parse::<Timestamp>().ok())
    {
        Some(until) => error.with_param("until", until),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn refusal(code: &str, params: &[(&str, &str)]) -> Refusal {
        Refusal {
            error: ApiError::internal("the account server could not complete the request"),
            code: Some(code.to_owned()),
            params: params
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    #[test]
    fn queries_are_encoded() {
        assert_eq!(
            with_query::<&str>("/v1/store/catalog", &[]),
            "/v1/store/catalog"
        );
        assert_eq!(
            with_query(
                "/v1/store/catalog",
                &[("q", "天氣 & more"), ("lang", "zh-TW")]
            ),
            "/v1/store/catalog?q=%E5%A4%A9%E6%B0%A3+%26+more&lang=zh-TW"
        );
    }

    #[test]
    fn the_stores_refusals_become_the_apps() {
        let about = About::plugin("weather-helper");
        let error = refused(
            &refusal("plugin_unavailable", &[("reason", "delisted")]),
            about,
        );
        assert_eq!(error.code, ErrorCode::PluginUnavailable);
        assert_eq!(error.param("reason"), Some("delisted"));
        let odd = refused(&refusal("plugin_unavailable", &[("reason", "<b>")]), about);
        assert_eq!(odd.param("reason"), Some("disabled"));
        assert_eq!(
            refused(&refusal("store_closed", &[]), about).code,
            ErrorCode::StoreClosed
        );
        assert_eq!(
            refused(&refusal("plugin_maintenance", &[]), about).code,
            ErrorCode::PluginMaintenance
        );
        assert_eq!(
            refused(&refusal("not_installed", &[]), about).code,
            ErrorCode::PluginNotInstalled
        );
        let missing = refused(&refusal("not_found", &[]), about);
        assert_eq!(missing.code, ErrorCode::NotFound);
        assert_eq!(missing.param("what"), Some("plugin"));
        assert_eq!(missing.param("reference"), Some("weather-helper"));
        let version = refused(&refusal("version_not_found", &[]), About::plugin("1.2.0"));
        assert_eq!(version.param("what"), Some("version"));
        let comment = refused(&refusal("comment_not_found", &[]), about);
        assert_eq!(comment.param("what"), Some("comment"));
        let own = refused(&refusal("own_plugin", &[]), about);
        assert_eq!(own.code, ErrorCode::InvalidRequest);
        assert_eq!(own.param("field"), Some("slug"));
        assert_eq!(
            refused(&refusal("something_new", &[]), about).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn mutes_and_suspensions_say_until_when() {
        let about = About::plugin("weather-helper");
        let muted = refused(
            &refusal(
                "muted",
                &[("until", "2027-01-18T05:41:00Z"), ("reasonCode", "spam")],
            ),
            about,
        );
        assert_eq!(muted.code, ErrorCode::Muted);
        assert_eq!(muted.param("until"), Some("2027-01-18T05:41:00Z"));
        assert_eq!(muted.param("reasonCode"), None);
        let suspended = refused(&refusal("store_suspended", &[]), about);
        assert_eq!(suspended.code, ErrorCode::StoreSuspended);
        assert_eq!(suspended.param("until"), None, "no end");
        let odd = refused(&refusal("store_suspended", &[("until", "soon")]), about);
        assert_eq!(odd.param("until"), None);
    }
}
