//! The share server's client API (backend `docs/api.md`, share pages), as the signed-in person:
//! resumable uploads of a page's zip, then pages made from them. Answers are checked before
//! anything uses them; an id only ever goes into a path once it is a UUID.

use std::sync::Arc;

use async_trait::async_trait;
use cm_proto::{ApiError, SharePage, SharePageStatus, SharePageUsage};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::auth::client::Call;
use crate::auth::{Auth, Refusal};

/// Pages one listing may hold; far more than a person may have.
const MAX_LISTED: usize = 1000;

/// What the daemon asks of the share server.
#[async_trait]
pub(crate) trait Server: Send + Sync + 'static {
    /// Who is signed in: `None` when nobody is, `Some(None)` when someone is but the server
    /// has not said who yet (a sign-in kept from before whose details were lost).
    fn signed_in_user(&self) -> Option<Option<String>>;
    fn is_signed_in(&self) -> bool {
        self.signed_in_user().is_some()
    }
    async fn start_upload(&self, size: u64, sha256: &str) -> Result<Upload, Refusal>;
    /// Sends `bytes` at `offset`; answers how much the server now has.
    async fn send_chunk(&self, upload: &str, offset: u64, bytes: Vec<u8>) -> Result<u64, Refusal>;
    /// Best effort: an upload that will not be used.
    async fn drop_upload(&self, upload: &str);
    async fn create(&self, page: &NewPage) -> Result<Page, Refusal>;
    async fn change(&self, id: &str, change: &Change) -> Result<Page, Refusal>;
    async fn list(&self) -> Result<Listing, Refusal>;
    async fn delete(&self, id: &str) -> Result<(), Refusal>;
}

/// An upload the server started.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Upload {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) received_bytes: u64,
    #[serde(default)]
    pub(crate) max_chunk_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewPage {
    pub(crate) upload_id: String,
    pub(crate) title: String,
    pub(crate) expires_at: Option<Timestamp>,
    pub(crate) account: Option<AccountRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AccountRef {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// A change to a page; what is `None` stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) title: Option<String>,
    pub(crate) upload_id: Option<String>,
    /// `Some(None)`: never expires.
    pub(crate) expires_at: Option<Option<Timestamp>>,
    pub(crate) enabled: Option<bool>,
}

impl Change {
    fn body(&self) -> Value {
        let mut body = Map::new();
        if let Some(title) = &self.title {
            body.insert("title".into(), Value::from(title.as_str()));
        }
        if let Some(upload) = &self.upload_id {
            body.insert("uploadId".into(), Value::from(upload.as_str()));
        }
        if let Some(expires_at) = &self.expires_at {
            let value = expires_at.map_or(Value::Null, |at| Value::from(at.to_string()));
            body.insert("expiresAt".into(), value);
        }
        if let Some(enabled) = self.enabled {
            body.insert("enabled".into(), Value::from(enabled));
        }
        Value::Object(body)
    }
}

/// A page as the server describes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    pub(crate) id: String,
    pub(crate) slug: String,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) locked: bool,
    pub(crate) status: SharePageStatus,
    pub(crate) expires_at: Option<Timestamp>,
    pub(crate) created_at: Timestamp,
    pub(crate) updated_at: Timestamp,
    pub(crate) bytes: u64,
    pub(crate) files: u32,
    #[serde(default)]
    pub(crate) account: Option<AccountRef>,
}

impl Page {
    fn is_sound(&self) -> bool {
        is_id(&self.id)
            && is_slug(&self.slug)
            && url::Url::parse(&self.url).is_ok_and(|url| matches!(url.scheme(), "https" | "http"))
            && self.title.chars().count() <= 1000
    }

    pub(crate) fn view(&self) -> SharePage {
        SharePage {
            id: self.id.clone(),
            url: self.url.clone(),
            title: self.title.clone(),
            enabled: self.enabled,
            locked: self.locked,
            status: self.status,
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            bytes: self.bytes,
            files: self.files,
            account: self.account.as_ref().map(|account| account.name.clone()),
        }
    }
}

/// Every page of the person, newest change first, and their allowance.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Listing {
    pub(crate) pages: Vec<Page>,
    pub(crate) usage: Usage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Usage {
    pub(crate) pages: u32,
    pub(crate) bytes: u64,
    pub(crate) quota_bytes: u64,
    pub(crate) max_pages: u32,
}

impl Usage {
    pub(crate) fn view(self) -> SharePageUsage {
        SharePageUsage {
            pages: self.pages,
            bytes: self.bytes,
            quota_bytes: self.quota_bytes,
            max_pages: self.max_pages,
        }
    }
}

pub(crate) fn is_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.hyphenated().to_string() == id)
}

pub(crate) fn is_slug(slug: &str) -> bool {
    slug.len() == 12
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// The share server reached through the Claude Manager sign-in.
pub(crate) struct AuthServer {
    auth: Arc<Auth>,
}

impl AuthServer {
    pub(crate) fn new(auth: Arc<Auth>) -> Self {
        Self { auth }
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, call: Call) -> Result<T, Refusal> {
        let bytes = self.auth.authed_detailed(call).await?;
        serde_json::from_slice(&bytes).map_err(|_| malformed())
    }

    async fn page(&self, call: Call) -> Result<Page, Refusal> {
        let page: Page = self.json(call).await?;
        page.is_sound().then_some(page).ok_or_else(malformed)
    }
}

#[async_trait]
impl Server for AuthServer {
    fn signed_in_user(&self) -> Option<Option<String>> {
        self.auth.signed_in_user()
    }

    async fn start_upload(&self, size: u64, sha256: &str) -> Result<Upload, Refusal> {
        let body = serde_json::json!({"size": size, "sha256": sha256});
        let upload: Upload = self.json(Call::post("/v1/pages/uploads", &body)).await?;
        is_id(&upload.id).then_some(upload).ok_or_else(malformed)
    }

    async fn send_chunk(&self, upload: &str, offset: u64, bytes: Vec<u8>) -> Result<u64, Refusal> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Received {
            received_bytes: u64,
        }
        let call = Call::put_raw(
            format!(
                "/v1/pages/uploads/{}/content?offset={offset}",
                checked(upload)?
            ),
            bytes,
            "application/octet-stream",
        );
        Ok(self.json::<Received>(call).await?.received_bytes)
    }

    async fn drop_upload(&self, upload: &str) {
        let Ok(upload) = checked(upload) else { return };
        let call = Call::delete(format!("/v1/pages/uploads/{upload}"));
        if let Err(refusal) = self.auth.authed_detailed(call).await {
            tracing::debug!(code = %refusal.error.code, "could not drop an unused page upload");
        }
    }

    async fn create(&self, page: &NewPage) -> Result<Page, Refusal> {
        self.page(Call::post("/v1/pages", page)).await
    }

    async fn change(&self, id: &str, change: &Change) -> Result<Page, Refusal> {
        let path = format!("/v1/pages/{}", checked(id)?);
        self.page(Call::patch(path, &change.body())).await
    }

    async fn list(&self) -> Result<Listing, Refusal> {
        let listing: Listing = self.json(Call::get("/v1/pages")).await?;
        if listing.pages.len() > MAX_LISTED || !listing.pages.iter().all(Page::is_sound) {
            return Err(malformed());
        }
        Ok(listing)
    }

    async fn delete(&self, id: &str) -> Result<(), Refusal> {
        let call = Call::delete(format!("/v1/pages/{}", checked(id)?));
        self.auth.authed_detailed(call).await.map(|_| ())
    }
}

fn checked(id: &str) -> Result<&str, Refusal> {
    if is_id(id) {
        Ok(id)
    } else {
        Err(local(ApiError::not_found("share page", id)))
    }
}

pub(crate) fn local(error: ApiError) -> Refusal {
    Refusal {
        error,
        code: None,
        params: std::collections::BTreeMap::new(),
    }
}

fn malformed() -> Refusal {
    local(ApiError::internal(
        "the share server's answer was not understood",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_name_only_what_changes() {
        assert_eq!(Change::default().body(), serde_json::json!({}));
        let never = Change {
            expires_at: Some(None),
            ..Change::default()
        };
        assert_eq!(never.body(), serde_json::json!({"expiresAt": null}));
        let at: Timestamp = "2026-12-01T00:00:00Z".parse().unwrap();
        let all = Change {
            title: Some("Demo".into()),
            upload_id: Some("u".into()),
            expires_at: Some(Some(at)),
            enabled: Some(false),
        };
        assert_eq!(
            all.body(),
            serde_json::json!({"title": "Demo", "uploadId": "u", "expiresAt": "2026-12-01T00:00:00Z", "enabled": false})
        );
    }

    #[test]
    fn answers_are_checked_before_use() {
        let page = serde_json::json!({
            "id": "7c9e6679-7425-40de-944b-e07fc1f90ae7", "slug": "k3v9q2m7x1ab",
            "url": "https://cmc.moe/k3v9q2m7x1ab", "title": "Demo", "enabled": true,
            "locked": false, "status": "expired", "expiresAt": "2026-11-21T00:00:00Z",
            "createdAt": "2026-11-20T00:00:00Z", "updatedAt": "2026-11-20T01:00:00Z",
            "bytes": 1234, "files": 3, "account": {"id": "a", "name": "Work"}, "extra": 1
        });
        let parsed: Page = serde_json::from_value(page.clone()).unwrap();
        assert!(parsed.is_sound());
        let view = parsed.view();
        assert_eq!(view.status, SharePageStatus::Expired);
        assert_eq!(view.account.as_deref(), Some("Work"));
        for (field, value) in [
            ("id", "../etc"),
            ("slug", "K3V9Q2M7X1AB"),
            ("url", "javascript:alert(1)"),
        ] {
            let mut broken = page.clone();
            broken[field] = Value::from(value);
            let parsed: Page = serde_json::from_value(broken).unwrap();
            assert!(!parsed.is_sound(), "{field}");
        }
        assert!(is_id("7c9e6679-7425-40de-944b-e07fc1f90ae7"));
        assert!(!is_id("7C9E6679-7425-40DE-944B-E07FC1F90AE7"));
        assert!(!is_id("7c9e6679742540de944be07fc1f90ae7"));
        assert!(checked("x/../y").is_err());
    }
}
