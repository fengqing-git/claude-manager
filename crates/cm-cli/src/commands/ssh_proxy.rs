//! `cm ssh-proxy`: the `ProxyCommand` of the hosts Claude Manager adds to the user's SSH
//! settings. `ssh` reaches the account's SSH server through this program's standard input and
//! output, so nothing else is written to standard output, and a failure is exactly one line
//! on standard error: other programs read what `ssh` prints to tell what went wrong.

use std::io::IsTerminal;

use cm_proto::{ApiError, ErrorCode};

use crate::app::{App, Failure, MANAGER_ERROR};
use crate::relay::tunnel::{self, End};

/// Exit status when a person ran this by hand.
const USAGE_ERROR: i32 = 2;
const BROKEN_PIPE: i32 = 128 + 13;

/// When the connection failed: the same code can mean different things before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Opening,
    Relaying,
}

pub(crate) async fn run(app: &App, account: &str) -> Result<i32, Failure> {
    if std::io::stdin().is_terminal() || std::io::stdout().is_terminal() {
        eprintln!("{}", app.texts().get("ssh.proxy.usage"));
        return Err(Failure::Exit(USAGE_ERROR));
    }
    // Never starts the background service: a stopped Claude Manager stays stopped.
    let options = app.options_without_start();
    let tunnel = match cm_client::connect_ssh(&options, account).await {
        Ok(tunnel) => tunnel,
        Err(error) => return Err(report(&error, Stage::Opening)),
    };
    match tunnel::run(app.texts(), tunnel).await {
        Ok(End::Closed) => Ok(0),
        Ok(End::OutputGone) => Err(Failure::Exit(BROKEN_PIPE)),
        Err(error) => Err(report(&error, Stage::Relaying)),
    }
}

fn report(error: &ApiError, stage: Stage) -> Failure {
    eprintln!("{}", line(error, stage));
    Failure::Exit(MANAGER_ERROR)
}

/// The one line for a failure. Other programs match on these lines, so they are English
/// whatever the language, carry no details that vary, and are never reworded.
fn line(error: &ApiError, stage: Stage) -> String {
    let reason = match (error.code, stage) {
        (ErrorCode::Disconnected, Stage::Opening) => "Claude Manager is not running",
        (ErrorCode::Disconnected, Stage::Relaying) => "lost the connection to Claude Manager",
        (ErrorCode::SshAccessDisabled, _) => "SSH access is off for this account",
        (ErrorCode::InstanceNotRunning, _) => "the account is not running",
        (ErrorCode::NotFound, _) => "no such account",
        // A background service from before SSH access answers "unknown method".
        (ErrorCode::InvalidRequest, Stage::Opening) => {
            "the running Claude Manager does not support SSH access; restart Claude Manager"
        }
        (ErrorCode::IncompatibleVersion, _) => {
            "the running Claude Manager is another version; restart Claude Manager"
        }
        (code, _) => return format!("cm ssh-proxy: connection failed ({code})"),
    };
    format!("cm ssh-proxy: {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opening(code: ErrorCode) -> String {
        line(&ApiError::new(code, "details that vary"), Stage::Opening)
    }

    fn relaying(code: ErrorCode) -> String {
        line(&ApiError::new(code, "details that vary"), Stage::Relaying)
    }

    #[test]
    fn each_failure_has_its_own_stable_line() {
        assert_eq!(
            opening(ErrorCode::Disconnected),
            "cm ssh-proxy: Claude Manager is not running"
        );
        assert_eq!(
            opening(ErrorCode::SshAccessDisabled),
            "cm ssh-proxy: SSH access is off for this account"
        );
        assert_eq!(
            opening(ErrorCode::InstanceNotRunning),
            "cm ssh-proxy: the account is not running"
        );
        assert_eq!(
            opening(ErrorCode::InvalidRequest),
            "cm ssh-proxy: the running Claude Manager does not support SSH access; restart Claude Manager"
        );
        assert_eq!(
            opening(ErrorCode::IncompatibleVersion),
            "cm ssh-proxy: the running Claude Manager is another version; restart Claude Manager"
        );
        assert_eq!(
            opening(ErrorCode::NotFound),
            "cm ssh-proxy: no such account"
        );
        assert_eq!(
            opening(ErrorCode::GuestUnreachable),
            "cm ssh-proxy: connection failed (guest_unreachable)"
        );
    }

    #[test]
    fn a_connection_that_ends_early_says_why() {
        assert_eq!(
            relaying(ErrorCode::Disconnected),
            "cm ssh-proxy: lost the connection to Claude Manager"
        );
        assert_eq!(
            relaying(ErrorCode::InstanceNotRunning),
            "cm ssh-proxy: the account is not running"
        );
        assert_eq!(
            relaying(ErrorCode::SshAccessDisabled),
            "cm ssh-proxy: SSH access is off for this account"
        );
        assert_eq!(
            relaying(ErrorCode::InvalidRequest),
            "cm ssh-proxy: connection failed (invalid_request)"
        );
    }

    #[test]
    fn every_line_is_one_short_line_of_plain_text() {
        for &code in ErrorCode::ALL {
            for stage in [Stage::Opening, Stage::Relaying] {
                let line = line(&ApiError::new(code, "first\nsecond"), stage);
                assert!(line.starts_with("cm ssh-proxy: "), "{line}");
                assert!(line.len() <= 100, "{line}");
                assert!(
                    line.bytes()
                        .all(|byte| byte == b' ' || byte.is_ascii_graphic()),
                    "{line}"
                );
            }
        }
    }
}
