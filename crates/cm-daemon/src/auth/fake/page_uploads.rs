//! Share page uploads (backend `docs/api.md` §4.17): a page's zip announced, sent in chunks
//! from where the server is, dropped, and used up when a page is made of it.

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::failure::Failure;
use super::http::{Call, Reply};
use super::state::State;

const MAX_UPLOAD: u64 = 21 * 1024 * 1024;
const MAX_CHUNK: u64 = 4 * 1024 * 1024;
const UPLOADS_PER_HOUR: usize = 30;
const UNFINISHED: usize = 3;

pub(super) struct Upload {
    id: String,
    user_id: String,
    size: u64,
    sha256: String,
    received: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewUpload {
    size: u64,
    sha256: String,
}

pub(super) fn is_chunk_path(path: &str) -> bool {
    matches!(
        path.trim_start_matches('/')
            .split('/')
            .collect::<Vec<_>>()
            .as_slice(),
        ["v1", "pages", "uploads", _, "content"]
    )
}

pub(super) fn start_upload(
    state: &mut State,
    user_id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    let upload: NewUpload = call.json()?;
    if !(1..=MAX_UPLOAD).contains(&upload.size) || upload.sha256.len() != 64 {
        return Err(Failure::invalid("size").with_param("field", "size"));
    }
    let now = state.now();
    let hour_ago = now - SignedDuration::from_hours(1);
    let pages = &mut state.pages;
    pages.started.retain(|(_, at)| *at > hour_ago);
    let mine: Vec<Timestamp> = pages
        .started
        .iter()
        .filter(|(owner, _)| owner == user_id)
        .map(|(_, at)| *at)
        .collect();
    if mine.len() >= UPLOADS_PER_HOUR {
        let oldest = mine.iter().min().copied().unwrap_or(now);
        let retry = (oldest + SignedDuration::from_hours(1)).duration_since(now);
        return Err(Failure::new("rate_limited", "too many uploads")
            .with_param("retryAfter", retry.as_secs().max(1)));
    }
    if pages
        .uploads
        .iter()
        .filter(|upload| upload.user_id == user_id)
        .count()
        >= UNFINISHED
    {
        return Err(conflict("unfinished"));
    }
    pages.started.push((user_id.to_owned(), now));
    let id = uuid::Uuid::new_v4().to_string();
    pages.uploads.push(Upload {
        id: id.clone(),
        user_id: user_id.to_owned(),
        size: upload.size,
        sha256: upload.sha256,
        received: Vec::new(),
    });
    Reply::json(&json!({"id": id, "receivedBytes": 0, "maxChunkBytes": MAX_CHUNK}))
}

fn upload_of<'a>(state: &'a mut State, user_id: &str, id: &str) -> Result<&'a mut Upload, Failure> {
    state
        .pages
        .uploads
        .iter_mut()
        .find(|upload| upload.id == id && upload.user_id == user_id)
        .ok_or_else(Failure::not_found)
}

pub(super) fn chunk(
    state: &mut State,
    user_id: &str,
    id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    let upload = upload_of(state, user_id, id)?;
    let offset: u64 = call
        .query("offset")
        .and_then(|offset| offset.parse().ok())
        .ok_or_else(|| Failure::invalid("offset").with_param("field", "offset"))?;
    let received = upload.received.len() as u64;
    let length = call.body.len() as u64;
    if length == 0 || length > MAX_CHUNK {
        return Err(Failure::invalid("body").with_param("field", "body"));
    }
    if offset != received {
        return Err(conflict("offset").with_param("received", received));
    }
    if offset + length > upload.size {
        return Err(Failure::invalid("body").with_param("field", "body"));
    }
    upload.received.extend_from_slice(&call.body);
    Reply::json(&json!({"receivedBytes": upload.received.len()}))
}

pub(super) fn drop_upload(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    upload_of(state, user_id, id)?;
    state.pages.uploads.retain(|upload| upload.id != id);
    Ok(Reply::Empty)
}

/// The files of the finished upload `id`, which is used up.
pub(super) fn take_upload(
    state: &mut State,
    user_id: &str,
    id: &str,
) -> Result<Vec<(String, Vec<u8>)>, Failure> {
    let upload = upload_of(state, user_id, id)?;
    let received = upload.received.len() as u64;
    if received != upload.size {
        return Err(conflict("incomplete").with_param("received", received));
    }
    let digest: String = Sha256::digest(&upload.received)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest != upload.sha256 {
        state.pages.uploads.retain(|upload| upload.id != id);
        return Err(conflict("checksum"));
    }
    let files = super::page_bundle::open(&upload.received)?;
    state.pages.uploads.retain(|upload| upload.id != id);
    Ok(files)
}

pub(super) fn conflict(reason: &str) -> Failure {
    Failure::new("conflict", "conflict").with_param("reason", reason)
}
