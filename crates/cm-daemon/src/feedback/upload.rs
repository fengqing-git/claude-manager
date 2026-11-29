//! Sending a report to the account server (backend `docs/api.md` §4.11): the report first,
//! then its zip in chunks, then a request to check it. A failed send keeps what the server
//! already has, so trying again continues from there.

use std::io::SeekFrom;
use std::path::Path;
use std::time::Duration;

use cm_proto::{ApiError, ErrorCode, Event, FeedbackPhase, FeedbackProgress, FeedbackReceipt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::auth::Refusal;
use crate::auth::client::Call;
use crate::daemon::Daemon;

/// The most sent in one request: small enough that progress moves and a retry is cheap.
const CHUNK_BYTES: u64 = 1024 * 1024;
/// Tries per request while the server can't be reached.
const ATTEMPTS: u32 = 3;
const RETRY_AFTER: Duration = Duration::from_secs(1);
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Rounds of upload and check before giving up (a damaged upload is sent once more).
const ROUNDS: usize = 3;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NewReport {
    pub(super) kind: &'static str,
    pub(super) title: String,
    pub(super) description: String,
    pub(super) account: Option<AccountRef>,
    pub(super) system: SystemRef,
    pub(super) bundle: Option<BundleRef>,
}

#[derive(Debug, Serialize)]
pub(super) struct AccountRef {
    pub(super) id: String,
    pub(super) name: String,
}

#[derive(Debug, Serialize)]
pub(super) struct SystemRef {
    pub(super) os: String,
    pub(super) arch: String,
    pub(super) language: String,
}

#[derive(Debug, Serialize)]
pub(super) struct BundleRef {
    pub(super) size: u64,
    pub(super) sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    id: String,
    reference: String,
    status: String,
    #[serde(default)]
    received_bytes: u64,
    #[serde(default)]
    max_chunk_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Received {
    received_bytes: u64,
}

#[derive(Debug, Deserialize)]
struct Completed {
    id: String,
    reference: String,
}

/// A report the server knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Remote {
    pub(super) id: String,
    pub(super) reference: String,
    pub(super) received: u64,
    pub(super) chunk: u64,
    pub(super) is_complete: bool,
}

/// Why a send stopped.
#[derive(Debug)]
pub(super) struct Stopped {
    pub(super) error: ApiError,
    /// The server no longer has the report: the next try starts over.
    pub(super) is_gone: bool,
}

impl From<ApiError> for Stopped {
    fn from(error: ApiError) -> Self {
        Self {
            error,
            is_gone: false,
        }
    }
}

pub(super) async fn create(daemon: &Daemon, report: &NewReport) -> Result<Remote, ApiError> {
    let call = Call::post("/v1/feedback", report);
    let bytes = daemon
        .auth
        .authed_detailed(call)
        .await
        .map_err(client_error)?;
    let created: Created = decode(&bytes)?;
    if !is_id(&created.id) || !is_reference(&created.reference) {
        return Err(malformed());
    }
    Ok(Remote {
        is_complete: created.status == "new",
        id: created.id,
        reference: created.reference,
        received: created.received_bytes,
        chunk: match created.max_chunk_bytes {
            0 => CHUNK_BYTES,
            limit => limit.min(CHUNK_BYTES),
        },
    })
}

/// Uploads what the server lacks and asks it to check the whole.
pub(super) async fn send(
    daemon: &Daemon,
    draft: &str,
    bundle: &Path,
    size: u64,
    remote: &mut Remote,
    cancel: &CancellationToken,
) -> Result<FeedbackReceipt, Stopped> {
    let mut progress = Progress::new(daemon, draft, size);
    for _ in 0..ROUNDS {
        upload(daemon, bundle, size, remote, cancel, &mut progress).await?;
        progress.publish(FeedbackPhase::Finishing, size, true);
        let call = Call::post(format!("/v1/feedback/{}/complete", remote.id), &json!({}));
        match attempt(daemon, call, cancel).await {
            Ok(bytes) => {
                let done: Completed = decode(&bytes)?;
                remote.is_complete = true;
                return Ok(FeedbackReceipt {
                    id: done.id,
                    reference: done.reference,
                });
            }
            Err(refusal) if refusal.is("conflict") => match refusal.param("reason") {
                // The zip arrived damaged; the server dropped it.
                Some("checksum") => remote.received = 0,
                Some("incomplete") => remote.received = received_param(&refusal)?,
                _ => return Err(stopped(refusal)),
            },
            Err(refusal) => return Err(stopped(refusal)),
        }
    }
    Err(ApiError::internal("the server kept refusing the report's attachments").into())
}

async fn upload(
    daemon: &Daemon,
    bundle: &Path,
    size: u64,
    remote: &mut Remote,
    cancel: &CancellationToken,
    progress: &mut Progress<'_>,
) -> Result<(), Stopped> {
    let mut file = tokio::fs::File::open(bundle)
        .await
        .map_err(|_| ApiError::internal("the packed report could not be read"))?;
    while remote.received < size {
        let offset = remote.received;
        let length = remote.chunk.min(size - offset);
        let mut bytes = vec![0; usize::try_from(length).unwrap_or(usize::MAX)];
        file.seek(SeekFrom::Start(offset))
            .await
            .and(file.read_exact(&mut bytes).await.map(|_| ()))
            .map_err(|_| ApiError::internal("the packed report could not be read"))?;
        let call = Call::put_raw(
            format!("/v1/feedback/{}/content?offset={offset}", remote.id),
            bytes,
            "application/octet-stream",
        );
        remote.received = match attempt(daemon, call, cancel).await {
            Ok(answer) => decode::<Received>(&answer)?.received_bytes,
            Err(refusal) if refusal.is("conflict") && refusal.param("reason") == Some("offset") => {
                received_param(&refusal)?
            }
            Err(refusal) => return Err(stopped(refusal)),
        };
        if remote.received > size {
            return Err(malformed().into());
        }
        progress.publish(FeedbackPhase::Uploading, remote.received, false);
    }
    Ok(())
}

/// One request, tried again a few times while the server can't be reached.
async fn attempt(
    daemon: &Daemon,
    call: Call,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, Refusal> {
    let mut wait = RETRY_AFTER;
    for remaining in (0..ATTEMPTS).rev() {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        match daemon.auth.authed_detailed(call.clone()).await {
            Err(refusal)
                if remaining > 0
                    && refusal.code.is_none()
                    && refusal.error.code == ErrorCode::ServerUnreachable =>
            {
                tokio::select! {
                    () = cancel.cancelled() => return Err(cancelled()),
                    () = tokio::time::sleep(wait) => {}
                }
                wait *= 2;
            }
            other => return other,
        }
    }
    Err(cancelled())
}

/// Tells the server a report being sent was abandoned. Best effort.
pub(super) async fn abandon(daemon: &Daemon, id: &str) {
    let call = Call::delete(format!("/v1/feedback/{id}"));
    if let Err(refusal) = daemon.auth.authed_detailed(call).await {
        tracing::debug!(code = %refusal.error.code, "could not withdraw an unfinished report");
    }
}

fn stopped(refusal: Refusal) -> Stopped {
    Stopped {
        is_gone: refusal.is("not_found"),
        error: client_error(refusal),
    }
}

/// What a client sees: the server's size limit reads as this app's own error.
pub(super) fn client_error(refusal: Refusal) -> ApiError {
    if refusal.is("feedback_too_large") {
        let limit = refusal
            .param("limit")
            .and_then(|limit| limit.parse().ok())
            .unwrap_or(super::MAX_BUNDLE_BYTES);
        return super::too_large(None, limit);
    }
    refusal.error
}

fn received_param(refusal: &Refusal) -> Result<u64, Stopped> {
    refusal
        .param("receivedBytes")
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| malformed().into())
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(bytes).map_err(|_| malformed())
}

fn malformed() -> ApiError {
    ApiError::internal("the account server's answer was not understood")
}

fn cancelled() -> Refusal {
    Refusal {
        error: ApiError::new(ErrorCode::Cancelled, "sending the report was stopped"),
        code: None,
        params: std::collections::BTreeMap::new(),
    }
}

fn is_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

fn is_reference(reference: &str) -> bool {
    (4..=16).contains(&reference.len())
        && reference
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

/// `feedback.progress` events, at most four a second.
struct Progress<'a> {
    daemon: &'a Daemon,
    draft: &'a str,
    total: u64,
    last: Option<Instant>,
}

impl<'a> Progress<'a> {
    fn new(daemon: &'a Daemon, draft: &'a str, total: u64) -> Self {
        Self {
            daemon,
            draft,
            total,
            last: None,
        }
    }

    fn publish(&mut self, phase: FeedbackPhase, sent: u64, always: bool) {
        let now = Instant::now();
        let is_due = self
            .last
            .is_none_or(|last| now.duration_since(last) >= PROGRESS_EVERY);
        if !(always || is_due || sent >= self.total) {
            return;
        }
        self.last = Some(now);
        self.daemon
            .events
            .publish(Event::FeedbackProgress(FeedbackProgress {
                draft: self.draft.to_owned(),
                phase,
                sent_bytes: sent,
                total_bytes: self.total,
            }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_what_the_server_names_a_report() {
        assert!(is_reference("K7M2Q9XD"));
        assert!(!is_reference("k7m2q9xd"));
        assert!(!is_reference("K7M2/../X"));
        assert!(!is_reference("AB"));
        assert!(is_id("7c9e6679-7425-40de-944b-e07fc1f90ae7"));
        assert!(!is_id("../etc"));
    }
}
