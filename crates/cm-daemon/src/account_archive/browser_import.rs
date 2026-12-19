use std::path::Path;

use cm_proto::ApiError;
use tokio_util::sync::CancellationToken;

use super::error::ArchiveError;
use super::format::Manifest;

pub(super) async fn prepare(
    manifest: &mut Manifest,
    stage: &Path,
    token: &CancellationToken,
) -> Result<(), ApiError> {
    super::files::cancelled(token)?;
    manifest.validate()?;
    if manifest.schema < 3 {
        return Ok(());
    }
    let source_id = manifest.instance.id;
    let target_id = loop {
        let id = cm_model::InstanceId::generate();
        if id != source_id {
            break id;
        }
    };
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
    manifest.instance.id = target_id;
    for rule in &mut manifest.port_forwards {
        rule.id = uuid::Uuid::now_v7().to_string();
        rule.instance = target_id;
    }
    Ok(())
}
