//! The third-party license texts the macOS app carries in `Contents/Resources` (`just bundle`
//! puts them there; docs/release.md). Windows publishes them with each release instead, and the
//! interface opens that copy when this one is missing.

use std::path::{Path, PathBuf};

use cm_proto::{ApiError, ErrorCode};
use tauri::{AppHandle, Manager, Webview};
use tauri_plugin_opener::OpenerExt as _;

use crate::commands::daemon::check_main;
use crate::error::ShellError;

const LICENSES_FILE: &str = "THIRD-PARTY-LICENSES.txt";

/// Opens the bundled license texts in the default text viewer, or fails with `not_found` when
/// this build carries none (Windows, development builds).
#[tauri::command]
pub(crate) fn licenses_open(webview: Webview, app: AppHandle) -> Result<(), ApiError> {
    check_main(&webview)?;
    let file = app
        .path()
        .resource_dir()
        .ok()
        .and_then(|folder| bundled_licenses(&folder))
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                "this build carries no third-party license texts",
            )
        })?;
    // A file the shell names itself, inside the signed app; the page sends no path.
    let file = file
        .into_os_string()
        .into_string()
        .map_err(|_| ApiError::internal("the license texts' path is not valid UTF-8"))?;
    app.opener()
        .open_path(file, None::<&str>)
        .map_err(|source| {
            ShellError::Open {
                what: "the license texts",
                source,
            }
            .into()
        })
}

/// The license file in `resources`, only when it is a regular file: never a link out of the app.
fn bundled_licenses(resources: &Path) -> Option<PathBuf> {
    let file = resources.join(LICENSES_FILE);
    let metadata = std::fs::symlink_metadata(&file).ok()?;
    metadata.file_type().is_file().then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_a_regular_license_file() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(bundled_licenses(folder.path()), None);

        std::fs::create_dir(folder.path().join(LICENSES_FILE)).unwrap();
        assert_eq!(bundled_licenses(folder.path()), None);
        std::fs::remove_dir(folder.path().join(LICENSES_FILE)).unwrap();

        let elsewhere = folder.path().join("elsewhere.txt");
        std::fs::write(&elsewhere, "text").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&elsewhere, folder.path().join(LICENSES_FILE)).unwrap();
            assert_eq!(bundled_licenses(folder.path()), None);
            std::fs::remove_file(folder.path().join(LICENSES_FILE)).unwrap();
        }

        std::fs::write(folder.path().join(LICENSES_FILE), "text").unwrap();
        assert_eq!(
            bundled_licenses(folder.path()),
            Some(folder.path().join(LICENSES_FILE))
        );
    }
}
