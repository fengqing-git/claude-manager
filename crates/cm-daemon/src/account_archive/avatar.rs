//! The account's picture in a copy: packed from its folder on export, written into the
//! extracted folder on import so it is published with the rest. Blocking.

use std::path::Path;

use super::format::Manifest;
use crate::avatar::{copy, file};
use crate::errors::Chain;

/// Packs the picture the account's version names; a copy without it is still made.
pub(super) fn pack(manifest: &mut Manifest, account: &Path) {
    manifest.avatar_image = copy::encoded(
        account,
        manifest.instance.id,
        manifest.instance.avatar.as_deref(),
    );
    if manifest.avatar_image.is_none() {
        manifest.instance.avatar = None;
    }
}

/// Writes the carried picture into `account` (the extracted folder) and names its version;
/// the account arrives without one when the copy has none or it can't be used. The version
/// the copy names is never trusted.
pub(super) fn unpack(manifest: &mut Manifest, account: &Path) {
    manifest.instance.avatar = None;
    let Some(encoded) = manifest.avatar_image.take() else {
        return;
    };
    let id = manifest.instance.id;
    let Some(picture) = copy::decoded(&encoded, id) else {
        return;
    };
    match file::write(account, &picture.png) {
        Ok(()) => manifest.instance.avatar = Some(picture.version),
        Err(error) => {
            tracing::warn!(instance = %id, error = %Chain(&error), "could not place an imported account's picture; it arrives without one");
        }
    }
}
