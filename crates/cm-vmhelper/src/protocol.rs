//! Control protocol v4: big-endian u32 length, then a JSON object tagged by `type`.
//! Descriptors ride along as SCM_RIGHTS on the frame that announces them, and only flow from
//! the helper to the daemon.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 4;
pub const MAX_FRAME_LEN: usize = 1 << 20;
const HEADER_LEN: usize = 4;

/// Descriptors on `Configured`, in order: Ethernet stream, management stream, QMP.
pub const CONFIGURED_DESCRIPTORS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMessage {
    Configure(Box<ConfigureRequest>),
    SetShares { req: u64, shares: Vec<ShareConfig> },
    ForceStop { req: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigureRequest {
    pub protocol: u32,
    pub instance_id: String,
    pub cpus: u32,
    pub memory_mib: u64,
    pub mac: String,
    pub qemu: String,
    pub firmware: String,
    pub root_disk: String,
    pub seed_disk: String,
    pub uefi_vars: String,
    pub console_log: String,
    pub lock_path: String,
    pub owner_uid: u32,
    pub owner_gid: u32,
    pub shares: Vec<ShareConfig>,
    /// `-smbios` values for the machine the account presents, already validated by the daemon
    /// and checked again here. Empty leaves QEMU's defaults.
    #[serde(default)]
    pub smbios: Vec<String>,
    /// The root disk's virtio serial number. Missing leaves QEMU's default.
    #[serde(default)]
    pub disk_serial: Option<String>,
    #[serde(default)]
    pub presentation: Option<cm_model::HardwarePresentation>,
    #[serde(default)]
    pub disk_identity: Option<cm_model::DiskIdentity>,
    /// Host folders the guest must never see, not even inside a shared folder: Claude Manager's
    /// own. Absolute; they need not exist yet.
    #[serde(default)]
    pub hidden: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareConfig {
    pub key: String,
    pub path: String,
    pub read_only: bool,
    /// Makes the share an account's conversation view (`docs/conversation-sync.md`); `path` is
    /// then the account's own projects folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversations: Option<ConversationConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationConfig {
    /// This computer's conversation library, canonical.
    pub library: String,
    pub rules: cm_conversations::Rules,
    /// Where the conversations the account starts in the library are recorded.
    pub origin_log: String,
    pub account: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HelperMessage {
    Hello {
        protocol: u32,
        helper_version: String,
        pid: u32,
    },
    /// QEMU is up and paused. Carries [`CONFIGURED_DESCRIPTORS`] descriptors.
    Configured,
    ConfigError {
        message: String,
    },
    SharesSet {
        req: u64,
    },
    OpFailed {
        req: u64,
        message: String,
    },
    /// QEMU is gone and the helper exits next.
    Stopped {
        req: u64,
    },
    GuestStopped,
    StoppedWithError {
        message: String,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("frame of {0} bytes exceeds the limit")]
    TooLarge(usize),
    #[error("invalid message: {0}")]
    Invalid(String),
}

pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, FrameError> {
    let mut frame = vec![0u8; HEADER_LEN];
    serde_json::to_writer(&mut frame, message)
        .map_err(|error| FrameError::Invalid(error.to_string()))?;
    let length = frame.len() - HEADER_LEN;
    if length > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge(length));
    }
    let length = u32::try_from(length).map_err(|_| FrameError::TooLarge(length))?;
    frame[..HEADER_LEN].copy_from_slice(&length.to_be_bytes());
    Ok(frame)
}

pub fn decode<T: DeserializeOwned>(payload: &[u8]) -> Result<T, FrameError> {
    serde_json::from_slice(payload).map_err(|error| FrameError::Invalid(error.to_string()))
}

/// Reassembles frames from arbitrary read boundaries.
#[derive(Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
}

impl FrameDecoder {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        let Some(header) = self.buffer.first_chunk::<HEADER_LEN>() else {
            return Ok(None);
        };
        let length = u32::from_be_bytes(*header) as usize;
        if length > MAX_FRAME_LEN {
            return Err(FrameError::TooLarge(length));
        }
        if self.buffer.len() < HEADER_LEN + length {
            return Ok(None);
        }
        let payload = self.buffer[HEADER_LEN..HEADER_LEN + length].to_vec();
        self.buffer.drain(..HEADER_LEN + length);
        Ok(Some(payload))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn roundtrip<T: Serialize + DeserializeOwned + std::fmt::Debug + PartialEq>(message: T) {
        let frame = encode(&message).unwrap();
        let mut decoder = FrameDecoder::default();
        // Every split point of the stream gives the same message.
        for byte in &frame[..frame.len() - 1] {
            decoder.push(std::slice::from_ref(byte));
            assert_eq!(decoder.next_frame().unwrap(), None);
        }
        decoder.push(&frame[frame.len() - 1..]);
        let payload = decoder.next_frame().unwrap().unwrap();
        assert_eq!(decode::<T>(&payload).unwrap(), message);
    }

    #[test]
    fn messages_survive_any_read_boundary() {
        roundtrip(DaemonMessage::ForceStop { req: 7 });
        roundtrip(DaemonMessage::SetShares {
            req: 8,
            shares: vec![
                ShareConfig {
                    key: "p-1".into(),
                    path: "/Users/a/b c".into(),
                    read_only: true,
                    conversations: None,
                },
                ShareConfig {
                    key: "conversations".into(),
                    path: "/d/instances/1/conversations".into(),
                    read_only: false,
                    conversations: Some(ConversationConfig {
                        library: "/Users/a/.claude/projects".into(),
                        rules: cm_conversations::Rules::new(vec![cm_conversations::Folder::new(
                            "/Users/a/b c",
                            "/Users/a/b c",
                        )]),
                        origin_log: "/d/instances/1/conversation-origins.jsonl".into(),
                        account: "1".into(),
                    }),
                },
            ],
        });
        roundtrip(HelperMessage::Configured);
        roundtrip(HelperMessage::Hello {
            protocol: PROTOCOL_VERSION,
            helper_version: "1".into(),
            pid: 3,
        });
    }

    #[test]
    fn older_configure_requests_default_the_disk_serial() {
        let request: ConfigureRequest = serde_json::from_str(
            r#"{
                "protocol": 2,
                "instance_id": "3f2a-1",
                "cpus": 2,
                "memory_mib": 2048,
                "mac": "02:00:00:00:00:01",
                "qemu": "/q",
                "firmware": "/f",
                "root_disk": "/r",
                "seed_disk": "/s",
                "uefi_vars": "/v",
                "console_log": "/c",
                "lock_path": "/l",
                "owner_uid": 501,
                "owner_gid": 20,
                "shares": []
            }"#,
        )
        .unwrap();

        assert_eq!(request.disk_serial, None);
        assert_eq!(request.presentation, None);
        assert_eq!(request.disk_identity, None);
        assert!(request.smbios.is_empty());
        assert!(request.hidden.is_empty());
    }

    #[test]
    fn older_share_configs_are_plain_folders() {
        let share: ShareConfig =
            serde_json::from_str(r#"{"key":"p-1","path":"/a","read_only":false}"#).unwrap();
        assert_eq!(share.conversations, None);
    }

    #[test]
    fn messages_use_snake_case_type_tags() {
        let frame = encode(&HelperMessage::GuestStopped).unwrap();
        assert_eq!(&frame[4..], br#"{"type":"guest_stopped"}"#);
    }

    #[test]
    fn oversized_frames_are_refused() {
        let mut decoder = FrameDecoder::default();
        decoder.push(&(MAX_FRAME_LEN as u32 + 1).to_be_bytes());
        assert_eq!(
            decoder.next_frame(),
            Err(FrameError::TooLarge(MAX_FRAME_LEN + 1))
        );
    }

    #[test]
    fn unknown_messages_are_refused() {
        assert!(decode::<HelperMessage>(br#"{"type":"surprise"}"#).is_err());
    }
}
