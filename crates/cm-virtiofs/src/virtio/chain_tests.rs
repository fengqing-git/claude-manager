use super::*;
use crate::virtio::test_ring::{DATA, GUEST_BASE, INDIRECT, MEMORY_SIZE, NEXT, TestRing, WRITE};

const QUEUE_SIZE: u16 = 8;
const TABLE: u64 = DATA + 0x10_0000;

fn ring() -> TestRing {
    TestRing::new(QUEUE_SIZE)
}

#[test]
fn splits_a_chain_into_readable_and_writable_parts() {
    let ring = ring();
    ring.set_descriptor(2, DATA, 40, NEXT, 5);
    ring.set_descriptor(5, DATA + 100, 8, NEXT, 1);
    ring.set_descriptor(1, DATA + 200, 16, WRITE | NEXT, 7);
    ring.set_descriptor(7, DATA + 300, 32, WRITE, 0);
    let chain = ring.parse(2, true).unwrap();
    assert_eq!(chain.head, 2);
    assert_eq!(chain.readable.total_len(), 48);
    assert_eq!(chain.writable.total_len(), 48);
}

#[test]
fn ignores_next_when_the_flag_is_not_set() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 8, 0, 99);
    assert_eq!(ring.parse(0, true).unwrap().readable.total_len(), 8);
}

#[test]
fn follows_an_indirect_table_after_direct_descriptors() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 4, NEXT, 1);
    ring.set_descriptor(1, TABLE, 3 * 16, INDIRECT, 0);
    ring.write_descriptor_at(TABLE, 0, DATA + 16, 8, NEXT, 2);
    ring.write_descriptor_at(TABLE, 2, DATA + 32, 16, WRITE | NEXT, 1);
    ring.write_descriptor_at(TABLE, 1, DATA + 64, 32, WRITE, 0);
    let chain = ring.parse(0, true).unwrap();
    assert_eq!(chain.readable.total_len(), 12);
    assert_eq!(chain.writable.total_len(), 48);
}

#[test]
fn counts_the_write_flag_on_an_indirect_descriptor_as_meaningless() {
    let ring = ring();
    ring.set_descriptor(0, TABLE, 16, INDIRECT | WRITE, 0);
    ring.write_descriptor_at(TABLE, 0, DATA, 8, 0, 0);
    assert_eq!(ring.parse(0, true).unwrap().readable.total_len(), 8);
}

#[test]
fn rejects_a_next_loop() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 8, NEXT, 1);
    ring.set_descriptor(1, DATA, 8, NEXT, 0);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::TooManyDescriptors { limit: 8 }
    );
}

#[test]
fn rejects_a_descriptor_pointing_at_itself() {
    let ring = ring();
    ring.set_descriptor(3, DATA, 0, NEXT, 3);
    assert_eq!(
        ring.parse(3, true).unwrap_err(),
        ChainError::TooManyDescriptors { limit: 8 }
    );
}

#[test]
fn rejects_a_loop_inside_an_indirect_table() {
    let ring = ring();
    ring.set_descriptor(0, TABLE, 2 * 16, INDIRECT, 0);
    ring.write_descriptor_at(TABLE, 0, DATA, 8, NEXT, 1);
    ring.write_descriptor_at(TABLE, 1, DATA, 8, NEXT, 0);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::TooManyDescriptors { limit: 8 }
    );
}

#[test]
fn counts_indirect_entries_and_the_direct_ones_together() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 8, NEXT, 1);
    ring.set_descriptor(1, TABLE, 8 * 16, INDIRECT, 0);
    for index in 0..8u16 {
        ring.write_descriptor_at(TABLE, index, DATA, 8, NEXT, index + 1);
    }
    ring.write_descriptor_at(TABLE, 7, DATA, 8, 0, 0);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::TooManyDescriptors { limit: 8 }
    );
}

#[test]
fn rejects_a_next_index_outside_the_table() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 8, NEXT, QUEUE_SIZE);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::IndexOutOfRange {
            index: 8,
            table_len: 8,
        }
    );

    ring.set_descriptor(0, TABLE, 16, INDIRECT, 0);
    ring.write_descriptor_at(TABLE, 0, DATA, 8, NEXT, 1);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::IndexOutOfRange {
            index: 1,
            table_len: 1,
        }
    );
}

#[test]
fn rejects_buffers_outside_guest_memory() {
    let ring = ring();
    let cases = [
        (0, 8),
        (GUEST_BASE - 1, 8),
        (GUEST_BASE + MEMORY_SIZE as u64, 8),
        (GUEST_BASE + MEMORY_SIZE as u64 - 4, 8),
        (u64::MAX - 3, 8),
    ];
    for (address, len) in cases {
        ring.set_descriptor(0, address, len, 0, 0);
        assert_eq!(
            ring.parse(0, true).unwrap_err(),
            ChainError::BufferNotMapped { len },
            "address {address:#x}"
        );
    }
}

#[test]
fn rejects_chains_above_the_size_limit() {
    let ring = ring();
    ring.set_descriptor(0, DATA, u32::MAX, 0, 0);
    assert_eq!(ring.parse(0, true).unwrap_err(), ChainError::TooLong);

    let half = (MAX_CHAIN_BYTES / 2) as u32;
    ring.set_descriptor(0, DATA, half, NEXT, 1);
    ring.set_descriptor(1, DATA, half, WRITE | NEXT, 2);
    ring.set_descriptor(2, DATA, 1, WRITE, 0);
    assert_eq!(ring.parse(0, true).unwrap_err(), ChainError::TooLong);

    ring.set_descriptor(1, DATA, half, WRITE, 0);
    assert!(ring.parse(0, true).is_ok());
}

#[test]
fn rejects_readable_after_writable() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 8, WRITE | NEXT, 1);
    ring.set_descriptor(1, DATA, 8, 0, 0);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::ReadableAfterWritable
    );

    ring.set_descriptor(0, DATA, 0, WRITE | NEXT, 1);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::ReadableAfterWritable
    );
}

#[test]
fn rejects_invalid_indirect_descriptors() {
    let ring = ring();
    ring.set_descriptor(0, TABLE, 16, INDIRECT | NEXT, 1);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::IndirectWithNext
    );

    for len in [0, 15, 17, 9 * 16, u32::MAX] {
        ring.set_descriptor(0, TABLE, len, INDIRECT, 0);
        assert_eq!(
            ring.parse(0, true).unwrap_err(),
            ChainError::InvalidIndirectLength { len }
        );
    }

    ring.set_descriptor(0, 0x1000, 16, INDIRECT, 0);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::IndirectTableNotMapped
    );

    let last_entry = GUEST_BASE + MEMORY_SIZE as u64 - 16;
    ring.set_descriptor(0, last_entry, 2 * 16, INDIRECT, 0);
    assert_eq!(
        ring.parse(0, true).unwrap_err(),
        ChainError::IndirectTableNotMapped
    );

    ring.set_descriptor(0, TABLE, 16, INDIRECT, 0);
    ring.write_descriptor_at(TABLE, 0, TABLE, 16, INDIRECT, 0);
    assert_eq!(ring.parse(0, true).unwrap_err(), ChainError::NestedIndirect);
}

#[test]
fn rejects_indirect_when_not_negotiated() {
    let ring = ring();
    ring.set_descriptor(0, TABLE, 16, INDIRECT, 0);
    assert_eq!(
        ring.parse(0, false).unwrap_err(),
        ChainError::IndirectNotNegotiated
    );
}

#[test]
fn reads_an_unaligned_indirect_table() {
    let ring = ring();
    ring.set_descriptor(0, TABLE + 3, 16, INDIRECT, 0);
    ring.write_descriptor_at(TABLE + 3, 0, DATA, 8, 0, 0);
    assert_eq!(ring.parse(0, true).unwrap().readable.total_len(), 8);
}

#[test]
fn a_slice_spans_segments_from_any_offset() {
    let ring = ring();
    ring.set_descriptor(0, DATA, 4, NEXT, 1);
    ring.set_descriptor(1, DATA + 100, 0, NEXT, 2);
    ring.set_descriptor(2, DATA + 200, 6, 0, 0);
    let readable = ring.parse(0, true).unwrap().readable;
    let lens = |offset, len| -> Vec<usize> {
        readable
            .slice(offset, len)
            .iter()
            .map(|range| range.len())
            .collect()
    };
    assert_eq!(lens(0, 10), [4, 6]);
    assert_eq!(lens(2, 4), [2, 2]);
    assert_eq!(lens(4, 100), [6]);
    assert_eq!(lens(9, 100), [1]);
    assert!(lens(10, 100).is_empty());
    assert!(lens(0, 0).is_empty());
}
