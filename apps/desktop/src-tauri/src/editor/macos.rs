//! macOS: Launch Services says whether VS Code is there; `/usr/bin/open` does the opening.

use std::io;
use std::path::Path;
use std::process::Command;

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

use super::launch::Action;
use crate::error::ShellError;

const OPEN: &str = "/usr/bin/open";
const PROBE: &str = "vscode://file/";

/// Whether Launch Services has an app for `vscode:` links and its bundle is still on disk. It
/// reads the Launch Services database, not Spotlight, and starts nothing.
pub(super) fn has_vscode() -> bool {
    objc2::rc::autoreleasepool(|_| {
        let Some(probe) = NSURL::URLWithString(&NSString::from_str(PROBE)) else {
            return false;
        };
        NSWorkspace::sharedWorkspace()
            .URLForApplicationToOpenURL(&probe)
            .and_then(|app| app.path())
            .is_some_and(|bundle| Path::new(&bundle.to_string()).is_dir())
    })
}

/// Blocking until `open` has handed the request to Launch Services.
pub(super) fn run(action: &Action) -> Result<(), ShellError> {
    let mut command = Command::new(OPEN);
    let what = match action {
        // `-u`: a link, even if some file has that name.
        Action::VsCode(url) => {
            command.arg("-u").arg(url);
            "VS Code"
        }
        // `-t`: the default text editor, whatever app the file type has.
        Action::TextEditor(path) => {
            command.arg("-t").arg(path);
            "the text editor"
        }
        // `-R`: select it in Finder; an app bundle is not launched.
        Action::FileManager(path) => {
            command.arg("-R").arg(path);
            "Finder"
        }
    };
    let output = cm_platform::std_child_output(&mut command)
        .map_err(|source| ShellError::Launch { what, source })?;
    if output.status.success() {
        Ok(())
    } else {
        // `open` names the path on stderr, so that stays out of the error and the log.
        let status = output.status.code();
        Err(ShellError::Launch {
            what,
            source: io::Error::other(format!("open exited with status {status:?}")),
        })
    }
}
