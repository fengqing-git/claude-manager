//! What 「設定 › 開發者」 asks of the store: the person's application to be a developer and the
//! developer's keys for Claude Code outside the app. The texts are checked here as the store checks
//! them, so a mistake is named before anything is sent. A key itself is in one answer only,
//! `developer.createKey`'s: the list and a revoked key never hold it.

use cm_proto::{
    ApiError, ApplyAsDeveloper, CreatedDeveloperKey, DevAccess, DeveloperApplication,
    DeveloperApplicationState, DeveloperKey, ErrorCode, MAX_DEVELOPER_CONTACT_CHARS,
    MAX_DEVELOPER_KEY_DAYS, MAX_DEVELOPER_KEY_NAME_CHARS, MAX_DEVELOPER_NAME_CHARS,
    MAX_DEVELOPER_PORTFOLIO_CHARS, MAX_DEVELOPER_REASON_CHARS, NewDeveloperKey, PublisherTier,
    StoreDeveloper,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::api::{Request, StoreApi};
use crate::auth::Refusal;

const APPLICATIONS: &str = "/v1/developer/applications";
const KEYS: &str = "/v1/developer/keys";

/// `developer.application`.
pub(crate) async fn application(api: &dyn StoreApi) -> Result<DeveloperApplicationState, ApiError> {
    let answer = api
        .send(Request::Get(format!("{APPLICATIONS}/me")))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    state(answer)
}

/// `developer.apply`.
pub(crate) async fn apply(
    api: &dyn StoreApi,
    params: ApplyAsDeveloper,
) -> Result<DeveloperApplicationState, ApiError> {
    let mut body = Map::new();
    body.insert(
        "displayName".into(),
        json!(one_line(
            "displayName",
            &params.display_name,
            MAX_DEVELOPER_NAME_CHARS
        )?),
    );
    body.insert(
        "contact".into(),
        json!(one_line(
            "contact",
            &params.contact,
            MAX_DEVELOPER_CONTACT_CHARS
        )?),
    );
    let portfolio = params.portfolio.as_deref().unwrap_or_default();
    if !portfolio.trim().is_empty() {
        body.insert(
            "portfolio".into(),
            json!(one_line(
                "portfolio",
                portfolio,
                MAX_DEVELOPER_PORTFOLIO_CHARS
            )?),
        );
    }
    body.insert(
        "reason".into(),
        json!(prose("reason", &params.reason, MAX_DEVELOPER_REASON_CHARS)?),
    );
    let answer = api
        .send(Request::Post(APPLICATIONS.into(), Value::Object(body)))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    state(answer)
}

/// What developer mode should know of the person, by the store's answer about their
/// application.
pub(crate) fn access_of(state: &DeveloperApplicationState) -> DevAccess {
    match &state.developer {
        None => DevAccess::NotDeveloper,
        Some(developer) if developer.suspended => DevAccess::Suspended,
        Some(_) => DevAccess::Developer,
    }
}

/// `developer.keys`: never a key itself, whatever the store's answer held besides.
pub(crate) async fn keys(api: &dyn StoreApi) -> Result<Vec<DeveloperKey>, ApiError> {
    #[derive(Deserialize)]
    struct Page {
        items: Vec<DeveloperKey>,
    }
    let answer = api
        .send(Request::Get(KEYS.into()))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    read::<Page>(answer).map(|page| page.items)
}

/// `developer.createKey`: the only answer that ever holds the key.
pub(crate) async fn create_key(
    api: &dyn StoreApi,
    params: NewDeveloperKey,
) -> Result<CreatedDeveloperKey, ApiError> {
    let name = one_line("name", &params.name, MAX_DEVELOPER_KEY_NAME_CHARS)?;
    let mut scopes = params.scopes;
    scopes.sort_unstable();
    scopes.dedup();
    if scopes.is_empty() {
        return Err(invalid("scopes"));
    }
    if !(1..=MAX_DEVELOPER_KEY_DAYS).contains(&params.expires_in_days) {
        return Err(invalid("expiresInDays"));
    }
    let body = json!({
        "name": name,
        "scopes": scopes,
        "expiresInDays": params.expires_in_days,
    });
    let answer = api
        .send(Request::Post(KEYS.into(), body))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    read(answer)
}

/// `developer.revokeKey`.
pub(crate) async fn revoke_key(api: &dyn StoreApi, id: &str) -> Result<DeveloperKey, ApiError> {
    if !is_id(id) {
        return Err(ApiError::not_found("key", id));
    }
    let answer = api
        .send(Request::Delete(format!("{KEYS}/{id}")))
        .await
        .map_err(|refusal| refused(&refusal, Some(("key", id))))?;
    read(answer)
}

/// The store's answer about the person's application, with its developer as the app says it.
fn state(answer: Value) -> Result<DeveloperApplicationState, ApiError> {
    #[derive(Deserialize)]
    struct Wire {
        application: Option<DeveloperApplication>,
        developer: Option<WireDeveloper>,
    }
    #[derive(Deserialize)]
    struct WireDeveloper {
        id: String,
        name: String,
        tier: PublisherTier,
        state: String,
    }
    let wire: Wire = read(answer)?;
    Ok(DeveloperApplicationState {
        application: wire.application,
        developer: wire.developer.map(|developer| StoreDeveloper {
            id: developer.id,
            name: developer.name,
            tier: developer.tier,
            // Anything but active counts as suspended, as developer mode reads it.
            suspended: developer.state != "active",
        }),
    })
}

pub(crate) fn read<T: DeserializeOwned>(answer: Value) -> Result<T, ApiError> {
    serde_json::from_value(answer).map_err(|error| {
        tracing::warn!(%error, "the store's developer API answered something the app can't read");
        ApiError::internal("the store's answer was not understood")
    })
}

/// A store id: a UUID as the store writes them.
pub(crate) fn is_id(text: &str) -> bool {
    uuid::Uuid::try_parse(text).is_ok_and(|id| id.hyphenated().to_string() == text)
}

/// One line of text: trimmed, 1–`max` characters, no control characters.
pub(crate) fn one_line(field: &str, text: &str, max: usize) -> Result<String, ApiError> {
    let text = text.trim();
    let count = text.chars().count();
    if count == 0 || count > max || text.chars().any(char::is_control) {
        return Err(invalid(field));
    }
    Ok(text.to_owned())
}

/// Text that may run over lines: trimmed, 1–`max` characters, no control characters but line
/// breaks and tabs.
fn prose(field: &str, text: &str, max: usize) -> Result<String, ApiError> {
    let text = text.trim();
    let count = text.chars().count();
    let is_control = |character: char| character.is_control() && !matches!(character, '\n' | '\t');
    if count == 0 || count > max || text.chars().any(is_control) {
        return Err(invalid(field));
    }
    Ok(text.to_owned())
}

pub(crate) fn invalid(field: &str) -> ApiError {
    ApiError::invalid_request(format!("{field} is not valid")).with_param("field", field)
}

/// What the app says for the store's refusal; `about` names what `not_found` is about.
pub(crate) fn refused(refusal: &Refusal, about: Option<(&'static str, &str)>) -> ApiError {
    let Some(code) = refusal.code.as_deref() else {
        return refusal.error.clone();
    };
    match code {
        "store_closed" => ApiError::new(
            ErrorCode::StoreClosed,
            "the store is not open to this person",
        ),
        "not_developer" => ApiError::new(
            ErrorCode::NotDeveloper,
            "only developers at the store can do this",
        )
        .with_param("reason", "notDeveloper"),
        "developer_suspended" => ApiError::new(
            ErrorCode::DeveloperSuspended,
            "the store suspended this developer, who can't change anything for now",
        ),
        "application_pending" => ApiError::new(
            ErrorCode::ApplicationPending,
            "an application is still waiting for the store's staff",
        ),
        "already_developer" => ApiError::new(
            ErrorCode::AlreadyDeveloper,
            "this person is a developer at the store already",
        ),
        "store_suspended" => {
            let error = ApiError::new(
                ErrorCode::StoreSuspended,
                "the store's staff suspended this person from the store",
            );
            match refusal
                .param("until")
                .and_then(|until| until.parse::<Timestamp>().ok())
            {
                Some(until) => error.with_param("until", until),
                None => error,
            }
        }
        "avatar_invalid" => ApiError::new(
            ErrorCode::AvatarInvalid,
            "the store can't use this picture: a PNG, JPEG or WebP of at most 5 MB and 8192 × 8192 \
             pixels is needed",
        ),
        "too_many_keys" => {
            let limit = refusal
                .param("limit")
                .and_then(|limit| limit.parse::<u32>().ok())
                .unwrap_or(10);
            ApiError::new(
                ErrorCode::TooManyKeys,
                "the developer has as many keys in use as the store allows",
            )
            .with_param("limit", limit)
        }
        "rate_limited" => {
            let error = ApiError::new(ErrorCode::RateLimited, "too many tries; wait a little");
            match refusal
                .param("retryAfter")
                .and_then(|seconds| seconds.parse::<u64>().ok())
            {
                Some(seconds) => error.with_param("retryAfter", seconds),
                None => error,
            }
        }
        "invalid_request" => match refusal.param("field") {
            Some(field) if is_field(field) => invalid(field),
            _ => refusal.error.clone(),
        },
        "not_found" => match about {
            Some((what, reference)) => ApiError::not_found(what, reference),
            None => refusal.error.clone(),
        },
        _ => refusal.error.clone(),
    }
}

/// A field name the store may give back, as the app passes it on.
fn is_field(field: &str) -> bool {
    !field.is_empty()
        && field.len() <= 64
        && field
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-'))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use cm_proto::{DeveloperApplicationStatus, DeveloperKeyScope, DeveloperKeyState};
    use pretty_assertions::assert_eq;

    use super::*;

    /// Answers each request with the next answer, and keeps what was asked.
    struct Store {
        answers: Mutex<Vec<Result<Value, Refusal>>>,
        asked: Mutex<Vec<Request>>,
    }

    impl Store {
        fn answering(answers: Vec<Result<Value, Refusal>>) -> Self {
            Self {
                answers: Mutex::new(answers),
                asked: Mutex::new(Vec::new()),
            }
        }

        fn asked(&self) -> Vec<Request> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl StoreApi for Store {
        async fn send(&self, request: Request) -> Result<Value, Refusal> {
            self.asked.lock().unwrap().push(request);
            self.answers.lock().unwrap().remove(0)
        }
    }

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

    fn key(state: &str) -> Value {
        json!({
            "id": "3b1f0c2e-8d7a-4e6b-9c5d-2a1f0e9d8c7b",
            "name": "MacBook 上的 Claude Code",
            "prefix": "cmdk_EXAMPLE",
            "scopes": ["plugins:write", "stats:read"],
            "expiresAt": "2027-03-13T09:00:00Z",
            "state": state,
            "createdAt": "2026-12-13T09:00:00Z",
            "lastUsedAt": null,
            "lastUsedIp": null,
            "revokedAt": null,
        })
    }

    #[tokio::test]
    async fn an_application_is_checked_then_sent() {
        let pending = json!({
            "application": {
                "id": "0f8e7d6c-5b4a-4392-8170-6f5e4d3c2b1a", "state": "pending",
                "displayName": "Sky Studio", "contact": "studio@example.com", "portfolio": null,
                "reason": "天氣插件", "note": null, "createdAt": "2026-12-12T09:00:00Z",
                "decidedAt": null,
            },
            "developer": null,
        });
        let store = Store::answering(vec![Ok(pending)]);
        let applied = apply(
            &store,
            ApplyAsDeveloper {
                display_name: "  Sky Studio ".into(),
                contact: "studio@example.com".into(),
                portfolio: Some(" ".into()),
                reason: "天氣插件\n\n日曆插件".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            applied.application.map(|application| application.state),
            Some(DeveloperApplicationStatus::Pending)
        );
        assert_eq!(
            store.asked(),
            [Request::Post(
                APPLICATIONS.into(),
                json!({"displayName": "Sky Studio", "contact": "studio@example.com", "reason": "天氣插件\n\n日曆插件"})
            )]
        );
        for (field, application) in [
            (
                "displayName",
                ApplyAsDeveloper {
                    display_name: "x".repeat(41),
                    contact: "a".into(),
                    portfolio: None,
                    reason: "r".into(),
                },
            ),
            (
                "contact",
                ApplyAsDeveloper {
                    display_name: "Sky".into(),
                    contact: "a\nb".into(),
                    portfolio: None,
                    reason: "r".into(),
                },
            ),
            (
                "portfolio",
                ApplyAsDeveloper {
                    display_name: "Sky".into(),
                    contact: "a".into(),
                    portfolio: Some("p".repeat(501)),
                    reason: "r".into(),
                },
            ),
            (
                "reason",
                ApplyAsDeveloper {
                    display_name: "Sky".into(),
                    contact: "a".into(),
                    portfolio: None,
                    reason: "  ".into(),
                },
            ),
        ] {
            let error = apply(&Store::answering(Vec::new()), application)
                .await
                .unwrap_err();
            assert_eq!(error.param("field"), Some(field));
        }
    }

    #[tokio::test]
    async fn a_developer_comes_back_as_the_app_says_it() {
        let approved = json!({
            "application": null,
            "developer": {"id": "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f", "name": "Sky Studio", "tier": "regular", "state": "suspended"},
        });
        let state = application(&Store::answering(vec![Ok(approved)]))
            .await
            .unwrap();
        assert!(state.developer.is_some_and(|developer| developer.suspended));
    }

    #[tokio::test]
    async fn the_stores_refusals_become_the_apps() {
        for (code, params, expected) in [
            ("application_pending", vec![], ErrorCode::ApplicationPending),
            ("already_developer", vec![], ErrorCode::AlreadyDeveloper),
            ("store_suspended", vec![], ErrorCode::StoreSuspended),
            (
                "rate_limited",
                vec![("retryAfter", "60")],
                ErrorCode::RateLimited,
            ),
            (
                "invalid_request",
                vec![("field", "reason")],
                ErrorCode::InvalidRequest,
            ),
        ] {
            let store = Store::answering(vec![Err(refusal(code, &params))]);
            let error = apply(
                &store,
                ApplyAsDeveloper {
                    display_name: "Sky".into(),
                    contact: "a".into(),
                    portfolio: None,
                    reason: "r".into(),
                },
            )
            .await
            .unwrap_err();
            assert_eq!(error.code, expected, "{code}");
        }
        let error = refused(&refusal("too_many_keys", &[("limit", "10")]), None);
        assert_eq!(
            (error.code, error.param("limit")),
            (ErrorCode::TooManyKeys, Some("10"))
        );
        let odd = refused(&refusal("invalid_request", &[("field", "<b>")]), None);
        assert_eq!(odd.param("field"), None);
    }

    #[tokio::test]
    async fn keys_never_carry_the_key_but_when_made() {
        let mut listed = key("active");
        listed["secret"] = json!("cmdk_EXAMPLE-not-a-real-key");
        let store = Store::answering(vec![Ok(json!({"items": [listed]}))]);
        let keys = keys(&store).await.unwrap();
        assert_eq!(keys.len(), 1);
        assert!(!serde_json::to_string(&keys).unwrap().contains("not-a-real"));

        let made = json!({"key": key("active"), "secret": "cmdk_EXAMPLE-not-a-real-key"});
        let store = Store::answering(vec![Ok(made)]);
        let created = create_key(
            &store,
            NewDeveloperKey {
                name: " MacBook ".into(),
                scopes: vec![
                    DeveloperKeyScope::StatsRead,
                    DeveloperKeyScope::PluginsWrite,
                    DeveloperKeyScope::StatsRead,
                ],
                expires_in_days: 90,
            },
        )
        .await
        .unwrap();
        assert!(created.secret.starts_with("cmdk_"));
        assert_eq!(
            store.asked(),
            [Request::Post(
                KEYS.into(),
                json!({"name": "MacBook", "scopes": ["plugins:write", "stats:read"], "expiresInDays": 90})
            )]
        );
        for (field, new) in [
            (
                "name",
                NewDeveloperKey {
                    name: String::new(),
                    scopes: vec![DeveloperKeyScope::StatsRead],
                    expires_in_days: 1,
                },
            ),
            (
                "scopes",
                NewDeveloperKey {
                    name: "k".into(),
                    scopes: Vec::new(),
                    expires_in_days: 1,
                },
            ),
            (
                "expiresInDays",
                NewDeveloperKey {
                    name: "k".into(),
                    scopes: vec![DeveloperKeyScope::StatsRead],
                    expires_in_days: 181,
                },
            ),
        ] {
            let error = create_key(&Store::answering(Vec::new()), new)
                .await
                .unwrap_err();
            assert_eq!(error.param("field"), Some(field));
        }
    }

    #[tokio::test]
    async fn a_key_is_revoked_by_its_id() {
        let store = Store::answering(vec![Ok(key("revoked"))]);
        let revoked = revoke_key(&store, "3b1f0c2e-8d7a-4e6b-9c5d-2a1f0e9d8c7b")
            .await
            .unwrap();
        assert_eq!(revoked.state, DeveloperKeyState::Revoked);
        assert_eq!(
            store.asked(),
            [Request::Delete(format!(
                "{KEYS}/3b1f0c2e-8d7a-4e6b-9c5d-2a1f0e9d8c7b"
            ))]
        );
        let error = revoke_key(&Store::answering(Vec::new()), "../applications/me")
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    }
}
