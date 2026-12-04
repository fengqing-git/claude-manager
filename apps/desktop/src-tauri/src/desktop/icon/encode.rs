//! The composed icon as files the systems take: a PNG, and a Windows `.ico` whose every size
//! is composed at that size, so small icons get their own badge proportions, not a blur.

use std::io::Cursor;

use cm_model::DesktopApp;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, ImageFormat, RgbaImage};

use super::layout::Layout;
use super::{AccountLook, IconError, draw};

/// The sizes the taskbar, title bars, Alt+Tab and jump lists pick from, at every scale.
pub(super) const ICO_SIDES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, IconError> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(IconError::Encode)?;
    Ok(bytes)
}

/// `app`'s icon for the account, as Windows takes it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn encode_ico(
    app: DesktopApp,
    base: Option<&RgbaImage>,
    look: &AccountLook,
) -> Result<Vec<u8>, IconError> {
    let badge = look.has_badge.then(|| look.prepared());
    let frames = ICO_SIDES
        .iter()
        .map(|&side| {
            let image = draw(app, base, badge.as_ref(), side, Layout::Taskbar);
            IcoFrame::as_png(image.as_raw(), side, side, ExtendedColorType::Rgba8)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(IconError::Encode)?;
    let mut bytes = Vec::new();
    IcoEncoder::new(&mut bytes)
        .encode_images(&frames)
        .map_err(IconError::Encode)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use cm_model::Color;
    use image::ImageReader;

    use super::super::test_support;
    use super::*;

    /// Each directory entry's side and the frame's own decoded side.
    fn frames(ico: &[u8]) -> Vec<(u32, (u32, u32))> {
        assert_eq!(&ico[..4], &[0, 0, 1, 0], "an icon file");
        let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
        (0..count)
            .map(|index| {
                let entry = &ico[6 + index * 16..6 + (index + 1) * 16];
                let side = if entry[0] == 0 {
                    256
                } else {
                    u32::from(entry[0])
                };
                let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
                let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
                let frame = image::load_from_memory_with_format(
                    &ico[offset..offset + length],
                    ImageFormat::Png,
                )
                .unwrap();
                (side, (frame.width(), frame.height()))
            })
            .collect()
    }

    #[test]
    fn ico_holds_every_taskbar_size_composed_at_that_size() {
        let look = AccountLook {
            name: "work".to_owned(),
            color: Color::Blue,
            picture: None,
            has_badge: true,
        };
        let base = test_support::guest_icon(256);
        let ico = encode_ico(DesktopApp::Claude, Some(&base), &look).unwrap();
        let found = frames(&ico);
        let sides: Vec<u32> = found.iter().map(|&(side, _)| side).collect();
        assert_eq!(sides, ICO_SIDES);
        for (side, decoded) in found {
            assert_eq!(decoded, (side, side));
        }
        let decoded = ImageReader::with_format(Cursor::new(&ico), ImageFormat::Ico)
            .decode()
            .unwrap();
        assert_eq!((decoded.width(), decoded.height()), (256, 256));
        assert!(
            encode_ico(DesktopApp::Claude, None, &look).is_ok(),
            "the fallback encodes too"
        );
    }

    /// The largest frame, decoded.
    fn largest(ico: &[u8]) -> RgbaImage {
        ImageReader::with_format(Cursor::new(ico), ImageFormat::Ico)
            .decode()
            .unwrap()
            .to_rgba8()
    }

    #[test]
    fn chromes_ico_is_its_own_with_the_account_badge_unless_hidden() {
        let badged = AccountLook {
            name: "work".to_owned(),
            color: Color::Blue,
            picture: None,
            has_badge: true,
        };
        let plain = AccountLook {
            has_badge: false,
            ..badged.clone()
        };
        let chrome = encode_ico(DesktopApp::Chrome, None, &badged).unwrap();
        let sides: Vec<u32> = frames(&chrome).iter().map(|&(side, _)| side).collect();
        assert_eq!(sides, ICO_SIDES);
        // Until Linux sends Google Chrome's icon: the neutral fallback, not Claude's clay.
        assert_ne!(
            largest(&chrome),
            largest(&encode_ico(DesktopApp::Claude, None, &badged).unwrap())
        );
        // The account's switch takes the badge off.
        let hidden = largest(&encode_ico(DesktopApp::Chrome, None, &plain).unwrap());
        assert_ne!(largest(&chrome), hidden);
        // Linux's logo, as large as Claude's on the taskbar.
        let logo = test_support::solid(256, 256, [0, 128, 0, 255]);
        let drawn = largest(&encode_ico(DesktopApp::Chrome, Some(&logo), &plain).unwrap());
        assert_eq!(drawn.get_pixel(128, 128).0, [0, 128, 0, 255]);
        assert_eq!(
            drawn,
            largest(&encode_ico(DesktopApp::Claude, Some(&logo), &plain).unwrap())
        );
    }

    #[test]
    fn png_round_trips() {
        let image = test_support::guest_icon(64);
        let decoded = image::load_from_memory(&encode_png(&image).unwrap()).unwrap();
        assert_eq!(decoded.to_rgba8(), image);
    }
}
