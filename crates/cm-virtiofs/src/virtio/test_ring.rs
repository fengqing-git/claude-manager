//! A split ring on anonymous memory, driven the way a guest driver would.

use std::sync::Arc;

use super::chain::{ChainError, DescriptorChain, parse_chain};
use super::guest_memory::{GuestMemory, GuestRange};
use super::ring::{AvailRing, RingAddresses, RingParts, UsedRing};

pub(crate) const GUEST_BASE: u64 = 0x4000_0000;
pub(crate) const USER_BASE: u64 = 0x7000_0000_0000;
pub(crate) const MEMORY_SIZE: usize = 8 * 1024 * 1024;

const DESCRIPTORS: u64 = 0;
const AVAIL: u64 = 0x10_0000;
const USED: u64 = 0x20_0000;
/// Guest address of a free area that tests can use for buffers and indirect tables.
pub(crate) const DATA: u64 = GUEST_BASE + 0x30_0000;

pub(crate) const NEXT: u16 = 1;
pub(crate) const WRITE: u16 = 2;
pub(crate) const INDIRECT: u16 = 4;

pub(crate) struct TestRing {
    memory: Arc<GuestMemory>,
    parts: RingParts,
    whole: GuestRange,
}

impl TestRing {
    pub(crate) fn new(size: u16) -> Self {
        let memory = Arc::new(GuestMemory::anonymous(&[(
            GUEST_BASE,
            USER_BASE,
            MEMORY_SIZE,
        )]));
        let addresses = Self::addresses_for();
        let parts = RingParts::resolve(&memory, size, addresses).unwrap();
        let whole = memory
            .range_at_guest_phys(GUEST_BASE, MEMORY_SIZE as u64)
            .unwrap();
        Self {
            memory,
            parts,
            whole,
        }
    }

    fn addresses_for() -> RingAddresses {
        RingAddresses {
            descriptor_table: USER_BASE + DESCRIPTORS,
            avail: USER_BASE + AVAIL,
            used: USER_BASE + USED,
        }
    }

    pub(crate) fn addresses(&self) -> RingAddresses {
        Self::addresses_for()
    }

    pub(crate) fn user_end(&self) -> u64 {
        USER_BASE + MEMORY_SIZE as u64
    }

    pub(crate) fn memory(&self) -> &GuestMemory {
        &self.memory
    }

    pub(crate) fn avail_ring(&self, next_avail: u16) -> AvailRing {
        AvailRing::new(Arc::clone(&self.memory), self.parts, next_avail)
    }

    pub(crate) fn used_ring(&self) -> UsedRing {
        UsedRing::new(Arc::clone(&self.memory), self.parts).unwrap()
    }

    pub(crate) fn parse(
        &self,
        head: u16,
        allow_indirect: bool,
    ) -> Result<DescriptorChain, ChainError> {
        parse_chain(&self.memory, &self.parts, head, allow_indirect)
    }

    fn at(&self, guest_address: u64) -> usize {
        (guest_address - GUEST_BASE) as usize
    }

    pub(crate) fn write_memory(&self, guest_address: u64, bytes: &[u8]) {
        self.memory
            .write_bytes(self.whole, self.at(guest_address), bytes)
            .unwrap();
    }

    pub(crate) fn read_memory(&self, guest_address: u64, len: usize) -> Vec<u8> {
        let mut out = vec![0; len];
        self.memory
            .read_bytes(self.whole, self.at(guest_address), &mut out)
            .unwrap();
        out
    }

    /// Writes one descriptor into the table that starts at `table`.
    pub(crate) fn write_descriptor_at(
        &self,
        table: u64,
        index: u16,
        address: u64,
        len: u32,
        flags: u16,
        next: u16,
    ) {
        let mut raw = [0u8; 16];
        raw[0..8].copy_from_slice(&address.to_le_bytes());
        raw[8..12].copy_from_slice(&len.to_le_bytes());
        raw[12..14].copy_from_slice(&flags.to_le_bytes());
        raw[14..16].copy_from_slice(&next.to_le_bytes());
        self.write_memory(table + u64::from(index) * 16, &raw);
    }

    pub(crate) fn set_descriptor(&self, index: u16, address: u64, len: u32, flags: u16, next: u16) {
        self.write_descriptor_at(GUEST_BASE + DESCRIPTORS, index, address, len, flags, next);
    }

    pub(crate) fn set_avail_flags(&self, flags: u16) {
        self.write_memory(GUEST_BASE + AVAIL, &flags.to_le_bytes());
    }

    pub(crate) fn set_avail_index(&self, index: u16) {
        self.write_memory(GUEST_BASE + AVAIL + 2, &index.to_le_bytes());
    }

    pub(crate) fn set_avail_entry(&self, slot: usize, head: u16) {
        self.write_memory(
            GUEST_BASE + AVAIL + 4 + slot as u64 * 2,
            &head.to_le_bytes(),
        );
    }

    pub(crate) fn make_available(&self, heads: &[u16]) {
        for (slot, head) in heads.iter().enumerate() {
            self.set_avail_entry(slot, *head);
        }
        self.set_avail_index(heads.len() as u16);
    }

    pub(crate) fn set_used_index(&self, index: u16) {
        self.write_memory(GUEST_BASE + USED + 2, &index.to_le_bytes());
    }

    pub(crate) fn used_index(&self) -> u16 {
        let bytes = self.read_memory(GUEST_BASE + USED + 2, 2);
        u16::from_le_bytes([bytes[0], bytes[1]])
    }

    pub(crate) fn used_entry(&self, slot: usize) -> (u32, u32) {
        let bytes = self.read_memory(GUEST_BASE + USED + 4 + slot as u64 * 8, 8);
        (
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        )
    }
}
