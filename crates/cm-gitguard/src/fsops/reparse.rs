//! Bounded storage of supported Windows reparse records, including dangling links.
use std::io;

const MAGIC: &[u8] = b"CM-REPARSE\0\x01";
pub(super) const SYMLINK: u32 = 0xa000000c;
pub(super) const JUNCTION: u32 = 0xa0000003;
pub(super) const LIMIT: usize = 16 * 1024;

pub(super) struct Target<'a> {
    pub(super) raw: &'a [u8],
    pub(super) path: String,
    pub(super) directory: bool,
    pub(super) tag: u32,
}
fn bad() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid or unsupported reparse record",
    )
}
fn word(bytes: &[u8], offset: usize) -> io::Result<usize> {
    let bytes: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or_else(bad)?
        .try_into()
        .map_err(|_| bad())?;
    Ok(u16::from_le_bytes(bytes) as usize)
}
fn text(bytes: &[u8], offset: usize, length: usize) -> io::Result<String> {
    if !offset.is_multiple_of(2) || !length.is_multiple_of(2) {
        return Err(bad());
    }
    let bytes = bytes
        .get(offset..offset.checked_add(length).ok_or_else(bad)?)
        .ok_or_else(bad)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    if units.contains(&0) {
        return Err(bad());
    }
    String::from_utf16(&units).map_err(|_| bad())
}
pub(super) fn parse(raw: &[u8], directory: bool) -> io::Result<Target<'_>> {
    if raw.len() < 16 || raw.len() > LIMIT || word(raw, 4)? + 8 != raw.len() || word(raw, 6)? != 0 {
        return Err(bad());
    }
    let tag = u32::from_le_bytes(raw[0..4].try_into().map_err(|_| bad())?);
    let (base, relative) = match tag {
        JUNCTION if directory => (16, false),
        SYMLINK if raw.len() >= 20 => {
            let flags = u32::from_le_bytes(raw[16..20].try_into().map_err(|_| bad())?);
            if flags > 1 {
                return Err(bad());
            }
            (20, flags == 1)
        }
        _ => return Err(bad()),
    };
    let data = &raw[base..];
    let mut path = text(data, word(raw, 8)?, word(raw, 10)?)?;
    text(data, word(raw, 12)?, word(raw, 14)?)?;
    if path.is_empty() {
        return Err(bad());
    }
    if !relative {
        if let Some(local) = path.strip_prefix("\\??\\") {
            path = if let Some(unc) = local.strip_prefix("UNC\\") {
                format!("\\\\{unc}")
            } else {
                local.to_owned()
            };
        }
        let bytes = path.as_bytes();
        if !path.starts_with("\\\\")
            && (bytes.len() < 3
                || !bytes[0].is_ascii_alphabetic()
                || bytes[1] != b':'
                || !matches!(bytes[2], b'\\' | b'/'))
        {
            return Err(bad());
        }
    } else if path.starts_with(['\\', '/']) || path.contains(':') {
        return Err(bad());
    }
    Ok(Target {
        raw,
        path,
        directory,
        tag,
    })
}
pub(super) fn encode(raw: &[u8], directory: bool) -> io::Result<Vec<u8>> {
    parse(raw, directory)?;
    let mut bytes = MAGIC.to_vec();
    bytes.push(u8::from(directory));
    bytes.extend_from_slice(raw);
    Ok(bytes)
}
pub(super) fn decode(bytes: &[u8]) -> io::Result<Target<'_>> {
    let suffix = bytes.strip_prefix(MAGIC).ok_or_else(bad)?;
    let (&directory, raw) = suffix.split_first().ok_or_else(bad)?;
    if directory > 1 {
        return Err(bad());
    }
    parse(raw, directory == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(tag: u32, name: &str) -> Vec<u8> {
        let base = if tag == SYMLINK { 20 } else { 16 };
        let path: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut bytes = vec![0u8; base];
        bytes[0..4].copy_from_slice(&tag.to_le_bytes());
        bytes[4..6].copy_from_slice(&((base + path.len() - 8) as u16).to_le_bytes());
        bytes[10..12].copy_from_slice(&(path.len() as u16).to_le_bytes());
        bytes[12..14].copy_from_slice(&(path.len() as u16).to_le_bytes());
        bytes.extend(path);
        bytes
    }
    #[test]
    fn round_trips_type_and_target_without_loss() {
        for tag in [SYMLINK, JUNCTION] {
            let raw = sample(tag, "\\??\\C:\\missing\\outside");
            let stored = encode(&raw, true).unwrap();
            let result = decode(&stored).unwrap();
            assert_eq!(result.path, "C:\\missing\\outside");
            assert_eq!(result.raw, raw);
            assert!(result.directory);
            assert_eq!(result.tag, tag);
        }
    }
    #[test]
    fn rejects_unbounded_unknown_network_and_invalid_unicode_records() {
        let raw = sample(SYMLINK, "\\??\\C:\\safe");
        for len in 0..raw.len() {
            assert!(parse(&raw[..len], false).is_err());
        }
        assert!(parse(&sample(7, "C:\\bad"), true).is_err());
        assert_eq!(
            parse(&sample(JUNCTION, "\\??\\UNC\\server\\share"), true)
                .unwrap()
                .path,
            "\\\\server\\share"
        );
        let mut invalid = raw.clone();
        invalid[20..22].copy_from_slice(&0xd800u16.to_le_bytes());
        assert!(parse(&invalid, false).is_err());
        let mut invalid = raw;
        invalid[8] = 255;
        assert!(parse(&invalid, false).is_err());
    }
    #[test]
    fn preserves_relative_symbolic_link_and_rejects_bad_flags() {
        let mut raw = sample(SYMLINK, "..\\outside");
        raw[16] = 1;
        assert_eq!(parse(&raw, false).unwrap().path, "..\\outside");
        raw[16] = 2;
        assert!(parse(&raw, false).is_err());
        assert!(decode(b"C:\\not-a-record").is_err());
    }
}
