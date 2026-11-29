//! Bringing up the desktop app, for example when Claude Code asks to open a sign-in page.

use std::process::Command;
use std::time::Duration;

use thiserror::Error;

use crate::bounded::{CommandError, run_bounded};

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
}

/// Opens (or activates) the app with `bundle_id` through Launch Services. Blocking.
pub fn open_app(bundle_id: &str) -> Result<(), OpenAppError> {
    if !is_bundle_id(bundle_id) {
        return Err(OpenAppError::InvalidBundleId(
            bundle_id.chars().take(MAX_BUNDLE_ID_LEN).collect(),
        ));
    }
    let mut command = Command::new(OPEN);
    command.arg("-b").arg(bundle_id);
    let output = run_bounded(command, TIMEOUT, MAX_OUTPUT)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(OpenAppError::Failed(output.status.code()))
    }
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

    #[test]
    fn only_reverse_dns_names_are_bundle_ids() {
        assert!(is_bundle_id("dev.zoe.claude-manager.dev"));
        for text in ["", "-a", ".a", "a b", "a/b", "a;b", "名稱"] {
            assert!(!is_bundle_id(text), "{text:?}");
        }
        assert!(matches!(
            open_app("--args"),
            Err(OpenAppError::InvalidBundleId(_))
        ));
    }
}
