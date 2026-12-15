//! Requests to the store's developer API (`/v1/developer/*`) as the member signed in, behind a
//! trait the tests answer. The member's session never leaves the daemon: Claude and the settings
//! page only ever see what the store answered.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_proto::{ApiError, ErrorCode};
use serde_json::Value;

use crate::auth::client::Call;
use crate::auth::{Auth, Refusal};

/// The most of an answer read: a page of long comments fits.
const ANSWER_LIMIT: usize = 1024 * 1024;
/// A chunk of a source zip or a picture, sent as a whole.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// One request, its path relative to the store's origin.
#[derive(Clone, PartialEq)]
pub(crate) enum Request {
    Get(String),
    Post(String, Value),
    /// A POST with nothing but its path, such as `finish`.
    PostEmpty(String),
    Patch(String, Value),
    Put(String, Value),
    Delete(String),
    /// Bytes as they are: a chunk of a source zip, or a picture.
    PutBytes {
        path: String,
        bytes: Vec<u8>,
        content_type: &'static str,
    },
}

impl Request {
    pub(crate) fn path(&self) -> &str {
        match self {
            Self::Get(path)
            | Self::Post(path, _)
            | Self::PostEmpty(path)
            | Self::Patch(path, _)
            | Self::Put(path, _)
            | Self::Delete(path)
            | Self::PutBytes { path, .. } => path,
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Self::Get(_) => "GET",
            Self::Post(..) | Self::PostEmpty(_) => "POST",
            Self::Patch(..) => "PATCH",
            Self::Put(..) | Self::PutBytes { .. } => "PUT",
            Self::Delete(_) => "DELETE",
        }
    }
}

impl std::fmt::Debug for Request {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PutBytes { bytes, .. } => {
                write!(formatter, "PUT {} ({} bytes)", self.path(), bytes.len())
            }
            _ => write!(formatter, "{} {}", self.verb(), self.path()),
        }
    }
}

/// The store, as the member signed in.
#[async_trait]
pub(crate) trait StoreApi: Send + Sync {
    /// The store's JSON answer (`null` when it had no body), or its refusal.
    async fn send(&self, request: Request) -> Result<Value, Refusal>;
}

/// [`StoreApi`] through the member's session.
pub(crate) struct MemberApi {
    auth: Arc<Auth>,
}

impl MemberApi {
    pub(crate) fn new(auth: Arc<Auth>) -> Self {
        Self { auth }
    }
}

#[async_trait]
impl StoreApi for MemberApi {
    async fn send(&self, request: Request) -> Result<Value, Refusal> {
        if !self.auth.is_signed_in() {
            return Err(local(ApiError::new(
                ErrorCode::AuthRequired,
                "sign in to Claude Manager first",
            )));
        }
        let call = match request {
            Request::Get(path) => Call::get(path),
            Request::Post(path, body) => Call::post(path, &body),
            Request::PostEmpty(path) => Call::post_empty(path),
            Request::Patch(path, body) => Call::patch(path, &body),
            Request::Put(path, body) => Call::put(path, &body),
            Request::Delete(path) => Call::delete(path),
            Request::PutBytes {
                path,
                bytes,
                content_type,
            } => Call::put_raw(path, bytes, content_type).timeout(UPLOAD_TIMEOUT),
        };
        let bytes = self.auth.authed_detailed(call.limit(ANSWER_LIMIT)).await?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| {
            tracing::warn!("the store's developer API answered something that is not JSON");
            local(ApiError::internal("the store's answer was not understood"))
        })
    }
}

/// A refusal the store never gave: the request did not get there.
pub(crate) fn local(error: ApiError) -> Refusal {
    Refusal {
        error,
        code: None,
        params: BTreeMap::new(),
    }
}

/// `path` with the pairs that have a value as its query, each encoded.
pub(crate) fn with_query(path: &str, pairs: &[(&str, Option<String>)]) -> String {
    let given: Vec<(&str, &str)> = pairs
        .iter()
        .filter_map(|(name, value)| value.as_deref().map(|value| (*name, value)))
        .collect();
    if given.is_empty() {
        return path.to_owned();
    }
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(given)
        .finish();
    format!("{path}?{query}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_encoded() {
        assert_eq!(
            with_query("/v1/developer/plugins", &[("cursor", None)]),
            "/v1/developer/plugins"
        );
        assert_eq!(
            with_query(
                "/v1/developer/plugins/x/comments",
                &[
                    ("sort", Some("new".into())),
                    ("root", None),
                    ("cursor", Some("a&b=c".into()))
                ]
            ),
            "/v1/developer/plugins/x/comments?sort=new&cursor=a%26b%3Dc"
        );
    }

    #[test]
    fn a_chunk_is_shown_by_its_size() {
        let request = Request::PutBytes {
            path: "/v1/developer/avatar".into(),
            bytes: vec![1, 2, 3],
            content_type: "image/png",
        };
        assert_eq!(format!("{request:?}"), "PUT /v1/developer/avatar (3 bytes)");
    }
}
