/// Bytes per BGRA pixel.
const PIXEL: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum PixelError {
    #[error("a rectangle's block says {found} bytes where {expected} were expected")]
    WrongSize { expected: usize, found: usize },
    #[error("a rectangle's block is not valid LZ4")]
    Corrupt(#[source] lz4_flex::block::DecompressError),
}

/// Compresses one rectangle's packed BGRA rows.
pub fn pack_rect(pixels: &[u8]) -> Vec<u8> {
    lz4_flex::compress_prepend_size(pixels)
}

/// Decompresses one rectangle of `width` × `height` pixels. The size the block claims is
/// checked before anything is allocated for it.
pub fn unpack_rect(block: &[u8], width: u32, height: u32) -> Result<Vec<u8>, PixelError> {
    let expected = width as usize * height as usize * PIXEL;
    let found = block
        .get(..4)
        .map(|prefix| {
            let mut word = [0; 4];
            word.copy_from_slice(prefix);
            u32::from_le_bytes(word) as usize
        })
        .unwrap_or(0);
    if found != expected {
        return Err(PixelError::WrongSize { expected, found });
    }
    let pixels = lz4_flex::decompress_size_prepended(block).map_err(PixelError::Corrupt)?;
    if pixels.len() != expected {
        return Err(PixelError::WrongSize {
            expected,
            found: pixels.len(),
        });
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_rectangle() {
        let pixels: Vec<u8> = (0..16 * 8 * 4).map(|index| (index % 251) as u8).collect();
        let block = pack_rect(&pixels);
        assert_eq!(unpack_rect(&block, 16, 8).unwrap(), pixels);
    }

    #[test]
    fn refuses_a_block_that_claims_another_size() {
        let block = pack_rect(&[0; 16 * 4]);
        assert!(matches!(
            unpack_rect(&block, 1000, 1000),
            Err(PixelError::WrongSize { .. })
        ));
    }

    #[test]
    fn refuses_a_truncated_block() {
        let pixels: Vec<u8> = (0..64 * 64 * 4)
            .map(|index| (index * 7 % 256) as u8)
            .collect();
        let block = pack_rect(&pixels);
        assert!(unpack_rect(&block[..block.len() / 2], 64, 64).is_err());
    }
}
