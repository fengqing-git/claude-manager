use std::path::Path;

use cm_proto::ApiError;
use tokio_util::sync::CancellationToken;

use super::error::ArchiveError;
use super::format::Manifest;

/// Drops the browser profile of an extracted copy, for a computer whose accounts use the browser
/// in their Linux: it is removed from the import's own staging folder before anything could read
/// it, and the account arrives as one exported without it. The copy file keeps it.
pub(super) async fn leave_out(manifest: &mut Manifest, stage: &Path) -> Result<(), ApiError> {
    // The profile's presence must match the entries before either is changed.
    manifest.validate()?;
    let Some(browser) = &mut manifest.browser else {
        return Ok(());
    };
    if !browser.profile_present {
        return Ok(());
    }
    let profile = stage.join("account").join("browser");
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(profile))
        .await
        .map_err(crate::errors::api)?
        .map_err(ArchiveError::from)?;
    browser.profile_present = false;
    manifest
        .entries
        .retain(|entry| entry.path != "browser" && !entry.path.starts_with("browser/"));
    tracing::info!("an imported copy's browser profile is left out");
    Ok(())
}

pub(super) async fn prepare(
    manifest: &mut Manifest,
    stage: &Path,
    conversions: &Path,
    token: &CancellationToken,
) -> Result<(), ApiError> {
    super::files::cancelled(token)?;
    manifest.validate()?;
    let Some(browser) = &mut manifest.browser else {
        return Ok(());
    };
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    )))]
    {
        let _ = (stage, conversions, token, browser);
        Err(ArchiveError::Platform.into())
    }
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    {
        use cm_platform::BrowserEncryptionKey;
        use zeroize::Zeroizing;

        let mut bytes = Zeroizing::new([0_u8; 32]);
        loop {
            getrandom::fill(bytes.as_mut())
                .map_err(std::io::Error::other)
                .map_err(ArchiveError::from)?;
            if &*bytes != browser.key.as_bytes() {
                break;
            }
        }
        let new_key = BrowserEncryptionKey::from_bytes(*bytes);
        let source_id = manifest.instance.id;
        let target_id = loop {
            let id = cm_model::InstanceId::generate();
            if id != source_id {
                break id;
            }
        };
        if browser.profile_present {
            let id = manifest.instance.id;
            let account = stage.join("account");
            let relocated = conversions.join(id.to_string());
            let before = account.clone();
            let after = relocated.clone();
            let preparation_token = token.clone();
            tokio::task::spawn_blocking(move || {
                super::files::cancelled(&preparation_token)?;
                super::files::rename_exclusive(&before, &after)
            })
            .await
            .map_err(crate::errors::api)??;
            let copy = crate::browser::rekey::ProfileCopy {
                instance: manifest.instance.clone(),
                target: target_id,
                profile: relocated.join("browser"),
                identity: cm_store::BrowserIdentity {
                    seed: browser.seed.clone(),
                    algorithm_version: browser.algorithm_version,
                    encryption_version: browser.encryption_version,
                    encryption_key_id: Some(cm_model::BrowserKeyId::generate()),
                },
                source_key: Some(browser.key.clone()),
                target_key: new_key.clone(),
            };
            // An export already left device-bound sign-ins out, so there is nothing to report.
            crate::browser::rekey::rekey(copy, token)
                .await
                .map_err(super::browser_export::copy_error)?;
            tokio::task::spawn_blocking(move || {
                super::files::rename_exclusive(&relocated, &account)?;
                #[cfg(windows)]
                cm_platform::inherit_private_access(&account.join("browser"))?;
                Ok::<_, ArchiveError>(())
            })
            .await
            .map_err(crate::errors::api)??;
        }
        if manifest
            .entries
            .iter()
            .any(|entry| entry.path == "vm/disk.img")
        {
            let account = stage.join("account");
            let preparation_token = token.clone();
            tokio::task::spawn_blocking(move || {
                super::files::cancelled(&preparation_token)?;
                cm_instance::preserve_copied_network_identity(&account, source_id.as_uuid())
                    .map_err(|_| ArchiveError::Invalid("invalid copied Linux network identity"))
            })
            .await
            .map_err(crate::errors::api)??;
        }
        if manifest
            .entries
            .iter()
            .any(|entry| entry.path == "vm/seed.img")
        {
            let seed = stage.join("account").join("vm").join("seed.img");
            let preparation_token = token.clone();
            tokio::task::spawn_blocking(move || {
                super::files::cancelled(&preparation_token)?;
                cm_vm::seed::rebind_copy(&seed, source_id.as_uuid(), target_id.as_uuid()).map_err(
                    |error| {
                        tracing::warn!(%error, "a copied Linux seed could not take the new account id");
                        ArchiveError::Invalid("invalid copied Linux seed")
                    },
                )
            })
            .await
            .map_err(crate::errors::api)??;
        }
        browser.key = new_key;
        manifest.instance.id = target_id;
        for rule in &mut manifest.port_forwards {
            rule.id = uuid::Uuid::now_v7().to_string();
            rule.instance = target_id;
        }
        Ok(())
    }
}
