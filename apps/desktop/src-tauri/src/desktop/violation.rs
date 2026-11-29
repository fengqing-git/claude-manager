//! Why a session ends over something Linux sent. Only fixed reasons and numbers reach the log,
//! never what a message carried.

use cm_desktop_wire::WireError;
use cm_proto::{ApiError, ErrorCode};

#[derive(Debug)]
pub(super) enum Violation {
    Rule(&'static str),
    Wire(WireError),
    /// The display program speaks another version of the protocol.
    Version(u32),
}

impl From<WireError> for Violation {
    fn from(error: WireError) -> Self {
        Self::Wire(error)
    }
}

impl Violation {
    pub(super) fn log(&self, instance: &str) {
        match self {
            Self::Rule(reason) | Self::Wire(WireError::Invalid(reason)) => {
                tracing::warn!(
                    instance,
                    reason,
                    "Claude Desktop's display broke the protocol"
                );
            }
            // serde's message can quote the header, so only where it went wrong.
            Self::Wire(WireError::Header(error)) => tracing::warn!(
                instance,
                category = ?error.classify(),
                column = error.column(),
                "Claude Desktop's display sent a header this app can't read"
            ),
            Self::Wire(error) => {
                tracing::warn!(instance, %error, "Claude Desktop's display broke the protocol");
            }
            Self::Version(version) => tracing::warn!(
                instance,
                version,
                expected = cm_desktop_wire::VERSION,
                "Claude Desktop's display speaks another version"
            ),
        }
    }

    pub(super) fn to_error(&self) -> ApiError {
        match self {
            Self::Version(version) => ApiError::new(
                ErrorCode::IncompatibleVersion,
                "Claude Desktop's display in Linux speaks another protocol version",
            )
            .with_param("version", version),
            _ => ApiError::internal("Claude Desktop's display in Linux sent something invalid"),
        }
    }
}
