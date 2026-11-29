//! The vhost-user wire format. Numbers are native-endian: both ends share a host.

use std::io;

use crate::virtio::guest_mapping::{MapError, RegionLayout};

pub(super) const HEADER_SIZE: usize = 12;
/// Larger than any payload QEMU's union can hold, and far larger than anything handled here.
pub(super) const MAX_PAYLOAD_SIZE: usize = 4096;
/// QEMU sends at most this many regions and file descriptors without CONFIGURE_MEM_SLOTS.
pub(super) const MAX_REGIONS: usize = 8;

const VERSION: u32 = 1;
const FLAG_REPLY: u32 = 1 << 2;
const FLAG_NEED_REPLY: u32 = 1 << 3;

pub(super) const GET_FEATURES: u32 = 1;
pub(super) const SET_FEATURES: u32 = 2;
pub(super) const SET_OWNER: u32 = 3;
pub(super) const RESET_OWNER: u32 = 4;
pub(super) const SET_MEM_TABLE: u32 = 5;
pub(super) const SET_VRING_NUM: u32 = 8;
pub(super) const SET_VRING_ADDR: u32 = 9;
pub(super) const SET_VRING_BASE: u32 = 10;
pub(super) const GET_VRING_BASE: u32 = 11;
pub(super) const SET_VRING_KICK: u32 = 12;
pub(super) const SET_VRING_CALL: u32 = 13;
pub(super) const SET_VRING_ERR: u32 = 14;
pub(super) const GET_PROTOCOL_FEATURES: u32 = 15;
pub(super) const SET_PROTOCOL_FEATURES: u32 = 16;
pub(super) const GET_QUEUE_NUM: u32 = 17;
pub(super) const SET_VRING_ENABLE: u32 = 18;

const VRING_INDEX_MASK: u64 = 0xff;
const VRING_NO_FD: u64 = 1 << 8;
const REGION_SIZE: usize = 32;
const VRING_ADDRESS_SIZE: usize = 40;

#[derive(Debug, thiserror::Error)]
pub(super) enum ProtocolError {
    #[error("unsupported message flags {flags:#x}")]
    InvalidFlags { flags: u32 },
    #[error("a payload of {size} bytes is over the limit")]
    PayloadTooLarge { size: u32 },
    #[error("message {request} has a payload of {actual} bytes")]
    InvalidPayload { request: u32, actual: usize },
    #[error("message {request} came with {actual} file descriptors")]
    InvalidDescriptorCount { request: u32, actual: usize },
    #[error("a message came with more file descriptors than allowed")]
    TooManyDescriptors,
    #[error("the connection closed in the middle of a message")]
    TruncatedMessage,
    #[error("vring index {index} does not exist")]
    InvalidVringIndex { index: u64 },
    #[error("vring message value {value:#x} is invalid")]
    InvalidVringValue { value: u64 },
    #[error("vring address flags {flags:#x} are not supported")]
    UnsupportedVringFlags { flags: u32 },
    #[error("a kick descriptor is required: polling is not supported")]
    PollingNotSupported,
    #[error("features {requested:#x} include some that were not offered")]
    UnofferedFeatures { requested: u64 },
    #[error("a memory table with {regions} regions is invalid")]
    InvalidRegionCount { regions: u32 },
    #[error("invalid memory table")]
    MemoryTable(#[from] MapError),
}

impl From<ProtocolError> for io::Error {
    fn from(error: ProtocolError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    pub(super) request: u32,
    pub(super) flags: u32,
    pub(super) size: u32,
}

impl Header {
    pub(super) fn parse(bytes: [u8; HEADER_SIZE]) -> Result<Self, ProtocolError> {
        let [r0, r1, r2, r3, f0, f1, f2, f3, s0, s1, s2, s3] = bytes;
        let header = Self {
            request: u32::from_ne_bytes([r0, r1, r2, r3]),
            flags: u32::from_ne_bytes([f0, f1, f2, f3]),
            size: u32::from_ne_bytes([s0, s1, s2, s3]),
        };
        if header.flags & !FLAG_NEED_REPLY != VERSION {
            return Err(ProtocolError::InvalidFlags {
                flags: header.flags,
            });
        }
        if header.size as usize > MAX_PAYLOAD_SIZE {
            return Err(ProtocolError::PayloadTooLarge { size: header.size });
        }
        Ok(header)
    }

    pub(super) fn is_reply_needed(self) -> bool {
        self.flags & FLAG_NEED_REPLY != 0
    }
}

pub(super) fn encode_reply(request: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_SIZE + payload.len());
    bytes.extend_from_slice(&request.to_ne_bytes());
    bytes.extend_from_slice(&(VERSION | FLAG_REPLY).to_ne_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn field_u32(payload: &[u8], at: usize) -> Option<u32> {
    let bytes = payload.get(at..at.checked_add(4)?)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

fn field_u64(payload: &[u8], at: usize) -> Option<u64> {
    let bytes = payload.get(at..at.checked_add(8)?)?;
    Some(u64::from_ne_bytes(bytes.try_into().ok()?))
}

pub(super) fn parse_u64(request: u32, payload: &[u8]) -> Result<u64, ProtocolError> {
    let invalid = || ProtocolError::InvalidPayload {
        request,
        actual: payload.len(),
    };
    if payload.len() != 8 {
        return Err(invalid());
    }
    field_u64(payload, 0).ok_or_else(invalid)
}

pub(super) fn expect_empty(request: u32, payload: &[u8]) -> Result<(), ProtocolError> {
    if payload.is_empty() {
        Ok(())
    } else {
        Err(ProtocolError::InvalidPayload {
            request,
            actual: payload.len(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VringState {
    pub(super) index: u32,
    pub(super) num: u32,
}

impl VringState {
    pub(super) fn parse(request: u32, payload: &[u8]) -> Result<Self, ProtocolError> {
        let invalid = || ProtocolError::InvalidPayload {
            request,
            actual: payload.len(),
        };
        if payload.len() != 8 {
            return Err(invalid());
        }
        Ok(Self {
            index: field_u32(payload, 0).ok_or_else(invalid)?,
            num: field_u32(payload, 4).ok_or_else(invalid)?,
        })
    }

    pub(super) fn encode(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(8);
        bytes.extend_from_slice(&self.index.to_ne_bytes());
        bytes.extend_from_slice(&self.num.to_ne_bytes());
        bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VringAddress {
    pub(super) index: u32,
    pub(super) flags: u32,
    pub(super) descriptor_table: u64,
    pub(super) used: u64,
    pub(super) avail: u64,
}

impl VringAddress {
    pub(super) fn parse(request: u32, payload: &[u8]) -> Result<Self, ProtocolError> {
        let invalid = || ProtocolError::InvalidPayload {
            request,
            actual: payload.len(),
        };
        if payload.len() != VRING_ADDRESS_SIZE {
            return Err(invalid());
        }
        Ok(Self {
            index: field_u32(payload, 0).ok_or_else(invalid)?,
            flags: field_u32(payload, 4).ok_or_else(invalid)?,
            descriptor_table: field_u64(payload, 8).ok_or_else(invalid)?,
            used: field_u64(payload, 16).ok_or_else(invalid)?,
            avail: field_u64(payload, 24).ok_or_else(invalid)?,
        })
    }
}

/// The payload of SET_VRING_KICK, SET_VRING_CALL and SET_VRING_ERR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VringFile {
    pub(super) index: u32,
    pub(super) has_fd: bool,
}

impl VringFile {
    pub(super) fn parse(request: u32, payload: &[u8]) -> Result<Self, ProtocolError> {
        let value = parse_u64(request, payload)?;
        if value & !(VRING_INDEX_MASK | VRING_NO_FD) != 0 {
            return Err(ProtocolError::InvalidVringValue { value });
        }
        Ok(Self {
            index: (value & VRING_INDEX_MASK) as u32,
            has_fd: value & VRING_NO_FD == 0,
        })
    }
}

pub(super) fn parse_memory_table(
    request: u32,
    payload: &[u8],
) -> Result<Vec<RegionLayout>, ProtocolError> {
    let invalid = || ProtocolError::InvalidPayload {
        request,
        actual: payload.len(),
    };
    let regions = field_u32(payload, 0).ok_or_else(invalid)?;
    let count = regions as usize;
    if count == 0 || count > MAX_REGIONS {
        return Err(ProtocolError::InvalidRegionCount { regions });
    }
    // QEMU sends only the regions in use, while the spec's table always has room for eight.
    let needed = 8 + count * REGION_SIZE;
    if payload.len() < needed {
        return Err(invalid());
    }
    (0..count)
        .map(|index| {
            let at = 8 + index * REGION_SIZE;
            Ok(RegionLayout {
                guest_phys_addr: field_u64(payload, at).ok_or_else(invalid)?,
                size: field_u64(payload, at + 8).ok_or_else(invalid)?,
                userspace_addr: field_u64(payload, at + 16).ok_or_else(invalid)?,
                mmap_offset: field_u64(payload, at + 24).ok_or_else(invalid)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header_bytes(request: u32, flags: u32, size: u32) -> [u8; HEADER_SIZE] {
        let mut bytes = [0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(&request.to_ne_bytes());
        bytes[4..8].copy_from_slice(&flags.to_ne_bytes());
        bytes[8..12].copy_from_slice(&size.to_ne_bytes());
        bytes
    }

    #[test]
    fn parses_a_valid_header() {
        let header = Header::parse(header_bytes(GET_FEATURES, VERSION, 8)).unwrap();
        assert_eq!(header.request, GET_FEATURES);
        assert_eq!(header.size, 8);
        assert!(!header.is_reply_needed());

        let header = Header::parse(header_bytes(1, VERSION | FLAG_NEED_REPLY, 0)).unwrap();
        assert!(header.is_reply_needed());
    }

    #[test]
    fn rejects_other_versions_replies_and_unknown_flags() {
        for flags in [0, 2, 3, VERSION | FLAG_REPLY, VERSION | (1 << 4)] {
            assert!(
                matches!(
                    Header::parse(header_bytes(1, flags, 0)),
                    Err(ProtocolError::InvalidFlags { .. })
                ),
                "flags {flags:#x}"
            );
        }
    }

    #[test]
    fn rejects_a_payload_over_the_limit() {
        let too_large = MAX_PAYLOAD_SIZE as u32 + 1;
        assert!(matches!(
            Header::parse(header_bytes(1, VERSION, too_large)),
            Err(ProtocolError::PayloadTooLarge { .. })
        ));
        assert!(matches!(
            Header::parse(header_bytes(1, VERSION, u32::MAX)),
            Err(ProtocolError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn encodes_a_reply_with_the_reply_flag() {
        let bytes = encode_reply(GET_QUEUE_NUM, &2u64.to_ne_bytes());
        assert_eq!(bytes.len(), HEADER_SIZE + 8);
        assert_eq!(bytes[0..4], GET_QUEUE_NUM.to_ne_bytes());
        assert_eq!(bytes[4..8], (VERSION | FLAG_REPLY).to_ne_bytes());
        assert_eq!(bytes[8..12], 8u32.to_ne_bytes());
        assert_eq!(bytes[12..], 2u64.to_ne_bytes());
    }

    #[test]
    fn payloads_must_have_exactly_the_right_size() {
        assert!(parse_u64(1, &[0; 7]).is_err());
        assert!(parse_u64(1, &[0; 9]).is_err());
        assert!(VringState::parse(1, &[0; 4]).is_err());
        assert!(VringAddress::parse(1, &[0; 39]).is_err());
        assert!(expect_empty(1, &[0]).is_err());
    }

    #[test]
    fn splits_a_vring_file_value() {
        let value = 1u64 | VRING_NO_FD;
        let file = VringFile::parse(1, &value.to_ne_bytes()).unwrap();
        assert_eq!(file.index, 1);
        assert!(!file.has_fd);
        assert!(VringFile::parse(1, &(1u64 << 9).to_ne_bytes()).is_err());
    }

    #[test]
    fn parses_only_the_regions_in_use() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&1u32.to_ne_bytes());
        payload.extend_from_slice(&0u32.to_ne_bytes());
        for value in [10u64, 20, 30, 40] {
            payload.extend_from_slice(&value.to_ne_bytes());
        }
        assert_eq!(
            parse_memory_table(5, &payload).unwrap(),
            [RegionLayout {
                guest_phys_addr: 10,
                size: 20,
                userspace_addr: 30,
                mmap_offset: 40,
            }]
        );
        assert!(parse_memory_table(5, &payload[..payload.len() - 1]).is_err());
    }

    #[test]
    fn rejects_a_memory_table_with_no_or_too_many_regions() {
        for regions in [0u32, 9, u32::MAX] {
            let mut payload = vec![0u8; 4096];
            payload[0..4].copy_from_slice(&regions.to_ne_bytes());
            assert!(matches!(
                parse_memory_table(5, &payload),
                Err(ProtocolError::InvalidRegionCount { .. })
            ));
        }
        assert!(parse_memory_table(5, &[0; 3]).is_err());
    }
}
