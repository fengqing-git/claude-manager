//! Account pictures: `instance.setAvatar`, `instance.clearAvatar` and `instance.avatar`.
//!
//! The picture is `avatar.png` in the account's folder; the database keeps only its version
//! (`instances.avatar`), so every window learns of a change through `instance.changed` and
//! fetches the picture once per version.

pub(crate) mod copy;
pub(crate) mod file;
pub(crate) mod phone;
pub(crate) mod picture;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::InstanceId;
use cm_proto::{
    ApiError, Event, InstanceAvatar, InstanceTarget, InstanceView, MAX_AVATAR_INPUT_BYTES,
    SetInstanceAvatar,
};

use crate::daemon::Daemon;
use crate::errors::{Chain, api, internal};
use crate::resolve;
use crate::views::instance_view;

pub(crate) async fn set(
    daemon: &Daemon,
    params: SetInstanceAvatar,
) -> Result<InstanceView, ApiError> {
    if params.image.len() as u64 > MAX_AVATAR_INPUT_BYTES.div_ceil(3) * 4 + 4 {
        return Err(picture::invalid("the picture is larger than 10 MB"));
    }
    let bytes = STANDARD
        .decode(params.image.trim())
        .map_err(|_| picture::invalid("the picture is not base64"))?;
    drop(params.image);
    let id = resolve::instance(daemon, &params.instance).await?.id;
    let picture = picture::prepare(bytes, params.crop).await?;
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    let previous = current_version(daemon, id).await?;
    let folder = daemon.paths.instance_dir(id);
    let staged = {
        let folder = folder.clone();
        tokio::task::spawn_blocking(move || {
            file::ensure_folder(&folder)?;
            file::stage(&folder, &picture.png)
        })
        .await
        .map_err(api)?
        .map_err(|error| internal("could not save the account's picture", &error))?
    };
    let version = picture.version;
    record(daemon, id, Some(version.clone())).await?;
    let published = tokio::task::spawn_blocking(move || file::publish(staged, &folder))
        .await
        .map_err(api)?;
    if let Err(error) = published {
        if let Err(undo) = record(daemon, id, previous).await {
            tracing::warn!(instance = %id, code = %undo.code, "could not restore the previous picture's version");
        }
        return Err(internal("could not save the account's picture", &error));
    }
    tracing::info!(instance = %id, version, "set an account's picture");
    announce(daemon, id).await
}

pub(crate) async fn clear(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<InstanceView, ApiError> {
    let id = resolve::instance(daemon, &params.instance).await?.id;
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    if current_version(daemon, id).await?.is_some() {
        record(daemon, id, None).await?;
    }
    let folder = daemon.paths.instance_dir(id);
    let removed = tokio::task::spawn_blocking(move || file::remove(&folder))
        .await
        .map_err(api)?;
    if let Err(error) = removed {
        // The version is gone, so nothing shows the file; the next picture replaces it.
        tracing::warn!(instance = %id, error = %Chain(&error), "could not remove an account's picture");
    }
    announce(daemon, id).await
}

pub(crate) async fn get(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<Option<InstanceAvatar>, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    if instance.avatar.is_none() {
        return Ok(None);
    }
    let folder = daemon.paths.instance_dir(instance.id);
    let read = tokio::task::spawn_blocking(move || file::read(&folder))
        .await
        .map_err(api)?;
    let png = match read {
        Ok(png) => png,
        Err(error) => {
            tracing::warn!(instance = %instance.id, error = %Chain(&error), "could not read an account's picture");
            None
        }
    };
    Ok(png.map(|png| InstanceAvatar {
        version: picture::version_of(&png),
        data_url: format!("data:image/png;base64,{}", STANDARD.encode(&png)),
    }))
}

async fn current_version(daemon: &Daemon, id: InstanceId) -> Result<Option<String>, ApiError> {
    daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .map(|instance| instance.avatar)
        .ok_or_else(|| ApiError::not_found("account", id))
}

async fn record(daemon: &Daemon, id: InstanceId, version: Option<String>) -> Result<(), ApiError> {
    daemon
        .store
        .call(move |store| store.set_instance_avatar(id, version.as_deref()))
        .await
}

/// Tells every window, and the account's actor, about the new version.
async fn announce(daemon: &Daemon, id: InstanceId) -> Result<InstanceView, ApiError> {
    let instance = daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    if let Some(handle) = daemon.instances.get(id) {
        handle.config_changed(instance.clone(), false);
    }
    let view = instance_view(daemon, instance).await;
    daemon
        .events
        .publish(Event::InstanceChanged(Box::new(view.clone())));
    Ok(view)
}
