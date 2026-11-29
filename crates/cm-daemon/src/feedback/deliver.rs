//! Sending a fixed choice: pack it once, create the server's report once, upload what the
//! server lacks. Shared by the report form and by Claude's own reports.

use std::path::PathBuf;

use cm_model::redact::Counts;
use cm_proto::{ApiError, ErrorCode, Event, FeedbackPhase, FeedbackProgress, FeedbackReceipt};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::stage::Staged;
use super::upload::{self, NewReport};
use super::{MAX_BUNDLE_BYTES, Sent, pack};
use crate::daemon::Daemon;

/// What a submission sends, fixed before anything is packed.
pub(super) struct Plan {
    pub(super) entries: Vec<pack::Entry>,
    pub(super) manifest: Value,
    pub(super) fingerprint: String,
    pub(super) report: NewReport,
    pub(super) dir: PathBuf,
    pub(super) cancel: CancellationToken,
    pub(super) sent: Option<Sent>,
}

/// One attached file as `manifest.json` lists it.
pub(super) fn listing(staged: &Staged) -> Value {
    json!({
        "path": staged.item.name,
        "kind": staged.item.kind,
        "size": staged.item.size,
        "date": staged.item.date,
        "process": staged.item.process,
        "account": staged.item.instance,
        "truncated": staged.item.truncated,
        "redactions": staged.item.redactions,
    })
}

/// The masks applied across the attached files, by name, for `manifest.json`.
pub(super) fn redaction_totals(counts: &Counts) -> Value {
    counts
        .0
        .iter()
        .map(|(mask, count)| (mask.name().to_owned(), json!(count)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// Packs (once per choice), creates the server's report (once) and uploads what is missing.
/// Returns what to remember for another try.
pub(super) async fn run(
    daemon: &Daemon,
    draft: &str,
    plan: Plan,
) -> (Result<FeedbackReceipt, ApiError>, Option<Sent>) {
    let Plan {
        entries,
        manifest,
        fingerprint,
        mut report,
        dir,
        cancel,
        sent,
    } = plan;
    let mut sent = match sent {
        Some(sent) if sent.fingerprint == fingerprint => sent,
        stale => {
            if let Some(remote) = stale.and_then(|sent| sent.remote)
                && !remote.is_complete
            {
                upload::abandon(daemon, &remote.id).await;
            }
            Sent {
                fingerprint,
                packed: None,
                remote: None,
            }
        }
    };
    let bundle = dir.join("bundle.zip");
    if !entries.is_empty() && sent.packed.is_none() {
        publish(daemon, draft, FeedbackPhase::Packing, 0, 0);
        let target = bundle.clone();
        let packed =
            tokio::task::spawn_blocking(move || pack::write(&target, &entries, &manifest)).await;
        match packed {
            Ok(Ok(packed)) => sent.packed = Some(packed),
            Ok(Err(error)) => {
                tracing::warn!(%error, "a report could not be packed");
                return (
                    Err(ApiError::internal("the report could not be packed")),
                    Some(sent),
                );
            }
            Err(_) => {
                return (
                    Err(ApiError::internal("the report could not be packed")),
                    Some(sent),
                );
            }
        }
    }
    if let Some(packed) = &sent.packed {
        if packed.size > MAX_BUNDLE_BYTES {
            return (
                Err(super::too_large(Some(packed.size), MAX_BUNDLE_BYTES)),
                Some(sent),
            );
        }
        report.bundle = Some(upload::BundleRef {
            size: packed.size,
            sha256: packed.sha256.clone(),
        });
    }
    if cancel.is_cancelled() {
        return (
            Err(ApiError::new(ErrorCode::Cancelled, "stopped")),
            Some(sent),
        );
    }
    let mut remote = match sent.remote.take() {
        Some(remote) => remote,
        None => match upload::create(daemon, &report).await {
            Ok(remote) => remote,
            Err(error) => return (Err(error), Some(sent)),
        },
    };
    if remote.is_complete {
        let receipt = FeedbackReceipt {
            id: remote.id.clone(),
            reference: remote.reference.clone(),
        };
        return (Ok(receipt), None);
    }
    let size = sent.packed.as_ref().map_or(0, |packed| packed.size);
    let result = upload::send(daemon, draft, &bundle, size, &mut remote, &cancel).await;
    match result {
        Ok(receipt) => (Ok(receipt), None),
        Err(stopped) => {
            if !stopped.is_gone {
                sent.remote = Some(remote);
            }
            (Err(stopped.error), Some(sent))
        }
    }
}

fn publish(daemon: &Daemon, draft: &str, phase: FeedbackPhase, sent: u64, total: u64) {
    daemon
        .events
        .publish(Event::FeedbackProgress(FeedbackProgress {
            draft: draft.to_owned(),
            phase,
            sent_bytes: sent,
            total_bytes: total,
        }));
}
