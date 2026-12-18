//! What opening the app means on every system: how it comes up, what it is told, and which
//! program it is.

use std::path::{Path, PathBuf};

/// How the app comes up when another of its programs opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLaunch {
    /// As when the person opens it: its main window comes to the front.
    InFront,
    /// Only for a small window of its own, such as a plugin's floating one: the main window
    /// stays away, and whatever is in front stays there. Nothing happens when the app runs.
    InBackground,
}

/// What an app opened with [`AppLaunch::InBackground`] is told.
pub const IN_BACKGROUND_FLAG: &str = "--in-background";

/// The file name of the app's own program.
pub(crate) const APP_PROGRAM: &str = if cfg!(windows) {
    "claude-manager.exe"
} else {
    "claude-manager"
};

/// The app's own program, in the folder of `program`, another of its programs.
pub(crate) fn app_beside(program: &Path) -> Option<PathBuf> {
    let program = crate::without_verbatim_prefix(program);
    let app = program.parent()?.join(APP_PROGRAM);
    app.is_file().then_some(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_only_in_the_same_folder() {
        let folder = tempfile::tempdir().unwrap();
        let daemon = folder.path().join("cm-daemon");
        assert_eq!(app_beside(&daemon), None);
        let app = folder.path().join(APP_PROGRAM);
        std::fs::write(&app, b"").unwrap();
        assert_eq!(app_beside(&daemon), Some(app));
        assert_eq!(app_beside(&folder.path().join("bin/cm-daemon")), None);
    }
}
