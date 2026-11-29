//! The delivery endpoints of the backend (`/v1/deliveries`, `/v1/managed-accounts`), as the
//! contract between server and app describes them: an admin's upload becomes a delivery for
//! one user and platform, the app claims and imports it once, and imported ones become managed
//! accounts whose proxy the admin may replace.

use std::sync::Arc;

use hyper::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::failure::Failure;
use super::http::{Call, Reply};
use super::releases::Sabotage;
use super::state::State;

/// Failed deliveries are offered again until this many attempts.
const ATTEMPTS: u32 = 5;

pub(super) struct Delivery {
    pub(super) id: String,
    pub(super) user_id: String,
    pub(super) platform: String,
    pub(super) file_name: String,
    pub(super) bytes: Option<Arc<Vec<u8>>>,
    pub(super) sha256: String,
    pub(super) password: Option<String>,
    pub(super) status: String,
    pub(super) attempts: u32,
    pub(super) last_code: Option<String>,
    pub(super) account_id: Option<String>,
    pub(super) account_name: Option<String>,
    pub(super) revision: u64,
    pub(super) proxy: Option<Value>,
    /// Sent as `proxyLink` while `proxy` is unset: whichever the admin set last.
    pub(super) proxy_link: Option<String>,
    pub(super) applied_revision: Option<u64>,
}

/// What a test sees of a delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeDelivery {
    pub status: String,
    pub attempts: u32,
    pub last_code: Option<String>,
    pub account_id: Option<String>,
    pub account_name: Option<String>,
    /// The last proxy revision the app acknowledged.
    pub applied_revision: Option<u64>,
    /// The file and password are deleted once imported.
    pub has_file: bool,
}

impl Delivery {
    pub(super) fn new(
        user_id: String,
        platform: &str,
        file_name: &str,
        bytes: Vec<u8>,
        password: &str,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            user_id,
            platform: platform.to_owned(),
            file_name: file_name.to_owned(),
            sha256: hex(&Sha256::digest(&bytes)),
            bytes: Some(Arc::new(bytes)),
            password: Some(password.to_owned()),
            status: "pending".to_owned(),
            attempts: 0,
            last_code: None,
            account_id: None,
            account_name: None,
            revision: 0,
            proxy: None,
            proxy_link: None,
            applied_revision: None,
        }
    }

    pub(super) fn snapshot(&self) -> FakeDelivery {
        FakeDelivery {
            status: self.status.clone(),
            attempts: self.attempts,
            last_code: self.last_code.clone(),
            account_id: self.account_id.clone(),
            account_name: self.account_name.clone(),
            applied_revision: self.applied_revision,
            has_file: self.bytes.is_some(),
        }
    }

    fn is_offered(&self) -> bool {
        self.status == "pending" || (self.status == "failed" && self.attempts < ATTEMPTS)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResultBody {
    status: String,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    account_name: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Deserialize)]
struct Applied {
    revision: u64,
}

/// `GET /v1/deliveries?platform=`.
pub(super) fn list(state: &State, user_id: &str, call: &Call) -> Result<Reply, Failure> {
    let platform = call
        .query("platform")
        .filter(|platform| super::routes::PLATFORMS.contains(&platform.as_str()))
        .ok_or_else(|| Failure::invalid("platform must be macos-arm64 or windows-x64"))?;
    let deliveries: Vec<Value> = state
        .deliveries
        .iter()
        .filter(|delivery| {
            delivery.user_id == user_id && delivery.platform == platform && delivery.is_offered()
        })
        .map(|delivery| {
            json!({
                "id": delivery.id,
                "platform": delivery.platform,
                "fileName": delivery.file_name,
                "size": delivery.bytes.as_ref().map_or(0, |bytes| bytes.len()),
                "sha256": delivery.sha256,
                "createdAt": "2026-11-16T00:00:00Z",
            })
        })
        .collect();
    Reply::json(&json!({ "deliveries": deliveries }))
}

/// `GET /v1/deliveries/{id}/file`, with `Range: bytes=N-`.
pub(super) fn file(
    state: &mut State,
    user_id: &str,
    id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    let sabotage = state.sabotage.take();
    let delivery = owned(state, user_id, id)?;
    let whole = delivery.bytes.clone().ok_or_else(Failure::not_found)?;
    let mut bytes = whole.as_ref().clone();
    let start = call
        .header("range")
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
        .and_then(|start| start.parse::<usize>().ok());
    match sabotage {
        Some(Sabotage::Tamper) => {
            if let Some(last) = bytes.last_mut() {
                *last ^= 0xff;
            }
        }
        Some(Sabotage::CutAfter(length)) => bytes.truncate(length),
        None => {}
    }
    let total = whole.len();
    match start {
        Some(start) if start >= total => Err(Failure::invalid("range not satisfiable")
            .with_status(StatusCode::RANGE_NOT_SATISFIABLE)),
        Some(start) => Ok(Reply::Download {
            bytes: bytes.get(start..).unwrap_or_default().to_vec(),
            range: Some((start, total)),
        }),
        None => Ok(Reply::Download { bytes, range: None }),
    }
}

/// `POST /v1/deliveries/{id}/claim`.
pub(super) fn claim(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    let delivery = owned_mut(state, user_id, id)?;
    if !delivery.is_offered() {
        return Err(Failure::new("conflict", "the delivery is not pending")
            .with_status(StatusCode::CONFLICT));
    }
    let password = delivery.password.clone().ok_or_else(Failure::not_found)?;
    delivery.status = "importing".to_owned();
    Reply::json(&json!({ "password": password }))
}

/// `POST /v1/deliveries/{id}/result`.
pub(super) fn result(
    state: &mut State,
    user_id: &str,
    id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    let body: ResultBody = call.json()?;
    let delivery = owned_mut(state, user_id, id)?;
    match body.status.as_str() {
        "imported" => {
            let (Some(account_id), Some(account_name)) = (body.account_id, body.account_name)
            else {
                return Err(Failure::invalid("accountId and accountName are required"));
            };
            delivery.status = "imported".to_owned();
            delivery.account_id = Some(account_id);
            delivery.account_name = Some(account_name);
            delivery.bytes = None;
            delivery.password = None;
        }
        "failed" => {
            let code = body
                .code
                .filter(|code| !code.is_empty() && code.len() <= 64)
                .ok_or_else(|| Failure::invalid("a failure needs its code"))?;
            delivery.status = "failed".to_owned();
            delivery.attempts += 1;
            delivery.last_code = Some(code);
        }
        _ => return Err(Failure::invalid("status must be imported or failed")),
    }
    Reply::json(&json!({}))
}

/// `GET /v1/managed-accounts`.
pub(super) fn managed(state: &State, user_id: &str) -> Result<Reply, Failure> {
    let accounts: Vec<Value> = state
        .deliveries
        .iter()
        .filter(|delivery| delivery.user_id == user_id && delivery.status == "imported")
        .map(|delivery| {
            json!({
                "deliveryId": delivery.id,
                "accountId": delivery.account_id,
                "proxyRevision": delivery.revision,
                "proxy": delivery.proxy,
                "proxyLink": delivery.proxy.is_none().then_some(&delivery.proxy_link),
            })
        })
        .collect();
    Reply::json(&json!({ "accounts": accounts }))
}

/// `POST /v1/managed-accounts/{deliveryId}/proxy-applied`.
pub(super) fn applied(
    state: &mut State,
    user_id: &str,
    id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    let body: Applied = call.json()?;
    let delivery = owned_mut(state, user_id, id)?;
    if delivery.status != "imported" || body.revision > delivery.revision {
        return Err(Failure::invalid("no such revision"));
    }
    delivery.applied_revision = Some(body.revision);
    Reply::json(&json!({}))
}

impl super::FakeAccountServer {
    /// The admin sets a managed account's proxy as a share link or Xray JSON, which
    /// bumps its revision.
    pub fn set_delivery_proxy_link(&self, id: &str, link: &str) {
        let mut state = self.lock();
        let delivery = state
            .deliveries
            .iter_mut()
            .find(|delivery| delivery.id == id)
            .unwrap_or_else(|| panic!("no delivery {id}"));
        delivery.proxy = None;
        delivery.proxy_link = Some(link.to_owned());
        delivery.revision += 1;
    }
}

fn owned<'a>(state: &'a State, user_id: &str, id: &str) -> Result<&'a Delivery, Failure> {
    state
        .deliveries
        .iter()
        .find(|delivery| delivery.id == id && delivery.user_id == user_id)
        .ok_or_else(Failure::not_found)
}

fn owned_mut<'a>(
    state: &'a mut State,
    user_id: &str,
    id: &str,
) -> Result<&'a mut Delivery, Failure> {
    state
        .deliveries
        .iter_mut()
        .find(|delivery| delivery.id == id && delivery.user_id == user_id)
        .ok_or_else(Failure::not_found)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
