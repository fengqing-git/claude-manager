//! One delivery from listed to imported: room on the disk, the download, the
//! claim of its password, the ordinary account import, and the result told to the server.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_proto::{ApiError, DeliveryState, DeliveryUpdate, ErrorCode, Event};

use super::download::{self, DownloadError, Files};
use super::wire::{self, Delivery, Outcome};
use crate::auth::client::Call;
use crate::daemon::Daemon;

/// Room left on the disk beyond the download and its extracted copy.
const DISK_MARGIN: u64 = 1 << 30;
/// Broken connections resumed within one check before waiting for the next.
const RESUMES: usize = 3;
/// At most four progress events a second.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// How handling a delivery ended.
pub(super) enum Handled {
    Imported,
    /// Reported to the server as failed; the server counts it as an attempt.
    Failed(ApiError),
    /// Nothing happened worth reporting (offline, busy); tried again at the next check.
    Later,
}

pub(super) async fn handle(daemon: &Arc<Daemon>, files: &Files, delivery: &Delivery) -> Handled {
    if delivery.platform != crate::auth::device::manifest_platform() {
        return Handled::Later;
    }
    let id = delivery.id.clone();
    let existing = daemon
        .store
        .call(move |store| store.managed_account_for_delivery(&id))
        .await;
    match existing {
        // Imported before, but the server was never told.
        Ok(Some(_)) => {
            super::managed::report_unreported(daemon).await;
            files.remove(&delivery.id).await;
            return Handled::Later;
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(code = %error.code, "could not look up a delivery");
            return Handled::Later;
        }
    }
    let handled = import(daemon, files, delivery).await;
    if !matches!(handled, Handled::Later) {
        files.remove(&delivery.id).await;
    }
    handled
}

async fn import(daemon: &Arc<Daemon>, files: &Files, delivery: &Delivery) -> Handled {
    if let Err(error) = has_room(daemon, delivery).await {
        return Handled::Failed(error);
    }
    let path = match fetch(daemon, files, delivery).await {
        Ok(path) => path,
        Err(handled) => return handled,
    };
    // The copy is checked before its password is asked for, so a claim leads to an import.
    let Ok(admission) = crate::account_archive::try_admit() else {
        tracing::info!(delivery = %delivery.id, "another account copy is being made; importing later");
        return Handled::Later;
    };
    let claim = Call::post(
        format!("/v1/deliveries/{}/claim", delivery.id),
        &serde_json::json!({}),
    );
    let password = match daemon.auth.authed_bytes(claim).await {
        Ok(bytes) => match wire::claimed(&wire::wiped(bytes)) {
            Ok(password) => password,
            Err(error) => return Handled::Failed(error),
        },
        Err(error) => {
            tracing::info!(delivery = %delivery.id, code = %error.code, "could not claim a delivery");
            return Handled::Later;
        }
    };
    publish(daemon, delivery, DeliveryState::Importing, |_| {});
    let imported = crate::account_archive::import_admitted(
        Arc::clone(daemon),
        admission,
        path,
        password,
        crate::account_archive::ImportOrigin::Delivery(delivery.id.clone()),
    )
    .await;
    match imported {
        Ok(imported) => {
            tracing::info!(delivery = %delivery.id, instance = %imported.id, "imported a delivered account");
            super::managed::report_imported(
                daemon,
                &delivery.id,
                imported.id,
                imported.name.as_str(),
            )
            .await;
            publish(daemon, delivery, DeliveryState::Imported, |update| {
                update.instance = Some(imported.id);
                update.account_name = Some(imported.name.as_str().to_owned());
            });
            Handled::Imported
        }
        Err(error) => Handled::Failed(error),
    }
}

/// Whether the disk has room for the download and the account made from it.
async fn has_room(daemon: &Daemon, delivery: &Delivery) -> Result<(), ApiError> {
    let data = daemon.paths.data_dir().to_owned();
    let free = tokio::task::spawn_blocking(move || cm_platform::volume_info(&data))
        .await
        .ok()
        .and_then(Result::ok)
        .map(|volume| volume.available_bytes);
    // The download and the copy the import extracts from it, side by side.
    let needed = delivery.size.saturating_mul(2).saturating_add(DISK_MARGIN);
    if free.is_some_and(|free| free < needed) {
        return Err(ApiError::new(
            ErrorCode::NotEnoughDisk,
            "not enough free disk space for the delivered account",
        ));
    }
    Ok(())
}

async fn fetch(
    daemon: &Arc<Daemon>,
    files: &Files,
    delivery: &Delivery,
) -> Result<std::path::PathBuf, Handled> {
    let last = std::sync::Mutex::new(None::<Instant>);
    let progress = |held: u64| {
        let now = Instant::now();
        let mut last = last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_done = held >= delivery.size;
        if !is_done && last.is_some_and(|sent| now.duration_since(sent) < PROGRESS_INTERVAL) {
            return;
        }
        *last = Some(now);
        let percent = u8::try_from(held.saturating_mul(100) / delivery.size.max(1)).unwrap_or(100);
        publish(daemon, delivery, DeliveryState::Downloading, |update| {
            update.percent = Some(percent.min(100));
        });
    };
    let mut attempts = 0;
    loop {
        attempts += 1;
        match download::fetch(&daemon.auth, files, delivery, &progress).await {
            Ok(path) => return Ok(path),
            Err(DownloadError::Interrupted(_)) if attempts < RESUMES => {
                tracing::info!(delivery = %delivery.id, "a delivery's download broke off; resuming");
            }
            Err(DownloadError::Interrupted(_)) => {
                tracing::info!(delivery = %delivery.id, "a delivery's download broke off; resuming at the next check");
                return Err(Handled::Later);
            }
            Err(DownloadError::Refused(error)) => {
                tracing::warn!(delivery = %delivery.id, code = %error.code, "the server refused a delivery's download");
                return Err(Handled::Failed(
                    ApiError::new(ErrorCode::DownloadFailed, "the server refused the download")
                        .with_param("component", &delivery.file_name),
                ));
            }
            Err(DownloadError::Mismatch(what)) => {
                tracing::warn!(delivery = %delivery.id, what, "a delivery's download does not match");
                return Err(Handled::Failed(
                    ApiError::new(ErrorCode::ChecksumMismatch, "the download is damaged")
                        .with_param("component", &delivery.file_name),
                ));
            }
            Err(DownloadError::Io(error)) => {
                tracing::warn!(delivery = %delivery.id, %error, "could not write a delivery's download");
                let code = if error.kind() == std::io::ErrorKind::StorageFull {
                    ErrorCode::NotEnoughDisk
                } else {
                    ErrorCode::DownloadFailed
                };
                return Err(Handled::Failed(
                    ApiError::new(code, "could not write the download")
                        .with_param("component", &delivery.file_name),
                ));
            }
        }
    }
}

/// Tells the server a delivery failed; whether it heard.
pub(super) async fn report_failed(daemon: &Daemon, id: &str, code: &str) -> bool {
    let call = Call::post(
        format!("/v1/deliveries/{id}/result"),
        &Outcome::Failed {
            code: code.to_owned(),
        },
    );
    match daemon.auth.authed_bytes(call).await {
        Ok(_) => true,
        Err(error) => {
            tracing::info!(delivery = %id, code = %error.code, "could not report a failed delivery");
            false
        }
    }
}

pub(super) fn publish(
    daemon: &Daemon,
    delivery: &Delivery,
    state: DeliveryState,
    fill: impl FnOnce(&mut DeliveryUpdate),
) {
    let mut update = DeliveryUpdate {
        id: delivery.id.clone(),
        file_name: delivery.file_name.clone(),
        state,
        percent: None,
        instance: None,
        account_name: None,
        error: None,
    };
    fill(&mut update);
    daemon
        .events
        .publish(Event::DeliveryChanged(Box::new(update)));
}
