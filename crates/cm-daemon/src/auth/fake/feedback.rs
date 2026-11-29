//! Bug reports: started, uploaded in chunks, checked (backend `docs/api.md` §4.11). Tests read
//! back what arrived to see what left the computer.

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::failure::Failure;
use super::http::{Call, Reply};
use super::state::State;

const MAX_BUNDLE: u64 = 25 * 1024 * 1024;
const MAX_CHUNK: u64 = 4 * 1024 * 1024;

/// A report as the stand-in server keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeFeedback {
    pub id: String,
    pub reference: String,
    pub user_id: String,
    pub kind: String,
    pub title: String,
    pub description: String,
    pub account: Option<(String, String)>,
    /// `{os, arch, language}` as sent.
    pub system: Value,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    /// `(size, sha256)` the app announced.
    pub bundle: Option<(u64, String)>,
    /// What arrived so far.
    pub received: Vec<u8>,
    /// `uploading` or `new`.
    pub status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewReport {
    kind: String,
    title: String,
    description: String,
    account: Option<AccountRef>,
    #[serde(default)]
    system: Value,
    bundle: Option<BundleRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountRef {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleRef {
    size: u64,
    sha256: String,
}

pub(super) fn is_chunk_path(path: &str) -> bool {
    matches!(
        path.trim_start_matches('/')
            .split('/')
            .collect::<Vec<_>>()
            .as_slice(),
        ["v1", "feedback", _, "content"]
    )
}

pub(super) fn create(state: &mut State, user_id: &str, call: &Call) -> Result<Reply, Failure> {
    let report: NewReport = call.json()?;
    if !matches!(report.kind.as_str(), "bug" | "suggestion") {
        return Err(Failure::invalid("kind").with_param("field", "kind"));
    }
    let title_chars = report.title.trim().chars().count();
    if title_chars == 0 || title_chars > 120 {
        return Err(Failure::invalid("title").with_param("field", "title"));
    }
    if let Some(bundle) = &report.bundle
        && !(1..=MAX_BUNDLE).contains(&bundle.size)
    {
        return Err(Failure::new("feedback_too_large", "too large")
            .with_param("limit", MAX_BUNDLE)
            .with_status(hyper::StatusCode::PAYLOAD_TOO_LARGE));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let reference = id.replace('-', "")[..8].to_ascii_uppercase();
    let status = if report.bundle.is_some() {
        "uploading"
    } else {
        "new"
    };
    state.feedback.push(FakeFeedback {
        id: id.clone(),
        reference: reference.clone(),
        user_id: user_id.to_owned(),
        kind: report.kind,
        title: report.title,
        description: report.description,
        account: report.account.map(|account| (account.id, account.name)),
        system: report.system,
        app_version: call.header("x-cm-app-version").map(str::to_owned),
        platform: call.header("x-cm-platform").map(str::to_owned),
        bundle: report.bundle.map(|bundle| (bundle.size, bundle.sha256)),
        received: Vec::new(),
        status: status.to_owned(),
    });
    Reply::json(&json!({
        "id": id, "reference": reference, "status": status,
        "receivedBytes": 0, "maxChunkBytes": MAX_CHUNK,
    }))
}

fn mine<'a>(
    state: &'a mut State,
    user_id: &str,
    id: &str,
) -> Result<&'a mut FakeFeedback, Failure> {
    state
        .feedback
        .iter_mut()
        .find(|report| report.id == id && report.user_id == user_id)
        .ok_or_else(Failure::not_found)
}

pub(super) fn content(
    state: &mut State,
    user_id: &str,
    id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    match state.feedback_chunk_failure {
        Some(0) => {
            state.feedback_chunk_failure = None;
            return Err(Failure::internal("injected chunk failure"));
        }
        Some(successes) => state.feedback_chunk_failure = Some(successes - 1),
        None => {}
    }
    let report = mine(state, user_id, id)?;
    let offset: u64 = call
        .query("offset")
        .and_then(|offset| offset.parse().ok())
        .ok_or_else(|| Failure::invalid("offset").with_param("field", "offset"))?;
    let received = report.received.len() as u64;
    let length = call.body.len() as u64;
    if length == 0 || length > MAX_CHUNK {
        return Err(Failure::invalid("body").with_param("field", "body"));
    }
    if offset + length <= received {
        return Reply::json(&json!({"receivedBytes": received}));
    }
    if report.status != "uploading" {
        return Err(conflict("status"));
    }
    if offset != received {
        return Err(conflict("offset").with_param("receivedBytes", received));
    }
    let size = report.bundle.as_ref().map_or(0, |bundle| bundle.0);
    if offset + length > size {
        return Err(Failure::invalid("body").with_param("field", "body"));
    }
    report.received.extend_from_slice(&call.body);
    Reply::json(&json!({"receivedBytes": report.received.len()}))
}

pub(super) fn complete(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    let report = mine(state, user_id, id)?;
    if report.status == "uploading" {
        let (size, sha256) = report.bundle.clone().unwrap_or_default();
        let received = report.received.len() as u64;
        if received != size {
            return Err(conflict("incomplete")
                .with_param("receivedBytes", received)
                .with_param("size", size));
        }
        let digest: String = Sha256::digest(&report.received)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if digest != sha256 {
            report.received.clear();
            return Err(conflict("checksum"));
        }
        report.status = "new".to_owned();
    }
    Reply::json(&json!({"id": report.id, "reference": report.reference, "status": "new"}))
}

pub(super) fn cancel(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    let status = mine(state, user_id, id)?.status.clone();
    if status != "uploading" {
        return Err(conflict("status"));
    }
    state.feedback.retain(|report| report.id != id);
    Ok(Reply::Empty)
}

fn conflict(reason: &str) -> Failure {
    Failure::new("conflict", "conflict")
        .with_param("reason", reason)
        .with_status(hyper::StatusCode::CONFLICT)
}
