use crate::keys::HostKey;

/// Everything that can go wrong talking to a server. No variant carries a password, a
/// passphrase or key material.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not connect to {host}: {detail}")]
    Connect { host: String, detail: String },
    #[error("timed out during {stage}")]
    Timeout { stage: &'static str },
    #[error("the server's host key {} is not trusted yet", presented.fingerprint())]
    HostKeyUnknown { presented: HostKey },
    #[error(
        "the server's host key changed: it presented {}, expected {}",
        presented.fingerprint(),
        expected.fingerprint()
    )]
    HostKeyChanged {
        presented: HostKey,
        expected: HostKey,
    },
    #[error("the server rejected the sign-in for {user}")]
    AuthFailed { user: String },
    #[error("the key is not usable: {detail}")]
    KeyInvalid { detail: String },
    #[error("the key is encrypted and needs its passphrase")]
    PassphraseRequired,
    #[error("the proxy failed: {detail}")]
    Proxy { detail: String },
    #[error("the server refused a channel: {detail}")]
    Channel { detail: String },
    #[error("the remote command failed: {detail}")]
    Remote { detail: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("SSH protocol error: {0}")]
    Protocol(#[source] russh::Error),
    #[error("the connection is closed")]
    Closed,
}

impl Error {
    pub(crate) fn remote(detail: impl Into<String>) -> Self {
        Self::Remote {
            detail: detail.into(),
        }
    }

    pub(crate) fn channel(detail: impl Into<String>) -> Self {
        Self::Channel {
            detail: detail.into(),
        }
    }

    pub(crate) fn invalid_data(detail: impl Into<String>) -> Self {
        Self::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            detail.into(),
        ))
    }

    pub(crate) fn unsupported(detail: impl Into<String>) -> Self {
        Self::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            detail.into(),
        ))
    }
}

impl From<russh::Error> for Error {
    fn from(error: russh::Error) -> Self {
        match error {
            russh::Error::SendError
            | russh::Error::RecvError
            | russh::Error::Disconnect
            | russh::Error::HUP => Self::Closed,
            russh::Error::ChannelOpenFailure(failure) => Self::Channel {
                detail: format!("{failure:?}"),
            },
            russh::Error::ConnectionTimeout | russh::Error::KeepaliveTimeout => {
                Self::Timeout { stage: "keepalive" }
            }
            russh::Error::InactivityTimeout => Self::Timeout {
                stage: "inactivity",
            },
            russh::Error::IO(io) => Self::Io(io),
            other => Self::Protocol(other),
        }
    }
}
