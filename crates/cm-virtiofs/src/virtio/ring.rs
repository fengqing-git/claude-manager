//! The available and used rings of a split virtqueue.
//!
//! Fields are read once into a local and validated there, because the guest can rewrite them at
//! any moment.

use std::sync::Arc;
use std::sync::atomic::{Ordering, fence};

use super::guest_memory::{GuestAccessError, GuestMemory, GuestRange};

const DESCRIPTOR_ALIGNMENT: usize = 16;
const AVAIL_ALIGNMENT: usize = 2;
const USED_ALIGNMENT: usize = 4;
const DESCRIPTOR_SIZE: u64 = 16;

const AVAIL_FLAGS: usize = 0;
const AVAIL_INDEX: usize = 2;
const AVAIL_ENTRIES: usize = 4;
const AVAIL_F_NO_INTERRUPT: u16 = 1;

const USED_INDEX: usize = 2;
const USED_ENTRIES: usize = 4;
const USED_ENTRY_SIZE: usize = 8;

/// Where the frontend says the ring parts are, in its own address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RingAddresses {
    pub(crate) descriptor_table: u64,
    pub(crate) avail: u64,
    pub(crate) used: u64,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RingError {
    #[error("queue size {size} is not a power of two")]
    InvalidSize { size: u16 },
    #[error("the {part} ring is not inside one memory region")]
    NotMapped { part: &'static str },
    #[error("the {part} ring is misaligned")]
    Misaligned { part: &'static str },
    #[error("avail.idx {avail_index} is too far ahead of {next_avail}")]
    AvailIndexOutOfRange { avail_index: u16, next_avail: u16 },
    #[error("head descriptor {head} is outside a queue of {size}")]
    HeadOutOfRange { head: u16, size: u16 },
    #[error(transparent)]
    Access(#[from] GuestAccessError),
}

/// The ring parts, translated and checked against one memory table.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RingParts {
    pub(crate) size: u16,
    pub(crate) descriptor_table: GuestRange,
    pub(crate) avail: GuestRange,
    pub(crate) used: GuestRange,
}

impl RingParts {
    pub(crate) fn resolve(
        memory: &GuestMemory,
        size: u16,
        addresses: RingAddresses,
    ) -> Result<Self, RingError> {
        if !size.is_power_of_two() {
            return Err(RingError::InvalidSize { size });
        }
        let count = u64::from(size);
        let locate = |part: &'static str, address: u64, len: u64, alignment: usize| {
            let range = memory
                .range_at_user(address, len)
                .ok_or(RingError::NotMapped { part })?;
            if memory.is_aligned(range, alignment) {
                Ok(range)
            } else {
                Err(RingError::Misaligned { part })
            }
        };
        Ok(Self {
            size,
            descriptor_table: locate(
                "descriptor",
                addresses.descriptor_table,
                count * DESCRIPTOR_SIZE,
                DESCRIPTOR_ALIGNMENT,
            )?,
            avail: locate(
                "available",
                addresses.avail,
                AVAIL_ENTRIES as u64 + count * 2,
                AVAIL_ALIGNMENT,
            )?,
            used: locate(
                "used",
                addresses.used,
                USED_ENTRIES as u64 + count * USED_ENTRY_SIZE as u64,
                USED_ALIGNMENT,
            )?,
        })
    }
}

/// The driver's side of the queue, as seen by the one thread that takes chains from it.
pub(crate) struct AvailRing {
    memory: Arc<GuestMemory>,
    parts: RingParts,
    next_avail: u16,
    known_avail: u16,
}

impl AvailRing {
    pub(crate) fn new(memory: Arc<GuestMemory>, parts: RingParts, next_avail: u16) -> Self {
        Self {
            memory,
            parts,
            next_avail,
            known_avail: next_avail,
        }
    }

    pub(crate) fn next_avail(&self) -> u16 {
        self.next_avail
    }

    /// The next head descriptor, or `None` when the ring is empty. An error means the guest broke
    /// the ring itself, and the queue has to stop.
    pub(crate) fn pop(&mut self) -> Result<Option<u16>, RingError> {
        if self.known_avail == self.next_avail {
            let avail_index = self.memory.read_u16(self.parts.avail, AVAIL_INDEX)?;
            if avail_index.wrapping_sub(self.next_avail) > self.parts.size {
                return Err(RingError::AvailIndexOutOfRange {
                    avail_index,
                    next_avail: self.next_avail,
                });
            }
            fence(Ordering::Acquire);
            self.known_avail = avail_index;
            if avail_index == self.next_avail {
                return Ok(None);
            }
        }
        let slot = usize::from(self.next_avail & (self.parts.size - 1));
        let head = self
            .memory
            .read_u16(self.parts.avail, AVAIL_ENTRIES + slot * 2)?;
        if head >= self.parts.size {
            return Err(RingError::HeadOutOfRange {
                head,
                size: self.parts.size,
            });
        }
        self.next_avail = self.next_avail.wrapping_add(1);
        Ok(Some(head))
    }
}

/// The device's side of the queue. The caller serializes pushes.
pub(crate) struct UsedRing {
    memory: Arc<GuestMemory>,
    parts: RingParts,
    next_used: u16,
}

impl UsedRing {
    /// Continues from used.idx, which the spec leaves in guest memory across a restart. It is
    /// read only here: from now on the guest has no say in it.
    pub(crate) fn new(memory: Arc<GuestMemory>, parts: RingParts) -> Result<Self, RingError> {
        let next_used = memory.read_u16(parts.used, USED_INDEX)?;
        Ok(Self {
            memory,
            parts,
            next_used,
        })
    }

    /// Publishes a finished chain, and returns whether the driver wants an interrupt for it.
    pub(crate) fn push(&mut self, head: u16, len: u32) -> Result<bool, RingError> {
        let slot = usize::from(self.next_used & (self.parts.size - 1));
        let entry = USED_ENTRIES + slot * USED_ENTRY_SIZE;
        self.memory
            .write_u32(self.parts.used, entry, u32::from(head))?;
        self.memory.write_u32(self.parts.used, entry + 4, len)?;
        fence(Ordering::Release);
        self.next_used = self.next_used.wrapping_add(1);
        self.memory
            .write_u16(self.parts.used, USED_INDEX, self.next_used)?;
        // The driver re-enables interrupts and then rechecks used.idx. This pairs with that, so
        // one of the two sides always sees the other's update.
        fence(Ordering::SeqCst);
        let flags = self.memory.read_u16(self.parts.avail, AVAIL_FLAGS)?;
        Ok(flags & AVAIL_F_NO_INTERRUPT == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::virtio::test_ring::TestRing;

    const QUEUE_SIZE: u16 = 8;

    #[test]
    fn pops_heads_in_order_and_reports_an_empty_ring() {
        let ring = TestRing::new(QUEUE_SIZE);
        ring.make_available(&[3, 1]);
        let mut avail = ring.avail_ring(0);
        assert_eq!(avail.pop(), Ok(Some(3)));
        assert_eq!(avail.pop(), Ok(Some(1)));
        assert_eq!(avail.pop(), Ok(None));
        assert_eq!(avail.next_avail(), 2);
    }

    #[test]
    fn wraps_around_the_ring_and_the_index() {
        let ring = TestRing::new(QUEUE_SIZE);
        // The slot of index u16::MAX is the ring's last one.
        ring.set_avail_entry(usize::from(QUEUE_SIZE - 1), 5);
        ring.set_avail_entry(0, 6);
        ring.set_avail_index(1);
        let mut avail = ring.avail_ring(u16::MAX);
        assert_eq!(avail.pop(), Ok(Some(5)));
        assert_eq!(avail.pop(), Ok(Some(6)));
        assert_eq!(avail.pop(), Ok(None));
        assert_eq!(avail.next_avail(), 1);
    }

    #[test]
    fn accepts_a_full_ring_but_not_more() {
        let ring = TestRing::new(QUEUE_SIZE);
        ring.set_avail_index(QUEUE_SIZE);
        assert_eq!(ring.avail_ring(0).pop(), Ok(Some(0)));

        ring.set_avail_index(QUEUE_SIZE + 1);
        assert_eq!(
            ring.avail_ring(0).pop(),
            Err(RingError::AvailIndexOutOfRange {
                avail_index: QUEUE_SIZE + 1,
                next_avail: 0,
            })
        );
    }

    #[test]
    fn treats_an_index_behind_the_device_as_a_device_error() {
        let ring = TestRing::new(QUEUE_SIZE);
        ring.set_avail_index(1);
        assert!(matches!(
            ring.avail_ring(2).pop(),
            Err(RingError::AvailIndexOutOfRange { .. })
        ));
    }

    #[test]
    fn rejects_a_head_outside_the_queue() {
        let ring = TestRing::new(QUEUE_SIZE);
        ring.make_available(&[QUEUE_SIZE]);
        let mut avail = ring.avail_ring(0);
        assert_eq!(
            avail.pop(),
            Err(RingError::HeadOutOfRange {
                head: QUEUE_SIZE,
                size: QUEUE_SIZE,
            })
        );
        assert_eq!(avail.next_avail(), 0);
    }

    #[test]
    fn publishes_used_entries_and_asks_for_an_interrupt() {
        let ring = TestRing::new(QUEUE_SIZE);
        let mut used = ring.used_ring();
        assert_eq!(used.push(4, 100), Ok(true));
        assert_eq!(used.push(2, 7), Ok(true));
        assert_eq!(ring.used_index(), 2);
        assert_eq!(ring.used_entry(0), (4, 100));
        assert_eq!(ring.used_entry(1), (2, 7));
    }

    #[test]
    fn respects_no_interrupt() {
        let ring = TestRing::new(QUEUE_SIZE);
        ring.set_avail_flags(AVAIL_F_NO_INTERRUPT);
        assert_eq!(ring.used_ring().push(0, 0), Ok(false));
        assert_eq!(ring.used_index(), 1);
    }

    #[test]
    fn continues_from_the_used_index_in_guest_memory() {
        let ring = TestRing::new(QUEUE_SIZE);
        ring.set_used_index(9);
        ring.used_ring().push(1, 2).unwrap();
        assert_eq!(ring.used_index(), 10);
        assert_eq!(ring.used_entry(1), (1, 2));
    }

    #[test]
    fn rejects_rings_that_are_unmapped_misaligned_or_oddly_sized() {
        let ring = TestRing::new(QUEUE_SIZE);
        let good = ring.addresses();
        let memory = ring.memory();
        assert!(RingParts::resolve(memory, QUEUE_SIZE, good).is_ok());
        assert_eq!(
            RingParts::resolve(memory, 6, good).err(),
            Some(RingError::InvalidSize { size: 6 })
        );
        assert_eq!(
            RingParts::resolve(memory, 0, good).err(),
            Some(RingError::InvalidSize { size: 0 })
        );
        let unmapped = RingAddresses {
            used: 0x1000,
            ..good
        };
        assert_eq!(
            RingParts::resolve(memory, QUEUE_SIZE, unmapped).err(),
            Some(RingError::NotMapped { part: "used" })
        );
        let past_the_end = RingAddresses {
            descriptor_table: ring.user_end() - 16,
            ..good
        };
        assert_eq!(
            RingParts::resolve(memory, QUEUE_SIZE, past_the_end).err(),
            Some(RingError::NotMapped { part: "descriptor" })
        );
        let misaligned = RingAddresses {
            avail: good.avail + 1,
            ..good
        };
        assert_eq!(
            RingParts::resolve(memory, QUEUE_SIZE, misaligned).err(),
            Some(RingError::Misaligned { part: "available" })
        );
    }
}
