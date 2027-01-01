//! Giving an account agy, and taking it out again (`crate::providers`).

use std::io;

use cm_model::{Instance, InstanceId};
use cm_proto::ApiError;
use jiff::Timestamp;

use super::AGY;
use crate::daemon::Daemon;
use crate::errors::internal;
use crate::instance::{InstanceHandle, up};
use crate::providers::accounts::Removed;
use crate::providers::{
    current, end_conversations, ensure_other, ensure_unused, remove_conversations,
};

/// Under the account's folder: what is kept of each of its conversations with agy.
const COPIES: &str = "agy-conversations";

/// Gives the account agy: its Linux installs it now, or when it starts next. An account that has
/// it already tries once more what failed to be installed. Never starts Linux.
pub(super) async fn add(daemon: &Daemon, id: InstanceId) -> Result<Instance, ApiError> {
    let lock = daemon.instance_update_lock(id);
    let _changing = lock.lock().await;
    let (instance, handle) = current(daemon, id).await?;
    if instance.has_antigravity {
        let known = daemon.agy.known(id);
        if let Some(account) = handle.account()
            && known.is_some_and(|known| known.has_failed_to_install())
        {
            account.want_agy();
        }
        return Ok(instance);
    }
    save(daemon, &handle, id, true).await
}

/// Takes agy out of the account's Linux, which starts for it, and then from the account, with its
/// sign-in and the key; with `deletes_records` its conversations go too, there and here. What of
/// `~/.gemini` it shares with other programs stays. Refused while something still goes on with it.
pub(super) async fn remove(
    daemon: &Daemon,
    instance: &Instance,
    deletes_records: bool,
) -> Result<Removed, ApiError> {
    let id = instance.id;
    // Linux does not start for what would be refused.
    ensure_unused(daemon, id, AGY).await?;
    let (_, handle) = current(daemon, id).await?;
    let _linux = up(instance, &handle, &daemon.auth).await?;
    // Not before Linux is up: a start may take it.
    let lock = daemon.instance_update_lock(id);
    let _changing = lock.lock().await;
    let (instance, _) = current(daemon, id).await?;
    // Another removal may have taken it out meanwhile, and left the records there.
    let has_agy = instance.has_antigravity;
    if !has_agy && !deletes_records {
        return Ok(Removed {
            instance,
            set_aside: None,
        });
    }
    ensure_other(&instance, AGY)?;
    ensure_unused(daemon, id, AGY).await?;
    let account = handle
        .account()
        .ok_or_else(|| ApiError::not_found("account", id))?;
    if has_agy {
        daemon.agy.give_up_sign_in(id).await;
        end_conversations(daemon, id, AGY).await;
    }
    let removed: Result<_, ApiError> = async {
        let set_aside = account.remove_agy(deletes_records).await?;
        if deletes_records {
            remove_conversations(daemon, id, AGY).await;
            delete_records(daemon, id).await?;
        }
        let instance = save(daemon, &handle, id, false).await?;
        Ok(Removed {
            instance,
            set_aside,
        })
    }
    .await;
    if removed.is_ok() {
        daemon.agy.forget(id);
    } else if has_agy {
        // The account has it still, so what is gone of it comes back; who was signed in does not.
        account.want_agy();
        daemon.agy.look_soon(id);
    }
    removed
}

/// What is kept of the conversations here: the copies first, for the list still names them where
/// that fails, and asking again goes on from there.
async fn delete_records(daemon: &Daemon, id: InstanceId) -> Result<(), ApiError> {
    let folder = daemon.paths.instance_dir(id).join(COPIES);
    tokio::task::spawn_blocking(move || match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    })
    .await
    .map_err(|error| internal("deleting kept conversations stopped", &error))?
    .map_err(|error| {
        internal(
            "could not delete what was kept of the conversations",
            &error,
        )
    })?;
    daemon
        .store
        .call(move |store| store.forget_provider(id, AGY))
        .await
}

/// Saves whether the account has agy. By the time this answers its status goes by it too.
async fn save(
    daemon: &Daemon,
    handle: &InstanceHandle,
    id: InstanceId,
    has_agy: bool,
) -> Result<Instance, ApiError> {
    let now = Timestamp::now();
    let instance = daemon
        .store
        .call(move |store| store.set_has_antigravity(id, has_agy, now))
        .await?;
    handle.config_changed(instance.clone(), false);
    let mut status = handle.watch_status();
    let _ = status
        .wait_for(|status| {
            let is_shown = status.providers.iter().any(|shown| shown.provider == AGY);
            is_shown == has_agy
        })
        .await;
    if !has_agy {
        // Its lists have none of its conversations with it any more.
        crate::conversations::index_changed(daemon, id);
    }
    crate::providers::changed(daemon, &instance).await;
    tracing::info!(instance = %id, has_agy, "changed whether an account has agy");
    Ok(instance)
}
