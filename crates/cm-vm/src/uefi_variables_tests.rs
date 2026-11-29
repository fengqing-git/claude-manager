use proptest::prelude::*;

use super::*;

/// OVMF's sizes: the store fills the first 256 KiB of the volume, after the volume header.
const VOLUME_LENGTH: usize = 0x84000;
const HEADER_LENGTH: usize = 0x48;
const STORE_SIZE: usize = 0x3ffb8;
const STORE_START: usize = HEADER_LENGTH;
const FIRST_VARIABLE: usize = STORE_START + STORE_HEADER_LENGTH;

const ADDED: u8 = 0x3f;
const DELETED: u8 = 0x3c;

/// `(state, name size, data size)` for each variable, written one after another.
fn volume(guid: [u8; 16], layout: &VariableLayout, variables: &[(u8, u32, u32)]) -> Vec<u8> {
    let mut bytes = vec![0xff; VOLUME_LENGTH];
    bytes[..HEADER_LENGTH].fill(0);
    put(
        &mut bytes,
        FV_LENGTH_AT,
        &(VOLUME_LENGTH as u64).to_le_bytes(),
    );
    put(&mut bytes, FV_SIGNATURE_AT, FV_SIGNATURE);
    put(
        &mut bytes,
        FV_HEADER_LENGTH_AT,
        &(HEADER_LENGTH as u16).to_le_bytes(),
    );
    put(&mut bytes, STORE_START, &guid);
    put(
        &mut bytes,
        STORE_START + STORE_SIZE_AT,
        &(STORE_SIZE as u32).to_le_bytes(),
    );
    put(
        &mut bytes,
        STORE_START + STORE_FORMAT_AT,
        &[STORE_FORMATTED, STORE_HEALTHY],
    );
    put(&mut bytes, STORE_START + STORE_STATE_AT + 1, &[0; 6]);
    let mut position = FIRST_VARIABLE;
    for &(state, name_size, data_size) in variables {
        let header = &mut bytes[position..position + layout.header_length];
        header.fill(0);
        header[..4].copy_from_slice(&[0xaa, 0x55, state, 0]);
        header[4..8].copy_from_slice(&7u32.to_le_bytes());
        put(header, layout.name_size_at, &name_size.to_le_bytes());
        put(header, layout.data_size_at, &data_size.to_le_bytes());
        let body = position + layout.header_length;
        let end = body + name_size as usize + data_size as usize;
        bytes[body..end].fill(0x41);
        position = end.next_multiple_of(4);
    }
    bytes
}

fn authenticated(variables: &[(u8, u32, u32)]) -> Vec<u8> {
    volume(AUTHENTICATED_STORE, &AUTHENTICATED_VARIABLE, variables)
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

#[test]
fn counts_every_variable_including_deleted_ones() {
    // 60 + 18 + 62 = 140; 60 + 18 + 5 = 83 → 84; 60 + 10 + 3 = 73 → 76.
    let bytes = authenticated(&[(ADDED, 18, 62), (DELETED, 18, 5), (ADDED, 10, 3)]);
    let used = 28 + 140 + 84 + 76;
    assert_eq!(
        variable_store_free(&bytes),
        Some((STORE_SIZE - used) as u64)
    );
    assert_eq!(variable_store_free(&bytes), Some(261_744));
}

#[test]
fn reads_stores_with_the_plain_variable_header() {
    // 32 + 8 + 4 = 44; 32 + 6 + 1 = 39 → 40.
    let bytes = volume(
        PLAIN_STORE,
        &PLAIN_VARIABLE,
        &[(ADDED, 8, 4), (DELETED, 6, 1)],
    );
    assert_eq!(variable_store_free(&bytes), Some(261_960));
}

#[test]
fn an_empty_store_is_free_after_its_header() {
    assert_eq!(variable_store_free(&authenticated(&[])), Some(262_044));
}

#[test]
fn a_full_store_has_nothing_free() {
    let last = (STORE_SIZE - STORE_HEADER_LENGTH - 60) as u32;
    let bytes = authenticated(&[(ADDED, 0, last)]);
    assert_eq!(variable_store_free(&bytes), Some(0));
}

#[test]
fn a_truncated_file_is_unknown() {
    let bytes = authenticated(&[(ADDED, 18, 62), (ADDED, 10, 3)]);
    let cuts = [
        0,
        FV_SIGNATURE_AT + 2,
        FV_HEADER_LENGTH_AT + 1,
        HEADER_LENGTH,
        STORE_START + 10,
        FIRST_VARIABLE + 20,
        FIRST_VARIABLE + 100,
        STORE_START + STORE_SIZE - 1,
        VOLUME_LENGTH - 1,
    ];
    for cut in cuts {
        assert_eq!(variable_store_free(&bytes[..cut]), None, "cut at {cut:#x}");
    }
}

#[test]
fn a_file_longer_than_its_volume_is_read_up_to_the_volume() {
    let mut bytes = authenticated(&[]);
    bytes.extend_from_slice(&[0; 4096]);
    assert_eq!(variable_store_free(&bytes), Some(262_044));
}

#[test]
fn rejects_a_volume_without_its_signature() {
    let mut bytes = authenticated(&[]);
    bytes[FV_SIGNATURE_AT] = b'X';
    assert_eq!(variable_store_free(&bytes), None);
}

#[test]
fn rejects_a_volume_header_length_out_of_range() {
    for header_length in [0u16, 0x47, u16::MAX] {
        let mut bytes = authenticated(&[]);
        put(
            &mut bytes,
            FV_HEADER_LENGTH_AT,
            &header_length.to_le_bytes(),
        );
        assert_eq!(variable_store_free(&bytes), None, "{header_length:#x}");
    }
    let mut short = authenticated(&[]);
    put(&mut short, FV_LENGTH_AT, &0x40u64.to_le_bytes());
    assert_eq!(variable_store_free(&short), None);
}

#[test]
fn rejects_a_volume_longer_than_the_file() {
    for length in [VOLUME_LENGTH as u64 + 1, u64::MAX] {
        let mut bytes = authenticated(&[]);
        put(&mut bytes, FV_LENGTH_AT, &length.to_le_bytes());
        assert_eq!(variable_store_free(&bytes), None, "{length:#x}");
    }
}

#[test]
fn rejects_a_store_that_does_not_fit() {
    let too_large = (VOLUME_LENGTH - HEADER_LENGTH + 1) as u32;
    for size in [0, STORE_HEADER_LENGTH as u32 - 1, too_large, u32::MAX] {
        let mut bytes = authenticated(&[]);
        put(&mut bytes, STORE_START + STORE_SIZE_AT, &size.to_le_bytes());
        assert_eq!(variable_store_free(&bytes), None, "{size:#x}");
    }
}

#[test]
fn rejects_an_unknown_or_unhealthy_store() {
    let mut unknown = authenticated(&[]);
    unknown[STORE_START] ^= 1;
    assert_eq!(variable_store_free(&unknown), None);
    for at in [STORE_FORMAT_AT, STORE_STATE_AT] {
        let mut bytes = authenticated(&[]);
        bytes[STORE_START + at] = 0xff;
        assert_eq!(variable_store_free(&bytes), None);
    }
}

#[test]
fn rejects_sizes_near_the_end_of_u32() {
    let layout = &AUTHENTICATED_VARIABLE;
    for (name_size, data_size) in [(u32::MAX, 0), (0, u32::MAX), (u32::MAX, u32::MAX)] {
        let mut bytes = authenticated(&[(ADDED, 0, 0)]);
        put(
            &mut bytes,
            FIRST_VARIABLE + layout.name_size_at,
            &name_size.to_le_bytes(),
        );
        put(
            &mut bytes,
            FIRST_VARIABLE + layout.data_size_at,
            &data_size.to_le_bytes(),
        );
        assert_eq!(
            variable_store_free(&bytes),
            None,
            "{name_size} + {data_size}"
        );
    }
}

#[test]
fn rejects_a_variable_that_crosses_the_end_of_the_store() {
    let data_past_end = (STORE_SIZE - STORE_HEADER_LENGTH - 60 + 1) as u32;
    let mut bytes = authenticated(&[(ADDED, 0, 0)]);
    put(
        &mut bytes,
        FIRST_VARIABLE + AUTHENTICATED_VARIABLE.data_size_at,
        &data_past_end.to_le_bytes(),
    );
    assert_eq!(variable_store_free(&bytes), None);

    // A variable header that starts 8 bytes before the end of the store.
    let near_end = STORE_START + STORE_SIZE - 8;
    let filler = (near_end - FIRST_VARIABLE - 60) as u32;
    let mut header_past_end = authenticated(&[(ADDED, 0, filler)]);
    assert_eq!(variable_store_free(&header_past_end), Some(8));
    put(&mut header_past_end, near_end, &[0xaa, 0x55]);
    assert_eq!(variable_store_free(&header_past_end), None);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn never_panics_on_arbitrary_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = variable_store_free(&bytes);
    }

    #[test]
    fn never_panics_on_a_damaged_store(
        edits in proptest::collection::vec((0usize..1024, any::<u8>()), 0..24),
        cut in any::<prop::sample::Index>(),
    ) {
        let mut bytes = authenticated(&[(ADDED, 18, 62), (DELETED, 18, 5), (ADDED, 10, 3)]);
        for (at, value) in edits {
            bytes[at] = value;
        }
        let length = cut.index(bytes.len() + 1);
        let _ = variable_store_free(&bytes[..length]);
        let _ = variable_store_free(&bytes);
    }
}
