//! Where the Debian packages that ship with the Mac app are: `Contents/Resources/linux-packages`
//! in the app, or the cache of `scripts/linux-packages/packages.py fetch` in a development
//! build. cm-instance checks every file against the pins compiled into it.

use std::path::{Path, PathBuf};

use cm_instance::OfflinePackages;

use crate::errors::Chain;

/// `None` when they are missing or unusable; setup then downloads from Debian as before.
pub(super) fn bundled() -> Option<OfflinePackages> {
    let (directory, is_bundle) = directory()?;
    match OfflinePackages::in_directory(&directory) {
        Ok(packages) => {
            tracing::info!(directory = %directory.display(), "Debian packages ship with this build");
            Some(packages)
        }
        Err(error) if is_bundle => {
            tracing::warn!(error = %Chain(&error), "the app's Debian packages are unusable; setup will download them");
            None
        }
        Err(error) => {
            tracing::info!(error = %Chain(&error), "no Debian packages for this development build; setup will download them");
            None
        }
    }
}

fn directory() -> Option<(PathBuf, bool)> {
    let executable = std::env::current_exe().ok()?;
    if let Some(contents) = executable.parent().and_then(Path::parent)
        && contents.file_name().is_some_and(|name| name == "Contents")
    {
        return Some((contents.join("Resources/linux-packages"), true));
    }
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    };
    Some((
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/linux-packages")
            .join(arch),
        false,
    ))
}
