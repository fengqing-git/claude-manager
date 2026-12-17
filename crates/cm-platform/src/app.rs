//! Bringing up the desktop app, for example when Claude Code asks to open a sign-in page.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use thiserror::Error;

use crate::app_launch::{AppLaunch, IN_BACKGROUND_FLAG, app_beside};
use crate::bounded::{CommandError, run_bounded};
use crate::overrides::{is_inside_app_bundle, program_path};
use crate::spawn::{reap_in_background, spawn_detached};

const OPEN: &str = "/usr/bin/open";
/// `open` returns once Launch Services has the request, normally well under a second.
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: usize = 4 * 1024;
const MAX_BUNDLE_ID_LEN: usize = 255;

#[derive(Debug, Error)]
pub enum OpenAppError {
    #[error("{0:?} is not a bundle identifier")]
    InvalidBundleId(String),
    #[error(transparent)]
    Command(#[from] CommandError),
    /// Usually means the app is not installed.
    #[error("open exited with status {0:?}")]
    Failed(Option<i32>),
    #[error("the app's program is not beside this one")]
    NotFound,
    #[error("could not start the app")]
    Start(#[source] io::Error),
}

/// Opens the app through Launch Services, or with [`AppLaunch::InFront`] activates the one that
/// runs: the copy this program belongs to, as two of them may share the identifier `app_id`.
/// Only a build outside an app bundle goes by the identifier, or in the background starts the
/// app beside it. Blocking.
pub fn open_app(app_id: &str, launch: AppLaunch) -> Result<(), OpenAppError> {
    if !is_bundle_id(app_id) {
        return Err(OpenAppError::InvalidBundleId(
            app_id.chars().take(MAX_BUNDLE_ID_LEN).collect(),
        ));
    }
    let program = program_path();
    let bundle = program.as_deref().and_then(bundle_of);
    if bundle.is_none() && launch == AppLaunch::InBackground {
        let app = program.as_deref().and_then(app_beside);
        return start_in_background(&app.ok_or(OpenAppError::NotFound)?);
    }
    let mut command = Command::new(OPEN);
    command.args(arguments(app_id, bundle.as_deref(), launch));
    let output = run_bounded(command, TIMEOUT, MAX_OUTPUT)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(OpenAppError::Failed(output.status.code()))
    }
}

fn arguments(app_id: &str, bundle: Option<&Path>, launch: AppLaunch) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = Vec::new();
    let is_in_background = launch == AppLaunch::InBackground;
    if is_in_background {
        // Always another copy, which hands over to one that runs: asked for that one, Launch
        // Services would have it show its window.
        arguments.extend(["-n".into(), "-g".into()]);
    }
    match bundle {
        Some(bundle) => arguments.extend(["-a".into(), bundle.into()]),
        None => arguments.extend(["-b".into(), app_id.into()]),
    }
    if is_in_background {
        arguments.extend(["--args".into(), IN_BACKGROUND_FLAG.into()]);
    }
    arguments
}

/// The app bundle `program` is in, while it is still there.
fn bundle_of(program: &Path) -> Option<PathBuf> {
    let bundle = program.ancestors().nth(3)?;
    (is_inside_app_bundle(program) && bundle.is_dir()).then(|| bundle.to_owned())
}

fn start_in_background(app: &Path) -> Result<(), OpenAppError> {
    let pid = spawn_detached(app, &[OsStr::new(IN_BACKGROUND_FLAG)], |_| true)
        .map_err(OpenAppError::Start)?;
    reap_in_background(pid);
    Ok(())
}

/// Reverse-DNS names: letters, digits, `-` and `.`, never starting with `-`.
fn is_bundle_id(text: &str) -> bool {
    (1..=MAX_BUNDLE_ID_LEN).contains(&text.len())
        && !text.starts_with(['-', '.'])
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "dev.zoe.claude-manager.dev";

    #[test]
    fn only_reverse_dns_names_are_bundle_ids() {
        assert!(is_bundle_id(ID));
        for text in ["", "-a", ".a", "a b", "a/b", "a;b", "名稱"] {
            assert!(!is_bundle_id(text), "{text:?}");
        }
        for launch in [AppLaunch::InFront, AppLaunch::InBackground] {
            assert!(matches!(
                open_app("--args", launch),
                Err(OpenAppError::InvalidBundleId(_))
            ));
        }
    }

    #[test]
    fn opens_its_own_copy_and_goes_by_the_identifier_only_outside_one() {
        let bundle = Path::new("/Applications/Claude Manager 2.app");
        assert_eq!(
            arguments(ID, Some(bundle), AppLaunch::InFront),
            ["-a", "/Applications/Claude Manager 2.app"]
        );
        assert_eq!(arguments(ID, None, AppLaunch::InFront), ["-b", ID]);
    }

    #[test]
    fn in_the_background_a_second_copy_hands_over_to_the_one_that_runs() {
        assert_eq!(
            arguments(ID, Some(Path::new("/Apps/A.app")), AppLaunch::InBackground),
            ["-n", "-g", "-a", "/Apps/A.app", "--args", "--in-background"]
        );
    }

    #[test]
    fn knows_the_bundle_a_program_is_in() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = folder.path().join("Claude Manager.app");
        let program = bundle.join("Contents/MacOS/cm-daemon");
        assert_eq!(bundle_of(&program), None, "moved away since it started");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        assert_eq!(bundle_of(&program), Some(bundle));
        assert_eq!(bundle_of(&folder.path().join("debug/cm-daemon")), None);
    }

    #[test]
    fn a_build_without_the_app_beside_it_opens_nothing_in_the_background() {
        assert!(matches!(
            open_app(ID, AppLaunch::InBackground),
            Err(OpenAppError::NotFound)
        ));
    }
}
