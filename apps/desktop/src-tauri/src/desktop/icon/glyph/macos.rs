//! macOS: AppKit draws the initial in the bold system font into an offscreen bitmap. The
//! current graphics context belongs to the calling thread and nothing here touches windows,
//! so this runs on any thread.

#![allow(unsafe_code)]

use objc2::AllocAnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSGraphicsContext,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSString};

/// `text` in white, its line box centred on a clear `canvas`-sided square and moved by
/// `offset` (x right, y down): premultiplied RGBA pixels, top row first.
pub(super) fn draw(
    text: &str,
    canvas: u32,
    font_size: f64,
    offset: (f64, f64),
) -> Option<Vec<[u8; 4]>> {
    autoreleasepool(|_| draw_in_pool(text, canvas, font_size, offset))
}

fn draw_in_pool(
    text: &str,
    canvas: u32,
    font_size: f64,
    offset: (f64, f64),
) -> Option<Vec<[u8; 4]>> {
    let side = isize::try_from(canvas).ok()?;
    // SAFETY: reads a constant string AppKit exports.
    let colour_space = unsafe { NSDeviceRGBColorSpace };
    // SAFETY: null planes make AppKit allocate the buffer itself; the rest describes 8-bit,
    // non-planar, premultiplied RGBA, a format bitmap graphics contexts draw into.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            side,
            side,
            8,
            4,
            true,
            false,
            colour_space,
            0,
            32,
        )
    }?;
    let row_bytes = usize::try_from(bitmap.bytesPerRow()).ok()?;
    let rows = canvas as usize;
    if row_bytes < rows * 4 {
        return None;
    }
    let length = row_bytes.checked_mul(rows)?;
    let data = bitmap.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: the bitmap owns `length` bytes at `data` and outlives this call; AppKit leaves a
    // fresh buffer uninitialised, and nothing else uses it yet.
    unsafe { std::ptr::write_bytes(data, 0, length) };

    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    let string = attributed(text, font_size);
    let size = string.size();
    let extent = f64::from(canvas);
    // The bitmap's coordinates grow upwards.
    let origin = NSPoint::new(
        (extent - size.width) / 2.0 + offset.0,
        (extent - size.height) / 2.0 - offset.1,
    );
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    string.drawAtPoint(origin);
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();

    let data = bitmap.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: as above; drawing has finished and been flushed, and the bitmap still owns the
    // bytes while this borrow lives.
    let bytes = unsafe { std::slice::from_raw_parts(data, length) };
    let pixels = bytes
        .chunks_exact(row_bytes)
        .flat_map(|row| row[..rows * 4].as_chunks::<4>().0.iter().copied())
        .collect();
    Some(pixels)
}

fn attributed(text: &str, font_size: f64) -> Retained<NSAttributedString> {
    let font = NSFont::boldSystemFontOfSize(font_size);
    let white = NSColor::whiteColor();
    // SAFETY: reads two constant keys AppKit exports.
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [&font, &white];
    let attributes = NSDictionary::from_slices(&keys, &values);
    // SAFETY: each value has the type AppKit expects for its key: an NSFont and an NSColor.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    }
}
