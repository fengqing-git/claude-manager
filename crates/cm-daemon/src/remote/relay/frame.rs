//! The relay's binary frames (the server's `docs/api.md` §4.18). Numbers are big-endian and a
//! device id is the 16 bytes of its UUID. The test vectors are the server's own
//! (`cmb_core::relay`).

use cm_remote::DeviceId;

pub(crate) const HELLO: u8 = 0x00;
pub(crate) const DATA: u8 = 0x01;
pub(crate) const PRESENCE: u8 = 0x02;
pub(crate) const UNDELIVERABLE: u8 = 0x03;
pub(crate) const NEW_DEVICE: u8 = 0x04;
pub(crate) const STATUS: u8 = 0x05;

const ID: usize = 16;
/// Type, device id and sequence.
pub(crate) const DATA_HEADER: usize = 1 + ID + 4;
/// The largest payload the relay documents; its hello may say less.
pub(crate) const MAX_PAYLOAD: usize = 64 * 1024;
/// The longest frame the relay sends: a data frame with the largest payload.
pub(crate) const MAX_FRAME: usize = DATA_HEADER + MAX_PAYLOAD;
const HELLO_LEN: usize = 1 + 1 + ID + 4 + 2;
const PRESENCE_ENTRY: usize = ID + 2;
const UNDELIVERABLE_LEN: usize = 1 + ID + 4 + 1;
const NEW_DEVICE_HEADER: usize = 1 + ID + 1;
/// The longest name a new-device frame carries.
const MAX_NEW_DEVICE_NAME: usize = 512;
const PHONE: u8 = 2;
const COMPUTER: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceKind {
    Computer,
    Phone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Undeliverable {
    /// Not connected, not the member's or not a device at all: the relay does not say which.
    Offline,
    /// The destination's queue is full.
    Busy,
    /// This computer sent faster than the relay passes on.
    RateLimited,
}

/// What this computer tells the member's phones about itself, which the relay keeps for a day
/// after it disconnects and clears when it connects again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComputerStatus {
    Asleep,
    RemoteOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PresenceEntry {
    pub(crate) device: DeviceId,
    pub(crate) is_online: bool,
    pub(crate) kind: DeviceKind,
}

/// A frame the relay sent. The payload of a data frame is the caller's to parse.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ServerFrame<'a> {
    Hello {
        version: u8,
        device: DeviceId,
        max_payload: u32,
        idle_seconds: u16,
    },
    Data {
        from: DeviceId,
        sequence: u32,
        payload: &'a [u8],
    },
    Presence(Vec<PresenceEntry>),
    Undeliverable {
        to: DeviceId,
        sequence: u32,
        reason: Undeliverable,
    },
    /// A device signed in to the member with a phone sign-in code. `name` is the device's own
    /// and untrusted.
    NewDevice {
        device: DeviceId,
        kind: Option<DeviceKind>,
        name: &'a str,
    },
}

/// Why a frame could not be read. Types this version does not know are [`FrameError::Type`]:
/// a newer relay may send them, and they are skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum FrameError {
    #[error("the frame is empty")]
    Empty,
    #[error("frame type {0:#04x} is not known")]
    Type(u8),
    #[error("the frame is shorter than its header")]
    Short,
    #[error("the frame has bytes after its entries")]
    Trailing,
    #[error("the frame carries a value this version does not know")]
    Value,
    #[error("the frame is longer than the relay sends")]
    TooLong,
}

pub(crate) fn parse(frame: &[u8]) -> Result<ServerFrame<'_>, FrameError> {
    let kind = *frame.first().ok_or(FrameError::Empty)?;
    if frame.len() > MAX_FRAME {
        return Err(FrameError::TooLong);
    }
    match kind {
        HELLO => {
            if frame.len() != HELLO_LEN {
                return Err(FrameError::Short);
            }
            Ok(ServerFrame::Hello {
                version: frame[1],
                device: id_at(frame, 2),
                max_payload: u32_at(frame, 2 + ID),
                idle_seconds: u16::from_be_bytes([frame[6 + ID], frame[7 + ID]]),
            })
        }
        DATA => {
            if frame.len() <= DATA_HEADER {
                return Err(FrameError::Short);
            }
            Ok(ServerFrame::Data {
                from: id_at(frame, 1),
                sequence: u32_at(frame, 1 + ID),
                payload: &frame[DATA_HEADER..],
            })
        }
        PRESENCE => {
            let (entries, rest) = frame[1..].as_chunks::<PRESENCE_ENTRY>();
            if !rest.is_empty() {
                return Err(FrameError::Trailing);
            }
            entries
                .iter()
                .map(|entry| {
                    Ok(PresenceEntry {
                        device: id_at(entry, 0),
                        is_online: match entry[ID] {
                            0 => false,
                            1 => true,
                            _ => return Err(FrameError::Value),
                        },
                        kind: match entry[ID + 1] {
                            COMPUTER => DeviceKind::Computer,
                            PHONE => DeviceKind::Phone,
                            _ => return Err(FrameError::Value),
                        },
                    })
                })
                .collect::<Result<_, _>>()
                .map(ServerFrame::Presence)
        }
        UNDELIVERABLE => {
            if frame.len() != UNDELIVERABLE_LEN {
                return Err(FrameError::Short);
            }
            Ok(ServerFrame::Undeliverable {
                to: id_at(frame, 1),
                sequence: u32_at(frame, 1 + ID),
                reason: match frame[1 + ID + 4] {
                    1 => Undeliverable::Offline,
                    2 => Undeliverable::Busy,
                    3 => Undeliverable::RateLimited,
                    _ => return Err(FrameError::Value),
                },
            })
        }
        NEW_DEVICE => {
            if frame.len() <= NEW_DEVICE_HEADER {
                return Err(FrameError::Short);
            }
            let name = &frame[NEW_DEVICE_HEADER..];
            if name.len() > MAX_NEW_DEVICE_NAME {
                return Err(FrameError::TooLong);
            }
            Ok(ServerFrame::NewDevice {
                device: id_at(frame, 1),
                kind: match frame[1 + ID] {
                    COMPUTER => Some(DeviceKind::Computer),
                    PHONE => Some(DeviceKind::Phone),
                    _ => None,
                },
                name: std::str::from_utf8(name).map_err(|_| FrameError::Value)?,
            })
        }
        other => Err(FrameError::Type(other)),
    }
}

/// Sets this computer's status at the relay.
pub(crate) fn status(status: ComputerStatus) -> Vec<u8> {
    let code = match status {
        ComputerStatus::Asleep => 1,
        ComputerStatus::RemoteOff => 2,
    };
    vec![STATUS, code]
}

/// A data frame to `device`. The payload is at most [`MAX_PAYLOAD`] bytes, which the caller's
/// [`cm_remote::PayloadLimit`] already keeps to.
pub(crate) fn data(device: DeviceId, sequence: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(DATA_HEADER + payload.len());
    frame.push(DATA);
    frame.extend_from_slice(device.as_bytes());
    frame.extend_from_slice(&sequence.to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

fn id_at(frame: &[u8], start: usize) -> DeviceId {
    let mut bytes = [0u8; ID];
    bytes.copy_from_slice(&frame[start..start + ID]);
    DeviceId::from_bytes(bytes)
}

fn u32_at(frame: &[u8], start: usize) -> u32 {
    u32::from_be_bytes([
        frame[start],
        frame[start + 1],
        frame[start + 2],
        frame[start + 3],
    ])
}

/// Frames as the relay writes them, for the fake relays of the tests.
#[cfg(test)]
pub(crate) mod server {
    use super::*;

    pub(crate) fn hello(device: DeviceId, max_payload: u32, idle_seconds: u16) -> Vec<u8> {
        let mut frame = vec![HELLO, 1];
        frame.extend_from_slice(device.as_bytes());
        frame.extend_from_slice(&max_payload.to_be_bytes());
        frame.extend_from_slice(&idle_seconds.to_be_bytes());
        frame
    }

    pub(crate) fn presence(entries: &[(DeviceId, bool)]) -> Vec<u8> {
        let mut frame = vec![PRESENCE];
        for (device, is_online) in entries {
            frame.extend_from_slice(device.as_bytes());
            frame.push(u8::from(*is_online));
            frame.push(PHONE);
        }
        frame
    }

    pub(crate) fn undeliverable(to: DeviceId, sequence: u32, reason: u8) -> Vec<u8> {
        let mut frame = vec![UNDELIVERABLE];
        frame.extend_from_slice(to.as_bytes());
        frame.extend_from_slice(&sequence.to_be_bytes());
        frame.push(reason);
        frame
    }

    pub(crate) fn new_device(device: DeviceId, kind: u8, name: &[u8]) -> Vec<u8> {
        let mut frame = vec![NEW_DEVICE];
        frame.extend_from_slice(device.as_bytes());
        frame.push(kind);
        frame.extend_from_slice(name);
        frame
    }

    /// What a device's data frame becomes on its way out of the relay.
    pub(crate) fn readdress(frame: &[u8], from: DeviceId) -> Vec<u8> {
        let mut frame = frame.to_vec();
        frame[1..1 + ID].copy_from_slice(from.as_bytes());
        frame
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
