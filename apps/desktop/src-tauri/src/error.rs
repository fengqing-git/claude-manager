//! Failures of the shell's own native work. Every command answers with an [`ApiError`], so
//! the interface handles them like daemon errors: people see the catalog text for the code,
//! and the cause chain goes to the log.

use std::error::Error as StdError;
use std::fmt::Write as _;

use cm_proto::ApiError;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum ShellError {
    #[error("could not open {what}")]
    Open {
        what: &'static str,
        #[source]
        source: tauri_plugin_opener::Error,
    },
    #[error("could not copy to the clipboard")]
    Clipboard(#[source] tauri_plugin_clipboard_manager::Error),
    #[error("could not change whether the app opens at login")]
    LoginItem(#[source] tauri_plugin_autostart::Error),
    #[error("could not save the image")]
    SaveImage {
        #[source]
        source: std::io::Error,
    },
    /// Never names the path: an editor's target stays out of the log.
    #[error("could not open {what}")]
    Launch {
        what: &'static str,
        #[source]
        source: std::io::Error,
    },
    #[error("could not look at the path")]
    Inspect {
        #[source]
        source: std::io::Error,
    },
    #[error("a background task ended unexpectedly")]
    Task(#[from] tokio::task::JoinError),
    #[cfg(windows)]
    #[error("could not {what}")]
    System {
        what: &'static str,
        #[source]
        source: std::io::Error,
    },
}

impl From<ShellError> for ApiError {
    fn from(error: ShellError) -> Self {
        let message = chain(&error);
        tracing::warn!(error = %message, "a native request failed");
        ApiError::internal(message)
    }
}

/// `outer: cause: root cause`, the way the daemon writes errors to its log.
pub(crate) fn chain(error: &dyn StdError) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let _ = write!(text, ": {cause}");
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Error)]
    #[error("outer")]
    struct Outer(#[source] std::io::Error);

    #[test]
    fn chains_every_cause() {
        let error = Outer(std::io::Error::other("inner"));
        assert_eq!(chain(&error), "outer: inner");
    }
}
