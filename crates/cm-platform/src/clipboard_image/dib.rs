use super::{ClipboardImage, ClipboardImageError, ImageLimits, png};

const MASK_BYTES: usize = 12;

fn invalid() -> ClipboardImageError {
    ClipboardImageError::Invalid
}

pub(super) fn decode(
    data: &[u8],
    limits: ImageLimits,
) -> Result<ClipboardImage, ClipboardImageError> {
    let number = |offset| {
        data.get(offset..offset + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or_else(invalid)
    };
    let header = number(0)? as usize;
    if ![40, 108, 124].contains(&header) || data.len() < header {
        return Err(invalid());
    }
    let width = i32::from_le_bytes(number(4)?.to_le_bytes());
    let signed_height = i32::from_le_bytes(number(8)?.to_le_bytes());
    if width <= 0 || signed_height == i32::MIN {
        return Err(invalid());
    }
    let height = signed_height.unsigned_abs();
    png::dimensions(width as u32, height, limits)?;
    let planes = u16::from_le_bytes(data[12..14].try_into().map_err(|_| invalid())?);
    let bits = u16::from_le_bytes(data[14..16].try_into().map_err(|_| invalid())?);
    let compression = number(16)?;
    if planes != 1
        || ![24, 32].contains(&bits)
        || ![0, 3].contains(&compression)
        || number(32)? != 0
    {
        return Err(invalid());
    }
    let width = width as usize;
    let row = (width * usize::from(bits)).div_ceil(32) * 4;
    let height = height as usize;
    let mut offset = header;
    if compression == 3 {
        if bits != 32
            || number(40)? != 0x00ff0000
            || number(44)? != 0x0000ff00
            || number(48)? != 0x000000ff
        {
            return Err(invalid());
        }
        // Masks follow a 40-byte header. A larger header holds them itself, yet the blocks
        // Windows synthesizes keep a copy after it, which only their exact size reveals.
        if header == 40 || data.len() == header + MASK_BYTES + row * height {
            offset += MASK_BYTES;
        }
    }
    if header == 124 && (number(112)? != 0 || number(116)? != 0) {
        return Err(invalid());
    }
    if data.len() < offset + row * height {
        return Err(invalid());
    }
    let mut pixels = vec![0; width * height * 4];
    for y in 0..height {
        let source_y = if signed_height > 0 { height - 1 - y } else { y };
        for x in 0..width {
            let source = offset + source_y * row + x * usize::from(bits / 8);
            let target = (y * width + x) * 4;
            pixels[target..target + 4].copy_from_slice(&[
                data[source + 2],
                data[source + 1],
                data[source],
                255,
            ]);
        }
    }
    png::encode(
        &pixels,
        width as u32,
        height as u32,
        image::ExtendedColorType::Rgba8,
        limits,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_bottom_up_dib_without_opening_the_clipboard() {
        let mut data = vec![0; 44];
        data[0..4].copy_from_slice(&40_u32.to_le_bytes());
        data[4..8].copy_from_slice(&1_i32.to_le_bytes());
        data[8..12].copy_from_slice(&1_i32.to_le_bytes());
        data[12..14].copy_from_slice(&1_u16.to_le_bytes());
        data[14..16].copy_from_slice(&24_u16.to_le_bytes());
        data[40..43].copy_from_slice(&[0, 0, 255]);
        let png = decode(&data, ImageLimits::TERMINAL).unwrap();
        assert_eq!(
            image::load_from_memory(&png.into_png())
                .unwrap()
                .to_rgba8()
                .as_raw(),
            &[255, 0, 0, 255]
        );
        data[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(decode(&data, ImageLimits::TERMINAL).is_err());
        assert!(decode(&data[..20], ImageLimits::TERMINAL).is_err());
    }

    #[test]
    fn decodes_top_down_dibv5_and_rejects_embedded_profiles_and_foreign_masks() {
        let mut data = vec![0; 132];
        data[0..4].copy_from_slice(&124_u32.to_le_bytes());
        data[4..8].copy_from_slice(&2_i32.to_le_bytes());
        data[8..12].copy_from_slice(&(-1_i32).to_le_bytes());
        data[12..14].copy_from_slice(&1_u16.to_le_bytes());
        data[14..16].copy_from_slice(&32_u16.to_le_bytes());
        data[16..20].copy_from_slice(&3_u32.to_le_bytes());
        data[40..44].copy_from_slice(&0x00ff0000_u32.to_le_bytes());
        data[44..48].copy_from_slice(&0x0000ff00_u32.to_le_bytes());
        data[48..52].copy_from_slice(&0x000000ff_u32.to_le_bytes());
        data[124..132].copy_from_slice(&[0, 255, 0, 0, 255, 0, 0, 0]);
        let result = decode(&data, ImageLimits::TERMINAL).unwrap().into_png();
        assert_eq!(
            image::load_from_memory(&result)
                .unwrap()
                .to_rgba8()
                .as_raw(),
            &[0, 255, 0, 255, 0, 0, 255, 255]
        );
        assert!(decode(&data[..131], ImageLimits::TERMINAL).is_err());
        data[112..116].copy_from_slice(&124_u32.to_le_bytes());
        assert!(decode(&data, ImageLimits::TERMINAL).is_err());
        data[112..116].fill(0);
        data[40..44].copy_from_slice(&0x000000ff_u32.to_le_bytes());
        assert!(decode(&data, ImageLimits::TERMINAL).is_err());
    }

    #[test]
    fn skips_the_masks_windows_leaves_after_a_synthesized_dibv5_header() {
        let mut data = vec![0; 124 + MASK_BYTES + 8];
        data[0..4].copy_from_slice(&124_u32.to_le_bytes());
        data[4..8].copy_from_slice(&2_i32.to_le_bytes());
        data[8..12].copy_from_slice(&(-1_i32).to_le_bytes());
        data[12..14].copy_from_slice(&1_u16.to_le_bytes());
        data[14..16].copy_from_slice(&32_u16.to_le_bytes());
        data[16..20].copy_from_slice(&3_u32.to_le_bytes());
        for offset in [40, 124] {
            data[offset..offset + 4].copy_from_slice(&0x00ff0000_u32.to_le_bytes());
            data[offset + 4..offset + 8].copy_from_slice(&0x0000ff00_u32.to_le_bytes());
            data[offset + 8..offset + 12].copy_from_slice(&0x000000ff_u32.to_le_bytes());
        }
        data[124 + MASK_BYTES..].copy_from_slice(&[0, 255, 0, 0, 255, 0, 0, 0]);
        let result = decode(&data, ImageLimits::TERMINAL).unwrap().into_png();
        assert_eq!(
            image::load_from_memory(&result)
                .unwrap()
                .to_rgba8()
                .as_raw(),
            &[0, 255, 0, 255, 0, 0, 255, 255]
        );
    }

    #[test]
    fn rejects_negative_width_minimum_height_and_oversized_bitmap() {
        let mut data = vec![0; 44];
        data[0..4].copy_from_slice(&40_u32.to_le_bytes());
        data[4..8].copy_from_slice(&(-1_i32).to_le_bytes());
        data[8..12].copy_from_slice(&1_i32.to_le_bytes());
        assert!(decode(&data, ImageLimits::TERMINAL).is_err());
        data[4..8].copy_from_slice(&1_i32.to_le_bytes());
        data[8..12].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(decode(&data, ImageLimits::TERMINAL).is_err());
        data[4..8].copy_from_slice(&8192_i32.to_le_bytes());
        data[8..12].copy_from_slice(&8192_i32.to_le_bytes());
        assert!(decode(&data, ImageLimits::TERMINAL).is_err());
    }
}
