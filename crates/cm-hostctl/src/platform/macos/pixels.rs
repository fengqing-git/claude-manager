//! Turning a CGImage into the RGBA8 rows a [`super::super::Frame`] carries.

#![allow(unsafe_code)]

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};

use super::super::PlatformError;

/// Larger than any display or window macOS produces; guards the allocation below.
const MAX_SIDE: usize = 16_384;

/// Draws `image` into a fresh sRGB RGBA8 buffer and returns its size and pixels.
pub(super) fn to_rgba(image: &CGImage) -> Result<(u32, u32, Vec<u8>), PlatformError> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(PlatformError::Failed(format!(
            "the screenshot has an unexpected size of {width}×{height}"
        )));
    }
    let failed = || PlatformError::Failed("could not read the screenshot's pixels".to_owned());
    // SAFETY: kCGColorSpaceSRGB is an immutable constant CoreGraphics initialises at load.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or_else(failed)?;
    let bytes_per_row = width * 4;
    let mut pixels = vec![0_u8; bytes_per_row * height];
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: `pixels` holds exactly `bytes_per_row * height` bytes and outlives the context,
    // which is dropped at the end of this block before the buffer is touched again.
    unsafe {
        let context = CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            bytes_per_row,
            Some(&space),
            info,
        )
        .ok_or_else(failed)?;
        let area = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width as f64, height as f64),
        );
        CGContext::draw_image(Some(&context), area, Some(image));
    }
    unpremultiply(&mut pixels);
    let width = u32::try_from(width).map_err(|_| failed())?;
    let height = u32::try_from(height).map_err(|_| failed())?;
    Ok((width, height, pixels))
}

/// Bitmap contexts only store premultiplied alpha; frames use straight alpha. Only
/// translucent pixels (window corners, shadows) change.
fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha == 0 || alpha == 255 {
            continue;
        }
        for channel in &mut pixel[..3] {
            let straight = (u16::from(*channel) * 255 + alpha / 2) / alpha;
            *channel = u8::try_from(straight.min(255)).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiplies_translucent_pixels_only() {
        let mut pixels = [10, 20, 30, 255, 64, 32, 0, 128, 9, 9, 9, 0];
        unpremultiply(&mut pixels);
        assert_eq!(pixels, [10, 20, 30, 255, 128, 64, 0, 128, 9, 9, 9, 0]);
    }
}
