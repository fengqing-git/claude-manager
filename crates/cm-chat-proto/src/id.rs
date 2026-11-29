use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Identifies an account. The same UUID string as `cm_model::InstanceId`, kept here so that the
/// phone does not build the daemon's model; convert through [`Uuid`]. In TypeScript it is
/// `ChatInstanceId`, beside the model's `InstanceId` in the same bindings.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ChatInstanceId"))]
#[serde(transparent)]
pub struct InstanceId(Uuid);

impl InstanceId {
    pub fn as_uuid(&self) -> Uuid {
        self.0
    }
}

impl From<Uuid> for InstanceId {
    fn from(uuid: Uuid) -> Self {
        Self(uuid)
    }
}

impl FromStr for InstanceId {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Uuid::try_parse(text).map(Self)
    }
}

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.hyphenated(), f)
    }
}

impl fmt::Debug for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InstanceId({})", self.0.hyphenated())
    }
}

/// One conversation: an account and Claude Code's session id in it, in lower case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatRef {
    pub instance: InstanceId,
    pub session: String,
}

/// Whether `text` is a session id as Claude Code writes it: a lower-case hyphenated UUID.
pub fn is_session_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(byte),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_lower_case_hyphenated_session_ids() {
        assert!(is_session_id("33333333-2222-4333-8444-555555555555"));
        assert!(is_session_id("abcdef01-2345-6789-abcd-ef0123456789"));
        for bad in [
            "",
            "ABCDEF01-2345-6789-abcd-ef0123456789",
            "abcdef0123456789abcdef0123456789",
            "abcdef01-2345-6789-abcd-ef012345678",
            "abcdef01-2345-6789-abcd-ef01234567890",
            "abcdef01_2345-6789-abcd-ef0123456789",
            "../x",
        ] {
            assert!(!is_session_id(bad), "{bad}");
        }
    }
}
