//! Walks a descriptor chain into checked readable and writable buffers.

use super::guest_memory::{GuestAccessError, GuestMemory, GuestRange};
use super::ring::RingParts;

/// FUSE's largest write or read of 1 MiB, its headers, and headroom. A chain above this is not
/// something our driver can legitimately send.
pub(crate) const MAX_CHAIN_BYTES: u64 = 2 * 1024 * 1024;

const DESCRIPTOR_SIZE: usize = 16;
const F_NEXT: u16 = 1;
const F_WRITE: u16 = 2;
const F_INDIRECT: u16 = 4;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ChainError {
    #[error("the chain has more than {limit} descriptors")]
    TooManyDescriptors { limit: usize },
    #[error("descriptor index {index} is outside a table of {table_len}")]
    IndexOutOfRange { index: usize, table_len: usize },
    #[error("an indirect descriptor was used without negotiating them")]
    IndirectNotNegotiated,
    #[error("an indirect table refers to another indirect table")]
    NestedIndirect,
    #[error("an indirect descriptor also has the next flag")]
    IndirectWithNext,
    #[error("indirect table length {len} is invalid")]
    InvalidIndirectLength { len: u32 },
    #[error("an indirect table is outside guest memory")]
    IndirectTableNotMapped,
    #[error("a buffer of {len} bytes is outside guest memory")]
    BufferNotMapped { len: u32 },
    #[error("a readable descriptor follows a writable one")]
    ReadableAfterWritable,
    #[error("the chain is longer than the limit of {MAX_CHAIN_BYTES} bytes")]
    TooLong,
    #[error(transparent)]
    Access(#[from] GuestAccessError),
}

/// Guest buffers in order, addressed as one continuous byte sequence.
#[derive(Debug, Default)]
pub(crate) struct Segments {
    ranges: Vec<GuestRange>,
    total_len: usize,
}

impl Segments {
    pub(crate) fn total_len(&self) -> usize {
        self.total_len
    }

    /// The ranges covering up to `len` bytes starting at byte `offset`.
    pub(crate) fn slice(&self, mut offset: usize, mut len: usize) -> Vec<GuestRange> {
        let mut slice = Vec::new();
        for range in &self.ranges {
            if len == 0 {
                break;
            }
            if offset >= range.len() {
                offset -= range.len();
                continue;
            }
            if let Some(part) = range.subrange(offset, len) {
                len -= part.len();
                slice.push(part);
            }
            offset = 0;
        }
        slice
    }
}

/// A chain that passed validation. Its buffers were translated when it was parsed and are not
/// read from the descriptors again.
#[derive(Debug)]
pub(crate) struct DescriptorChain {
    pub(crate) head: u16,
    pub(crate) readable: Segments,
    pub(crate) writable: Segments,
}

struct Descriptor {
    address: u64,
    len: u32,
    flags: u16,
    next: u16,
}

fn read_descriptor(
    memory: &GuestMemory,
    table: GuestRange,
    index: usize,
) -> Result<Descriptor, ChainError> {
    let mut raw = [0u8; DESCRIPTOR_SIZE];
    memory.read_bytes(table, index * DESCRIPTOR_SIZE, &mut raw)?;
    let [
        a0,
        a1,
        a2,
        a3,
        a4,
        a5,
        a6,
        a7,
        l0,
        l1,
        l2,
        l3,
        f0,
        f1,
        n0,
        n1,
    ] = raw;
    Ok(Descriptor {
        address: u64::from_le_bytes([a0, a1, a2, a3, a4, a5, a6, a7]),
        len: u32::from_le_bytes([l0, l1, l2, l3]),
        flags: u16::from_le_bytes([f0, f1]),
        next: u16::from_le_bytes([n0, n1]),
    })
}

/// Validates the chain starting at `head`, which the caller has checked against the queue size.
pub(crate) fn parse_chain(
    memory: &GuestMemory,
    parts: &RingParts,
    head: u16,
    allow_indirect: bool,
) -> Result<DescriptorChain, ChainError> {
    let limit = usize::from(parts.size);
    let mut table = parts.descriptor_table;
    let mut table_len = limit;
    let mut index = usize::from(head);
    let mut is_indirect = false;
    let mut visited = 0;
    let mut total_len = 0u64;
    let mut has_writable = false;
    let mut chain = DescriptorChain {
        head,
        readable: Segments::default(),
        writable: Segments::default(),
    };

    loop {
        // Also what catches a `next` loop: a chain cannot visit more entries than the queue has.
        visited += 1;
        if visited > limit {
            return Err(ChainError::TooManyDescriptors { limit });
        }
        if index >= table_len {
            return Err(ChainError::IndexOutOfRange { index, table_len });
        }
        let descriptor = read_descriptor(memory, table, index)?;

        if descriptor.flags & F_INDIRECT != 0 {
            if !allow_indirect {
                return Err(ChainError::IndirectNotNegotiated);
            }
            if is_indirect {
                return Err(ChainError::NestedIndirect);
            }
            if descriptor.flags & F_NEXT != 0 {
                return Err(ChainError::IndirectWithNext);
            }
            let len = descriptor.len as usize;
            if len == 0 || !len.is_multiple_of(DESCRIPTOR_SIZE) || len / DESCRIPTOR_SIZE > limit {
                return Err(ChainError::InvalidIndirectLength {
                    len: descriptor.len,
                });
            }
            table = memory
                .range_at_guest_phys(descriptor.address, u64::from(descriptor.len))
                .ok_or(ChainError::IndirectTableNotMapped)?;
            table_len = len / DESCRIPTOR_SIZE;
            index = 0;
            is_indirect = true;
            continue;
        }

        let is_writable = descriptor.flags & F_WRITE != 0;
        if !is_writable && has_writable {
            return Err(ChainError::ReadableAfterWritable);
        }
        has_writable = is_writable;
        total_len += u64::from(descriptor.len);
        if total_len > MAX_CHAIN_BYTES {
            return Err(ChainError::TooLong);
        }
        let target = if is_writable {
            &mut chain.writable
        } else {
            &mut chain.readable
        };
        if !memory.split_guest_phys(
            descriptor.address,
            u64::from(descriptor.len),
            &mut target.ranges,
        ) {
            return Err(ChainError::BufferNotMapped {
                len: descriptor.len,
            });
        }
        target.total_len += descriptor.len as usize;

        if descriptor.flags & F_NEXT == 0 {
            return Ok(chain);
        }
        index = usize::from(descriptor.next);
    }
}

#[cfg(test)]
#[path = "chain_tests.rs"]
mod tests;
