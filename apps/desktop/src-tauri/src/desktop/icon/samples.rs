//! Visual review: renders every look at every size into PNGs and contact sheets on light and
//! dark backgrounds, for a person to judge. Not part of the normal run:
//!
//! `cargo test -p cm-desktop desktop::icon::samples -- --ignored`
//!
//! Output goes to `$ICON_SAMPLES_DIR`, else `$CARGO_TARGET_DIR/icon-samples`. The real Claude
//! Desktop icon is read from `$ICON_SAMPLE_GUEST` when that file exists (it is never kept in
//! the repository); otherwise a drawn stand-in takes its place.

use std::path::PathBuf;

use cm_model::{Color, DesktopApp};
use image::{Rgba, RgbaImage, imageops};

use super::canvas::Paint;
use super::layout::Layout;
use super::{AccountLook, compose_with, decode_guest_icon, draw, test_support};

const DOCK_SIDES: [u32; 6] = [256, 128, 64, 32, 24, 16];
const TASKBAR_SIDES: [u32; 8] = [256, 64, 48, 40, 32, 24, 20, 16];
const SMALL_SIDES: [u32; 5] = [48, 32, 24, 20, 16];
const PADDING: u32 = 20;
const LIGHT: [u8; 3] = [0xEC, 0xEC, 0xEE];
const DARK: [u8; 3] = [0x1E, 0x1E, 0x22];

fn output_folder() -> PathBuf {
    if let Some(folder) = std::env::var_os("ICON_SAMPLES_DIR") {
        return PathBuf::from(folder);
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    target.join("icon-samples")
}

fn guest_icon() -> RgbaImage {
    let real = std::env::var_os("ICON_SAMPLE_GUEST")
        .map(PathBuf::from)
        .and_then(|path| std::fs::read(path).ok());
    match real {
        Some(bytes) => decode_guest_icon(&bytes).expect("the sample guest icon decodes"),
        None => {
            eprintln!("ICON_SAMPLE_GUEST is not a readable file: using the drawn stand-in");
            test_support::guest_icon(256)
        }
    }
}

/// A picture like a photo: a diagonal sunset gradient with a pale disc.
fn picture() -> Vec<u8> {
    let image = RgbaImage::from_fn(512, 512, |x, y| {
        let along = (x + y) as f32 / 1022.0;
        let sun = ((x as f32 - 330.0).hypot(y as f32 - 190.0) < 90.0) as u8 as f32;
        let channel = |from: f32, to: f32, sun_value: f32| {
            ((from + (to - from) * along) * (1.0 - sun) + sun_value * sun) as u8
        };
        Rgba([
            channel(255.0, 70.0, 255.0),
            channel(170.0, 40.0, 236.0),
            channel(90.0, 130.0, 190.0),
            255,
        ])
    });
    test_support::png(&image)
}

fn looks() -> Vec<AccountLook> {
    let look = |name: &str, color| AccountLook {
        name: name.to_owned(),
        color,
        picture: None,
        has_badge: true,
    };
    vec![
        look("Work", Color::Blue),
        look("工作", Color::Orange),
        look("Design", Color::Yellow),
        look("🐱 Cat", Color::Graphite),
        look("", Color::Pink),
        AccountLook {
            picture: Some(picture()),
            ..look("Photo", Color::Green)
        },
        look("Mia", Color::Purple),
        look("Team", Color::Teal),
    ]
}

/// Rows of icons, one per look, each column a size, over `background`.
fn sheet(rows: &[Vec<RgbaImage>], background: [u8; 3], zoom: u32) -> RgbaImage {
    let widths: Vec<u32> = rows[0].iter().map(|image| image.width() * zoom).collect();
    let row_height = widths.iter().copied().max().unwrap_or(0) + PADDING;
    let width = widths.iter().sum::<u32>() + PADDING * (widths.len() as u32 + 1);
    let height = row_height * rows.len() as u32 + PADDING;
    let [red, green, blue] = background;
    let mut sheet = RgbaImage::from_pixel(width, height, Rgba([red, green, blue, 255]));
    for (row_index, row) in rows.iter().enumerate() {
        let mut left = PADDING;
        for image in row {
            let image = if zoom > 1 {
                imageops::resize(
                    image,
                    image.width() * zoom,
                    image.height() * zoom,
                    imageops::FilterType::Nearest,
                )
            } else {
                image.clone()
            };
            let top = PADDING
                + row_index as u32 * row_height
                + (row_height - PADDING - image.height()) / 2;
            for (x, y, pixel) in image.enumerate_pixels() {
                let target = sheet.get_pixel_mut(left + x, top + y);
                let below = Paint::from_rgba8(target.0);
                target.0 = Paint::from_rgba8(pixel.0).over(below).to_rgba8();
            }
            left += image.width() + PADDING;
        }
    }
    sheet
}

#[test]
#[ignore = "writes sample icons for a person to look at"]
fn renders_samples_for_visual_review() {
    let folder = output_folder();
    std::fs::create_dir_all(&folder).unwrap();
    let guest = guest_icon();
    let looks = looks();
    let bases = [("guest", Some(&guest)), ("fallback", None)];
    for (base_name, base) in bases {
        for (layout, layout_name, sides) in [
            (Layout::Dock, "dock", &DOCK_SIDES[..]),
            (Layout::Taskbar, "taskbar", &TASKBAR_SIDES[..]),
        ] {
            let rows: Vec<Vec<RgbaImage>> = looks
                .iter()
                .map(|look| {
                    let prepared = look.prepared();
                    sides
                        .iter()
                        .map(|&side| compose_with(base, Some(&prepared), side, layout))
                        .collect()
                })
                .collect();
            for (look_index, row) in rows.iter().enumerate() {
                for image in row {
                    let name = format!(
                        "{base_name}-{layout_name}-{look_index}-{}.png",
                        image.width()
                    );
                    image.save(folder.join(name)).unwrap();
                }
            }
            for (background, background_name) in [(LIGHT, "light"), (DARK, "dark")] {
                let name = format!("sheet-{base_name}-{layout_name}-{background_name}.png");
                sheet(&rows, background, 1).save(folder.join(name)).unwrap();
            }
            if layout == Layout::Taskbar {
                let small: Vec<Vec<RgbaImage>> = looks
                    .iter()
                    .map(|look| {
                        let prepared = look.prepared();
                        SMALL_SIDES
                            .iter()
                            .map(|&side| compose_with(base, Some(&prepared), side, layout))
                            .collect()
                    })
                    .collect();
                for (background, background_name) in [(LIGHT, "light"), (DARK, "dark")] {
                    let name = format!("sheet-{base_name}-small-x4-{background_name}.png");
                    sheet(&small, background, 4)
                        .save(folder.join(name))
                        .unwrap();
                }
            }
        }
    }
    let started = std::time::Instant::now();
    let rounds = 20;
    for _ in 0..rounds {
        compose_with(Some(&guest), Some(&looks[0].prepared()), 256, Layout::Dock);
    }
    eprintln!(
        "one 256-pixel compose, decoding the look included: {:?}",
        started.elapsed() / rounds
    );
    eprintln!("samples in {}", folder.display());
}

/// Chrome.app's own icon (`icons/chrome-helper.icns`), which shows until the helper runs: the
/// neutral fallback, with no account's badge. After changing the drawing:
///
/// `CHROME_ICONSET_DIR=/tmp/chrome.iconset cargo test -p cm-desktop desktop::icon::samples::renders_the_chrome_helpers_iconset -- --ignored`
/// `iconutil --convert icns --output apps/desktop/src-tauri/icons/chrome-helper.icns /tmp/chrome.iconset`
#[test]
#[ignore = "writes the Chrome helper's iconset"]
fn renders_the_chrome_helpers_iconset() {
    let folder = std::env::var_os("CHROME_ICONSET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| output_folder().join("chrome-helper.iconset"));
    std::fs::create_dir_all(&folder).unwrap();
    for size in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            draw(DesktopApp::Chrome, None, None, size * scale, Layout::Dock)
                .save(folder.join(format!("icon_{size}x{size}{suffix}.png")))
                .unwrap();
        }
    }
}
