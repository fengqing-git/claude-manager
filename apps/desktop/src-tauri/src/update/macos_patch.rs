//! macOS: building the new bundle from the installed one and a downloaded patch (`cm-patch`,
//! `docs/release.md` 〈增量更新〉). Only a bundle of the version the patch was made against
//! takes it; the result holds exactly the files the patch lists, each checked, and none of the
//! installed bundle's quarantine (cm-patch takes it off each copy), so macOS won't translocate
//! it.

use std::path::Path;

use cm_proto::ApiError;

use super::invalid;
use super::macos::plist_value;

const PLATFORM: &str = "macos-arm64";

/// Builds `staged` (which must not exist) from `current` and `patch`, which turns version
/// `from` into `version`.
pub(super) fn apply(
    patch: &Path,
    from: &str,
    current: &Path,
    staged: &Path,
    version: &str,
) -> Result<(), ApiError> {
    if plist_value(current, "CFBundleShortVersionString")? != from {
        return Err(invalid(
            "the installed app is not the version the patch applies to",
        ));
    }
    let header = cm_patch::Header {
        platform: PLATFORM.to_owned(),
        from: from.to_owned(),
        to: version.to_owned(),
    };
    let applied = cm_patch::apply(patch, current, staged, &header)
        .map_err(|error| invalid(&format!("the patch does not apply: {error}")))?;
    tracing::info!(
        files = applied.files,
        copied = applied.copied,
        decoded = applied.decoded,
        "applied the update's patch"
    );
    Ok(())
}

#[cfg(test)]
#[path = "macos_patch_tests.rs"]
mod tests;
