//! In Claude Manager: where the helper bundle is, and starting one for an account.

use std::path::{Path, PathBuf};

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use cm_model::{DesktopApp, Language};
use cm_proto::{ApiError, ErrorCode};

use super::DEVELOPMENT_FOLDER;
use crate::desktop::status::{self, AppKey};

/// The helper bundle's program, a copy of this one (a link to it in development).
const PROGRAM: &str = "claude-manager";

/// The app's helper bundle: the installed app's in `Contents/Helpers`, a development build's in
/// `desktop-helper.noindex` beside it. `None` when there is none, and then the desktop app runs
/// in Claude Manager's own process.
pub(super) fn helper_bundle(app: DesktopApp) -> Option<PathBuf> {
    let name = super::kind(app).bundle_name;
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .ok()?;
    let bundle = match app_bundle_of(&program) {
        Some(app) => app.join("Contents/Helpers").join(name),
        None => program.parent()?.join(DEVELOPMENT_FOLDER).join(name),
    };
    bundle
        .join("Contents/Info.plist")
        .is_file()
        .then_some(bundle)
}

/// The `….app` holding `program` in its `Contents/MacOS`.
fn app_bundle_of(program: &Path) -> Option<&Path> {
    let macos = program.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle.then_some(bundle)
}

/// Starts the helper in `bundle` for `key`'s account in the background, in a process group of its own with no
/// descriptor of this process; its process id. Claude Manager stays responsible for it, so
/// macOS asks nothing new for the files it reads (shared folders on another disk included).
/// The bundle's program is run directly rather than through Launch Services, which would
/// resolve a development helper's link to the build and lose the bundle; macOS takes the
/// bundle's name and Dock icon from the program's path either way.
pub(super) fn launch(bundle: &Path, key: AppKey, language: Language) -> Result<i32, ApiError> {
    let mut command = Command::new(bundle.join("Contents/MacOS").join(PROGRAM));
    command
        .args(super::launch_args(key.instance, language))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let child = cm_platform::spawn_std_child(&mut command).map_err(|error| {
        tracing::warn!(%error, "could not start the desktop helper");
        status::about(
            key.app,
            ApiError::new(ErrorCode::Internal, "could not start Claude Desktop's app"),
        )
    })?;
    let process = child.id();
    // It outlives Claude Manager; until then its exit is collected here.
    drop(child);
    cm_platform::reap_in_background(process);
    i32::try_from(process).map_err(|_| ApiError::internal("the desktop helper has no process id"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_bundle_of_an_installed_program_only() {
        let program = Path::new("/Applications/Claude Manager.app/Contents/MacOS/claude-manager");
        assert_eq!(
            app_bundle_of(program),
            Some(Path::new("/Applications/Claude Manager.app"))
        );
        assert_eq!(
            app_bundle_of(Path::new("/w/target/debug/claude-manager")),
            None
        );
        assert_eq!(app_bundle_of(Path::new("/claude-manager")), None);
    }
}
