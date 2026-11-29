use std::path::Path;
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
use std::sync::Arc;

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
use cm_proto::ErrorCode;
use cm_proto::{ApiError, BrowserLeftOut};
use tokio_util::sync::CancellationToken;

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
use super::browser_snapshot;
use super::browser_snapshot::Snapshot;
use super::error::{ArchiveError, Context, Role};
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
use super::files;
use super::format::Manifest;
use crate::daemon::Daemon;
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
use crate::errors::api;

pub(super) async fn prepare(
    daemon: &Daemon,
    manifest: &mut Manifest,
    root: &Path,
    workspace: Option<&Path>,
    token: &CancellationToken,
) -> Result<(Option<Snapshot>, BrowserLeftOut), ApiError> {
    if manifest.browser.is_none() {
        return Ok((None, BrowserLeftOut::default()));
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    )))]
    {
        let _ = (daemon, root, workspace, token);
        Err(ArchiveError::Platform.into())
    }
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    {
        let id = manifest.instance.id;
        let identity = daemon
            .store
            .call(move |store| store.browser_identity(id))
            .await?;
        #[cfg(windows)]
        let folder = {
            let data = daemon.paths.data_dir().to_owned();
            tokio::task::spawn_blocking(move || super::workspace::conversion_folder(&data))
                .await
                .map_err(api)??
        };
        #[cfg(windows)]
        let workspace = workspace.and(Some(folder.path()));
        let copied = copy_profile(
            Arc::clone(&daemon.secrets),
            identity,
            manifest,
            root,
            workspace,
            token,
        )
        .await?;
        let (snapshot, left_out) = copied
            .map_or((None, BrowserLeftOut::default()), |(snapshot, left_out)| {
                (Some(snapshot), left_out)
            });
        #[cfg(windows)]
        let snapshot = snapshot.map(|snapshot| snapshot.removing(folder));
        Ok((snapshot, left_out))
    }
}

/// Copies the source profile into the workspace and converts only that copy to the archive key.
/// Also returns the device-bound sign-ins the conversion left out.
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
pub(super) async fn copy_profile(
    secrets: Arc<dyn cm_platform::SecretStore>,
    identity: cm_store::BrowserIdentity,
    manifest: &mut Manifest,
    root: &Path,
    workspace: Option<&Path>,
    token: &CancellationToken,
) -> Result<Option<(Snapshot, BrowserLeftOut)>, ApiError> {
    let Some(browser) = &mut manifest.browser else {
        return Ok(None);
    };
    let id = manifest.instance.id;
    super::error::unchanged(
        identity.seed.as_slice() == browser.seed.as_slice(),
        "source browser identity changed",
    )?;
    let source = root.join("browser");
    let parent = workspace
        .ok_or_else(|| ApiError::internal("missing browser copy workspace"))?
        .join(id.to_string());
    let preparation_token = token.clone();
    let snapshot = tokio::task::spawn_blocking(move || {
        match std::fs::symlink_metadata(&source) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).role(Role::BrowserProfile),
            Ok(_) => {}
        }
        files::make_directory(&parent).role(Role::Workspace)?;
        browser_snapshot::copy(&source, &parent.join("browser"), &preparation_token)
            .role(Role::BrowserProfile)
            .map(Some)
    })
    .await
    .map_err(api)??;
    let Some(snapshot) = snapshot else {
        return Ok(None);
    };
    let source_key = if identity.encryption_version == 0 {
        None
    } else {
        let key_id = identity
            .encryption_key_id
            .ok_or_else(|| ApiError::internal("source browser key reference is missing"))?;
        Some(
            tokio::task::spawn_blocking(move || secrets.browser_key(key_id))
                .await
                .map_err(api)?
                .map_err(ArchiveError::from)?
                .ok_or_else(|| ApiError::internal("source browser key is missing"))?,
        )
    };
    let copy = crate::browser::rekey::ProfileCopy {
        instance: manifest.instance.clone(),
        target: id,
        profile: snapshot.path().to_owned(),
        identity,
        source_key,
        target_key: browser.key.clone(),
    };
    let left_out = crate::browser::rekey::rekey(copy, token)
        .await
        .map_err(copy_error)?;
    browser.profile_present = true;
    Ok(Some((snapshot, left_out)))
}

/// An account copied without a profile had none, unless the person chose to leave it out.
pub(super) fn verify_absence(
    root: &Path,
    manifest: &Manifest,
    left_out: bool,
) -> super::error::Result<()> {
    if !left_out
        && manifest
            .browser
            .as_ref()
            .is_some_and(|browser| !browser.profile_present)
    {
        match std::fs::symlink_metadata(root.join("browser")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).role(Role::BrowserProfile),
            Ok(_) => {
                return Err(ArchiveError::SourceChanged(
                    "source browser profile appeared during export",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
pub(super) fn copy_error(error: std::io::Error) -> ApiError {
    if crate::browser::rekey::is_core_unavailable(&error) {
        return ApiError::new(
            ErrorCode::BrowserCoreDamaged,
            "the browser files of this installation are incomplete",
        )
        .with_param("reason", "browser_core");
    }
    let (code, reason) = match error.kind() {
        std::io::ErrorKind::Unsupported => (
            ErrorCode::AccountArchiveUnsupported,
            "browser_copy_unsupported",
        ),
        std::io::ErrorKind::PermissionDenied => (ErrorCode::KeychainDenied, "browser_copy_key"),
        std::io::ErrorKind::InvalidData => (ErrorCode::BackupCorrupt, "browser_copy_invalid"),
        std::io::ErrorKind::Interrupted => (ErrorCode::Cancelled, "browser_copy_cancelled"),
        _ => return ArchiveError::from(error).into(),
    };
    ApiError::new(code, "the browser profile copy did not complete").with_param("reason", reason)
}
