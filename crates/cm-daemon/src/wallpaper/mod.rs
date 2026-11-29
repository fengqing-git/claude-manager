//! The app's wallpaper: `wallpaper.beginUpload`, `wallpaper.uploadChunk`, `wallpaper.set`,
//! `wallpaper.clear` and `wallpaper.get`.
//!
//! The picture is `wallpaper.jpg` in the data folder; the preferences keep only its version
//! (`wallpaper.version`), so every window learns of a change through `prefs.changed` and
//! fetches the picture once per version.

pub(crate) mod file;
pub(crate) mod picture;
pub(crate) mod upload;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::Preferences;
use cm_proto::{
    ApiError, BeginWallpaperUpload, SetWallpaper, WALLPAPER_CHUNK_BYTES, Wallpaper, WallpaperChunk,
    WallpaperQuery, WallpaperUpload,
};

use crate::avatar::picture::invalid;
use crate::daemon::Daemon;
use crate::errors::{Chain, api, internal};
use crate::handlers::preferences::{announce, record_wallpaper};

/// What `maxEdge` may ask for.
const SHOWN_EDGES: std::ops::RangeInclusive<u32> = 256..=16_384;

pub(crate) fn begin_upload(
    daemon: &Daemon,
    params: BeginWallpaperUpload,
) -> Result<WallpaperUpload, ApiError> {
    let upload = daemon.wallpaper_uploads.begin(params.size)?;
    Ok(WallpaperUpload { upload })
}

pub(crate) async fn upload_chunk(daemon: &Daemon, params: WallpaperChunk) -> Result<(), ApiError> {
    if params.data.len() as u64 > WALLPAPER_CHUNK_BYTES.div_ceil(3) * 4 + 4 {
        return Err(
            ApiError::invalid_request("a chunk holds 1 byte to 4 MiB").with_param("field", "data")
        );
    }
    let uploads = daemon.wallpaper_uploads.clone();
    tokio::task::spawn_blocking(move || {
        let bytes = STANDARD
            .decode(params.data.trim())
            .map_err(|_| invalid("the picture is not base64"))?;
        uploads.append(&params.upload, params.offset, &bytes)
    })
    .await
    .map_err(api)?
}

pub(crate) async fn set(daemon: &Daemon, params: SetWallpaper) -> Result<Preferences, ApiError> {
    let bytes = daemon.wallpaper_uploads.finish(&params.upload)?;
    let picture = picture::prepare(bytes).await?;
    let _updating = daemon.wallpaper_updates.lock().await;
    let previous = daemon.preferences.borrow().wallpaper.version.clone();
    let folder = daemon.paths.data_dir().to_owned();
    let (version, width, height, bytes) = (
        picture.version,
        picture.width,
        picture.height,
        picture.jpeg.len(),
    );
    let staged = {
        let folder = folder.clone();
        let jpeg = picture.jpeg;
        tokio::task::spawn_blocking(move || file::stage(&folder, &jpeg))
            .await
            .map_err(api)?
            .map_err(|error| internal("could not save the wallpaper", &error))?
    };
    record_wallpaper(daemon, Some(version.clone())).await?;
    let published = tokio::task::spawn_blocking(move || file::publish(staged, &folder))
        .await
        .map_err(api)?;
    if let Err(error) = published {
        // A change of another preference meanwhile may have shown the version that failed.
        let restored = match record_wallpaper(daemon, previous).await {
            Ok(()) => announce(daemon).await.map(drop),
            Err(undo) => Err(undo),
        };
        if let Err(undo) = restored {
            tracing::warn!(code = %undo.code, "could not restore the previous wallpaper's version");
        }
        return Err(internal("could not save the wallpaper", &error));
    }
    tracing::info!(version, width, height, bytes, "set the wallpaper");
    announce(daemon).await
}

pub(crate) async fn clear(daemon: &Daemon) -> Result<Preferences, ApiError> {
    let _updating = daemon.wallpaper_updates.lock().await;
    let had_one = daemon.preferences.borrow().wallpaper.version.is_some();
    if had_one {
        record_wallpaper(daemon, None).await?;
    }
    remove_file(daemon).await;
    if had_one {
        tracing::info!("cleared the wallpaper");
        announce(daemon).await
    } else {
        Ok(daemon.preferences.borrow().clone())
    }
}

/// Removes `wallpaper.jpg`, for a caller holding `wallpaper_updates` once no version names it.
pub(crate) async fn remove_file(daemon: &Daemon) {
    let folder = daemon.paths.data_dir().to_owned();
    let removed = tokio::task::spawn_blocking(move || file::remove(&folder))
        .await
        .map_err(api);
    match removed {
        Ok(Ok(())) => {}
        // No version names it, so nothing shows it; the next wallpaper replaces it.
        Ok(Err(error)) => {
            tracing::warn!(error = %Chain(&error), "could not remove the wallpaper");
        }
        Err(error) => tracing::warn!(code = %error.code, "could not remove the wallpaper"),
    }
}

pub(crate) async fn get(
    daemon: &Daemon,
    query: WallpaperQuery,
) -> Result<Option<Wallpaper>, ApiError> {
    if let Some(edge) = query.max_edge
        && !SHOWN_EDGES.contains(&edge)
    {
        return Err(ApiError::invalid_request(format!(
            "maxEdge must be between {} and {} pixels",
            SHOWN_EDGES.start(),
            SHOWN_EDGES.end()
        ))
        .with_param("field", "maxEdge"));
    }
    if daemon.preferences.borrow().wallpaper.version.is_none() {
        return Ok(None);
    }
    let folder = daemon.paths.data_dir().to_owned();
    let read = tokio::task::spawn_blocking(move || {
        file::read(&folder).map(|jpeg| jpeg.and_then(picture::kept))
    })
    .await
    .map_err(api)?;
    let kept = match read {
        Ok(Some(kept)) => kept,
        Ok(None) => return Ok(None),
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not read the wallpaper");
            return Ok(None);
        }
    };
    let Some(shown) = picture::shown(kept, query.max_edge).await? else {
        return Ok(None);
    };
    let wallpaper = tokio::task::spawn_blocking(move || shown.into_wallpaper())
        .await
        .map_err(api)?;
    Ok(Some(wallpaper))
}
