//! What clients and Claude learn when talking to a server fails. Never a secret: `cm_ssh`'s
//! errors carry none, and details are cut short.

use cm_proto::{ApiError, ErrorCode};

const MAX_DETAIL: usize = 300;

/// `host` is the server's address, for `ssh_connect_failed`.
pub(crate) fn api(error: &cm_ssh::Error, host: &str) -> ApiError {
    use cm_ssh::Error;
    match error {
        Error::HostKeyUnknown { presented } => ApiError::new(
            ErrorCode::SshHostKeyUnknown,
            "the server's host key is not trusted yet",
        )
        .with_param("fingerprint", presented.fingerprint())
        .with_param("host", host),
        Error::HostKeyChanged {
            presented,
            expected,
        } => ApiError::new(
            ErrorCode::SshHostKeyChanged,
            "the server's host key is not the trusted one",
        )
        .with_param("fingerprint", presented.fingerprint())
        .with_param("expected", expected.fingerprint())
        .with_param("host", host),
        Error::AuthFailed { user } => {
            ApiError::new(ErrorCode::SshAuthFailed, "the server refused the sign-in")
                .with_param("user", user)
        }
        Error::KeyInvalid { detail } => {
            ApiError::new(ErrorCode::SshKeyInvalid, "the private key cannot be used")
                .with_param("detail", clean(detail))
        }
        Error::PassphraseRequired => ApiError::new(
            ErrorCode::SshKeyPassphraseRequired,
            "the private key needs its passphrase",
        ),
        Error::Connect { host, detail } => {
            ApiError::new(ErrorCode::SshConnectFailed, "could not connect")
                .with_param("host", host)
                .with_param("detail", clean(detail))
        }
        other => ApiError::new(ErrorCode::SshConnectFailed, "the connection failed")
            .with_param("host", host)
            .with_param("detail", detail(other)),
    }
}

/// One English line for Claude.
pub(crate) fn text(error: &cm_ssh::Error, server: &str) -> String {
    use cm_ssh::Error;
    match error {
        Error::HostKeyUnknown { presented } => format!(
            "{server}'s host key ({}) is not trusted yet; ask the user to test {server} in Claude Manager and trust its key",
            presented.fingerprint()
        ),
        Error::HostKeyChanged {
            presented,
            expected,
        } => format!(
            "{server}'s host key changed (it shows {}, the trusted one is {}); someone may be intercepting the connection. Nothing signed in. Only the user can trust a new key, in Claude Manager",
            presented.fingerprint(),
            expected.fingerprint()
        ),
        Error::AuthFailed { user } => format!(
            "{server} refused the sign-in for {}; the user can check the password or key in Claude Manager",
            clean(user)
        ),
        other => format!("{server}: {}", detail(other)),
    }
}

/// What went wrong, in short, for the errors without a code of their own.
pub(crate) fn detail(error: &cm_ssh::Error) -> String {
    use cm_ssh::Error;
    match error {
        Error::Timeout { stage } => format!("timed out during {stage}"),
        Error::Proxy { detail } => format!("the proxy failed: {}", clean(detail)),
        Error::Channel { detail } => format!("the server refused a channel: {}", clean(detail)),
        Error::Remote { detail } => format!("the remote command failed: {}", clean(detail)),
        Error::Io(error) => clean(&error.to_string()),
        Error::Closed => "the connection closed".to_owned(),
        other => clean(&other.to_string()),
    }
}

/// One line, at most [`MAX_DETAIL`] characters, without control characters.
pub(crate) fn clean(text: &str) -> String {
    let mut cleaned: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(MAX_DETAIL)
        .collect();
    if text.chars().count() > MAX_DETAIL {
        cleaned.push('…');
    }
    cleaned.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_one_short_line() {
        assert_eq!(clean("a\nb\tc"), "a b c");
        let long = "x".repeat(400);
        assert_eq!(clean(&long).chars().count(), MAX_DETAIL + 1);
    }

    #[test]
    fn sign_in_failures_name_the_user_only() {
        let error = cm_ssh::Error::AuthFailed {
            user: "deploy".into(),
        };
        let mapped = api(&error, "example.com");
        assert_eq!(mapped.code, ErrorCode::SshAuthFailed);
        assert_eq!(mapped.param("user"), Some("deploy"));
        assert!(text(&error, "prod").starts_with("prod refused the sign-in for deploy"));
        let mapped = api(&cm_ssh::Error::Timeout { stage: "connect" }, "example.com");
        assert_eq!(mapped.code, ErrorCode::SshConnectFailed);
        assert_eq!(mapped.param("host"), Some("example.com"));
        assert_eq!(mapped.param("detail"), Some("timed out during connect"));
    }
}
