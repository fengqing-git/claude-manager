//! The size of a PNG image, from its header: the store shows icons at 1024 × 1024.

/// The width and height an icon must have.
pub const ICON_SIZE: u32 = 1024;
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// Width and height, when `bytes` start like a PNG file: the signature, then the `IHDR` chunk.
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let rest = bytes.strip_prefix(&SIGNATURE)?;
    let header = rest.get(..16)?;
    if header[0..4] != 13_u32.to_be_bytes() || &header[4..8] != b"IHDR" {
        return None;
    }
    let number = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    Some((number(8), number(12)))
}

#[cfg(test)]
pub(crate) fn header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = SIGNATURE.to_vec();
    bytes.extend_from_slice(&13_u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_size() {
        assert_eq!(size(&header(1024, 1024)), Some((1024, 1024)));
        assert_eq!(size(&header(512, 300)), Some((512, 300)));
        assert_eq!(size(b"GIF89a"), None);
        assert_eq!(size(&header(1, 1)[..20]), None);
        let mut other = header(1, 1);
        other[12..16].copy_from_slice(b"IDAT");
        assert_eq!(size(&other), None);
    }
}
