//! ReadDirectoryChangesW's variable-sized records, parsed before touching paths.
use std::io;

pub(super) fn decode(bytes: &[u8]) -> io::Result<Vec<(String, u32)>> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "invalid directory notification");
    let mut offset = 0usize;
    let mut result = Vec::new();
    loop {
        let record = bytes
            .get(offset..)
            .filter(|x| x.len() >= 12)
            .ok_or_else(bad)?;
        let number = |at| u32::from_le_bytes(record[at..at + 4].try_into().unwrap_or([0; 4]));
        let next = number(0) as usize;
        let action = number(4);
        let size = number(8) as usize;
        if size == 0 || !size.is_multiple_of(2) || !(1..=5).contains(&action) {
            return Err(bad());
        }
        let name = record
            .get(12..12usize.checked_add(size).ok_or_else(bad)?)
            .ok_or_else(bad)?;
        let name = String::from_utf16(
            &name
                .as_chunks::<2>()
                .0
                .iter()
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| bad())?;
        if name.starts_with(['/', '\\'])
            || name.contains(['\0', ':'])
            || name
                .split(['/', '\\'])
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(bad());
        }
        result.push((name, action));
        if next == 0 {
            return Ok(result);
        }
        if !next.is_multiple_of(4) || next < 12 + size || next >= record.len() {
            return Err(bad());
        }
        offset = offset.checked_add(next).ok_or_else(bad)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(name: &[u16], action: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&action.to_le_bytes());
        bytes.extend_from_slice(&((name.len() * 2) as u32).to_le_bytes());
        bytes.extend(name.iter().flat_map(|x| x.to_le_bytes()));
        bytes
    }
    #[test]
    fn decodes_unicode_relative_metadata_and_rejects_truncation() {
        let bytes = record(&"專案\\.git\\config".encode_utf16().collect::<Vec<_>>(), 3);
        assert_eq!(
            decode(&bytes).unwrap(),
            vec![("專案\\.git\\config".into(), 3)]
        );
        for size in 0..bytes.len() {
            assert!(decode(&bytes[..size]).is_err());
        }
    }
    #[test]
    fn rejects_escaping_paths_bad_offsets_and_invalid_surrogates() {
        for name in ["..\\x", "C:\\x", "\\x", "a\\..\\b", "a\0b", "a\\\\b"] {
            assert!(decode(&record(&name.encode_utf16().collect::<Vec<_>>(), 1)).is_err());
        }
        assert!(decode(&record(&[0xd800], 1)).is_err());
        let mut bytes = record(&[b'x' as u16], 1);
        bytes[..4].copy_from_slice(&4u32.to_le_bytes());
        assert!(decode(&bytes).is_err());
    }
}
