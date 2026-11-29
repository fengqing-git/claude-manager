#![allow(unsafe_code)]

use image::ImageFormat;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF};

use super::{ClipboardImage, ClipboardImageError, ImageLimits, png};

pub(super) fn read(limits: ImageLimits) -> Result<Option<ClipboardImage>, ClipboardImageError> {
    objc2::rc::autoreleasepool(|_| read_from(&NSPasteboard::generalPasteboard(), limits))
}

fn read_from(
    pasteboard: &NSPasteboard,
    limits: ImageLimits,
) -> Result<Option<ClipboardImage>, ClipboardImageError> {
    let generation = pasteboard.changeCount();
    // SAFETY: AppKit's immutable image type constants have process lifetime.
    let formats = unsafe {
        [
            (NSPasteboardTypePNG, ImageFormat::Png),
            (NSPasteboardTypeTIFF, ImageFormat::Tiff),
        ]
    };
    for (name, format) in formats {
        if let Some(data) = pasteboard.dataForType(name) {
            if pasteboard.changeCount() != generation {
                return Err(ClipboardImageError::Changed);
            }
            let limit = if format == ImageFormat::Tiff {
                limits.max_tiff_bytes
            } else {
                limits.max_png_bytes
            };
            if data.length() > limit {
                return Err(ClipboardImageError::Invalid);
            }
            let image = png::convert(&data.to_vec(), format, limits)?;
            if pasteboard.changeCount() != generation {
                return Err(ClipboardImageError::Changed);
            }
            return Ok(Some(image));
        }
    }
    if pasteboard.changeCount() != generation {
        return Err(ClipboardImageError::Changed);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSData, NSString};

    use super::*;

    #[test]
    fn reads_png_with_file_url_metadata_from_an_isolated_named_pasteboard() {
        objc2::rc::autoreleasepool(|_| {
            let directory = tempfile::tempdir().unwrap();
            let name = NSString::from_str(&format!("cm-image-test-{}", directory.path().display()));
            let pasteboard = NSPasteboard::pasteboardWithName(&name);
            pasteboard.clearContents();
            let png = png::encode(
                &[255, 0, 0, 255],
                1,
                1,
                image::ExtendedColorType::Rgba8,
                ImageLimits::TERMINAL,
            )
            .unwrap();
            let data = NSData::with_bytes(&png.png);
            let file_type = NSString::from_str("public.file-url");
            let file_url = NSString::from_str("file:///private/tmp/owned-image.png");
            assert!(pasteboard.setString_forType(&file_url, &file_type));
            // SAFETY: AppKit's immutable PNG type constant has process lifetime.
            assert!(pasteboard.setData_forType(Some(&data), unsafe { NSPasteboardTypePNG }));
            let copied = read_from(&pasteboard, ImageLimits::TERMINAL)
                .unwrap()
                .unwrap();
            assert_eq!(
                image::load_from_memory(&copied.png)
                    .unwrap()
                    .to_rgba8()
                    .as_raw(),
                &[255, 0, 0, 255]
            );
            pasteboard.clearContents();
            assert!(
                read_from(&pasteboard, ImageLimits::TERMINAL)
                    .unwrap()
                    .is_none()
            );
        });
    }
}
