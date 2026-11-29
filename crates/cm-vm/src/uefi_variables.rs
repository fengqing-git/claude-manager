//! Free space in an OVMF variable store (`uefi-vars.fd`).
//!
//! The firmware appends every variable write and frees nothing until the store runs low;
//! then it rewrites the whole store before Linux starts, which takes minutes under WHPX.

const FV_LENGTH_AT: usize = 0x20;
const FV_SIGNATURE_AT: usize = 0x28;
const FV_HEADER_LENGTH_AT: usize = 0x30;
const FV_SIGNATURE: &[u8] = b"_FVH";
const MIN_FV_HEADER_LENGTH: usize = 0x48;

const STORE_SIZE_AT: usize = 16;
const STORE_FORMAT_AT: usize = 20;
const STORE_STATE_AT: usize = 21;
const STORE_HEADER_LENGTH: usize = 28;
const STORE_FORMATTED: u8 = 0x5A;
const STORE_HEALTHY: u8 = 0xFE;

const VARIABLE_START_ID: u16 = 0x55AA;
const VARIABLE_ALIGNMENT: usize = 4;

/// aaf32c78-947b-439a-a180-2e144ec37792 as stored (EFI_GUID byte order).
const AUTHENTICATED_STORE: [u8; 16] = [
    0x78, 0x2c, 0xf3, 0xaa, 0x7b, 0x94, 0x9a, 0x43, 0xa1, 0x80, 0x2e, 0x14, 0x4e, 0xc3, 0x77, 0x92,
];
/// ddcf3616-3275-4164-98b6-fe85707ffe7d as stored (EFI_GUID byte order).
const PLAIN_STORE: [u8; 16] = [
    0x16, 0x36, 0xcf, 0xdd, 0x75, 0x32, 0x64, 0x41, 0x98, 0xb6, 0xfe, 0x85, 0x70, 0x7f, 0xfe, 0x7d,
];

struct VariableLayout {
    header_length: usize,
    name_size_at: usize,
    data_size_at: usize,
}

const AUTHENTICATED_VARIABLE: VariableLayout = VariableLayout {
    header_length: 60,
    name_size_at: 36,
    data_size_at: 40,
};
const PLAIN_VARIABLE: VariableLayout = VariableLayout {
    header_length: 32,
    name_size_at: 8,
    data_size_at: 12,
};

/// Bytes left at the end of the variable store, or `None` when the file is not a store
/// this understands. Deleted variables still count as used: only a reclaim frees them.
pub fn variable_store_free(bytes: &[u8]) -> Option<u64> {
    if bytes.get(FV_SIGNATURE_AT..FV_SIGNATURE_AT + FV_SIGNATURE.len())? != FV_SIGNATURE {
        return None;
    }
    let volume_length = usize::try_from(read_u64(bytes, FV_LENGTH_AT)?).ok()?;
    let header_length = usize::from(read_u16(bytes, FV_HEADER_LENGTH_AT)?);
    if header_length < MIN_FV_HEADER_LENGTH {
        return None;
    }
    let volume = bytes.get(..volume_length)?;
    let store_header =
        volume.get(header_length..header_length.checked_add(STORE_HEADER_LENGTH)?)?;
    let layout = match store_header.get(..16)? {
        guid if guid == AUTHENTICATED_STORE => &AUTHENTICATED_VARIABLE,
        guid if guid == PLAIN_STORE => &PLAIN_VARIABLE,
        _ => return None,
    };
    let is_healthy = store_header.get(STORE_FORMAT_AT) == Some(&STORE_FORMATTED)
        && store_header.get(STORE_STATE_AT) == Some(&STORE_HEALTHY);
    if !is_healthy {
        return None;
    }
    let store_size = usize::try_from(read_u32(store_header, STORE_SIZE_AT)?).ok()?;
    if store_size < STORE_HEADER_LENGTH {
        return None;
    }
    let store = volume.get(header_length..header_length.checked_add(store_size)?)?;
    let used = used_length(store, layout)?;
    u64::try_from(store.len().saturating_sub(used)).ok()
}

/// Where the free area starts, counted from the start of the store.
fn used_length(store: &[u8], layout: &VariableLayout) -> Option<usize> {
    let mut position = STORE_HEADER_LENGTH;
    while read_u16(store, position) == Some(VARIABLE_START_ID) {
        let header = store.get(position..position.checked_add(layout.header_length)?)?;
        let name_size = usize::try_from(read_u32(header, layout.name_size_at)?).ok()?;
        let data_size = usize::try_from(read_u32(header, layout.data_size_at)?).ok()?;
        let end = position
            .checked_add(layout.header_length)?
            .checked_add(name_size)?
            .checked_add(data_size)?;
        if end > store.len() {
            return None;
        }
        position = end.checked_next_multiple_of(VARIABLE_ALIGNMENT)?;
    }
    Some(position)
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(read_array(bytes, at)?))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(read_array(bytes, at)?))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(read_array(bytes, at)?))
}

fn read_array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

#[cfg(test)]
#[path = "uefi_variables_tests.rs"]
mod tests;
