use std::io;
use std::time::Duration;

use crate::excerpt::excerpt;

#[derive(Debug, thiserror::Error)]
pub enum GuestError {
    #[error("SSH failure")]
    Ssh(#[from] russh::Error),

    #[error("the guest presented a host key that does not match the instance")]
    HostKeyMismatch,

    #[error("the guest did not accept the instance key")]
    AuthRejected,

    #[error("the SSH connection is closed")]
    Closed,

    #[error("the guest refused the {0} request")]
    Refused(&'static str),

    #[error("{operation} did not finish within {timeout:?}")]
    Timeout {
        operation: &'static str,
        timeout: Duration,
    },

    #[error("invalid {what}: {reason}")]
    Invalid { what: &'static str, reason: String },

    #[error("SSH key error")]
    Key(#[from] russh::keys::ssh_key::Error),

    #[error("no secure random numbers available")]
    Random(#[source] getrandom::Error),

    #[error("I/O error while {context}")]
    Io {
        context: &'static str,
        #[source]
        source: io::Error,
    },
}

impl GuestError {
    pub(crate) fn io(context: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { context, source }
    }

    /// `reason` often quotes guest output; it is cut to one bounded, printable line.
    pub(crate) fn invalid(what: &'static str, reason: impl AsRef<str>) -> Self {
        Self::Invalid {
            what,
            reason: excerpt(reason.as_ref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::excerpt::MAX_EXCERPT_CHARS;

    #[test]
    fn guest_text_in_errors_is_one_bounded_printable_line() {
        let flood = format!("first\n\x1b[2J\r{}\u{7}last line\n", "y".repeat(1 << 20));
        let message = GuestError::invalid("mount result", flood).to_string();
        assert!(
            message.len() < MAX_EXCERPT_CHARS * 4 + 64,
            "{} bytes",
            message.len()
        );
        assert!(!message.chars().any(char::is_control), "{message:?}");
        assert!(message.ends_with("last line"), "{message:?}");
    }
}
