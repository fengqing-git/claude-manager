//! Where the shell keeps its log and window state. With `CM_HOME` (development and tests)
//! both stay inside that folder, next to the daemon's files, so a test run never touches the
//! real profile.

use std::ffi::OsString;
use std::path::PathBuf;

use cm_client::{EnvOverride, env_override};

const LOG_FOLDER: &str = "logs";
const WINDOW_STATE_FILE: &str = "window-state.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellPaths {
    /// `None` uses the system log folder for the app identifier, which the daemon shares.
    pub(crate) log_dir: Option<PathBuf>,
    /// `None` keeps the window-state plugin's default file in the app's support folder.
    pub(crate) window_state: Option<PathBuf>,
}

impl ShellPaths {
    /// The installed app ignores `CM_HOME`, as the daemon and `cm` do.
    pub(crate) fn from_env() -> Self {
        Self::under(env_override(EnvOverride::Home))
    }

    /// Whether `CM_HOME` gives this run a data folder of its own, apart from the installed
    /// app's (which never honors it).
    pub(crate) fn is_separate(&self) -> bool {
        self.log_dir.is_some()
    }

    fn under(home: Option<OsString>) -> Self {
        // An empty CM_HOME means the standard folders, as it does for the daemon. A relative
        // one is refused by cm-client during setup, so the app stops before doing anything.
        match home.map(PathBuf::from).filter(|root| root.is_absolute()) {
            Some(root) => Self {
                log_dir: Some(root.join(LOG_FOLDER)),
                window_state: Some(root.join(WINDOW_STATE_FILE)),
            },
            None => Self {
                log_dir: None,
                window_state: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_everything_inside_cm_home() {
        let paths = ShellPaths::under(Some("/tmp/cm-test".into()));
        assert!(paths.is_separate());
        assert_eq!(paths.log_dir, Some(PathBuf::from("/tmp/cm-test/logs")));
        assert_eq!(
            paths.window_state,
            Some(PathBuf::from("/tmp/cm-test/window-state.json"))
        );
    }

    #[test]
    fn ignores_a_relative_or_missing_cm_home() {
        let standard = ShellPaths {
            log_dir: None,
            window_state: None,
        };
        assert_eq!(ShellPaths::under(Some("relative/home".into())), standard);
        assert_eq!(ShellPaths::under(None), standard);
        assert!(!standard.is_separate());
    }
}
