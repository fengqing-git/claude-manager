//! The pixels of a Windows icon from an RGBA picture. The colour keeps straight alpha, as icons
//! do (they are not premultiplied); the 1-bit mask marks the clear pixels, which Windows uses
//! only for a picture without any alpha.

use image::RgbaImage;

pub(super) struct IconBits {
    /// Top-down rows of BGRA pixels, the clear ones black.
    pub(super) color: Vec<u8>,
    /// Top-down rows, each a whole number of 16-bit words as `CreateBitmap` wants; a set bit
    /// leaves the screen as it is.
    pub(super) mask: Vec<u8>,
}

pub(super) fn icon_bits(image: &RgbaImage) -> IconBits {
    let stride = mask_stride(image.width());
    let mut color = Vec::with_capacity(image.as_raw().len());
    let mut mask = vec![0; stride * image.height() as usize];
    for (x, y, pixel) in image.enumerate_pixels() {
        let [red, green, blue, alpha] = pixel.0;
        if alpha == 0 {
            color.extend_from_slice(&[0, 0, 0, 0]);
            mask[y as usize * stride + x as usize / 8] |= 0x80 >> (x % 8);
        } else {
            color.extend_from_slice(&[blue, green, red, alpha]);
        }
    }
    IconBits { color, mask }
}

fn mask_stride(width: u32) -> usize {
    width.div_ceil(16) as usize * 2
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn colour_turns_to_bgra_and_clear_pixels_to_black() {
        let mut image = RgbaImage::new(3, 2);
        image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        image.put_pixel(1, 0, Rgba([10, 20, 30, 0]));
        image.put_pixel(2, 0, Rgba([1, 2, 3, 128]));
        let bits = icon_bits(&image);
        assert_eq!(
            &bits.color[..12],
            &[0, 0, 255, 255, 0, 0, 0, 0, 3, 2, 1, 128]
        );
        assert!(bits.color[12..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn mask_marks_clear_pixels_in_rows_of_whole_words() {
        let mut image = RgbaImage::new(3, 2);
        image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        image.put_pixel(2, 0, Rgba([1, 2, 3, 1]));
        let bits = icon_bits(&image);
        assert_eq!(bits.mask, [0b0100_0000, 0, 0b1110_0000, 0]);
    }

    #[test]
    fn mask_rows_round_up_to_16_pixels() {
        assert_eq!(mask_stride(1), 2);
        assert_eq!(mask_stride(16), 2);
        assert_eq!(mask_stride(17), 4);
        let bits = icon_bits(&RgbaImage::new(17, 3));
        assert_eq!(bits.mask.len(), 12);
        assert_eq!(&bits.mask[..4], &[0xFF, 0xFF, 0x80, 0]);
    }
}
