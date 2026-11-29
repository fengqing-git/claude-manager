use image::{ImageFormat, Rgba, RgbaImage};

use super::*;
use crate::avatar::picture::tests_support::{encoded, photo};

/// The kinds of a PNG's chunks, in order.
fn chunks(png: &[u8]) -> Vec<String> {
    let mut kinds = Vec::new();
    let mut at = 8;
    while at + 8 <= png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        kinds.push(String::from_utf8_lossy(&png[at + 4..at + 8]).into_owned());
        at += 12 + len;
    }
    kinds
}

/// Noise that no PNG compresses, with see-through pixels.
fn noise(side: u32) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()
    };
    let picture = RgbaImage::from_fn(side, side, |_, _| {
        let [red, green, blue, alpha] = next();
        Rgba([red, green, blue, alpha | 1])
    });
    encoded(&picture, ImageFormat::Png)
}

#[test]
fn a_kept_picture_goes_to_a_phone_small_square_and_bare() {
    let kept = picture::normalize(&photo(900, 600), None).unwrap().png;
    let (media_type, side, png) = shrink(&kept).unwrap();
    assert_eq!((media_type, side), (ImageType::Png, AVATAR_SIDE));
    let shown = image::load_from_memory(&png).unwrap();
    assert_eq!((shown.width(), shown.height()), (AVATAR_SIDE, AVATAR_SIDE));
    assert_eq!(chunks(&png), ["IHDR", "IDAT", "IEND"], "no metadata");
    assert!(png.len() <= MAX_AVATAR_BYTES);
}

#[test]
fn a_picture_no_png_fits_goes_as_a_jpeg_on_white() {
    let (media_type, side, jpeg) = shrink(&noise(512)).unwrap();
    assert_eq!((media_type, side), (ImageType::Jpeg, AVATAR_SIDE));
    assert!(jpeg.len() <= MAX_AVATAR_BYTES);
    assert_eq!(image::guess_format(&jpeg).unwrap(), ImageFormat::Jpeg);
    let shown = image::load_from_memory(&jpeg).unwrap();
    assert_eq!((shown.width(), shown.height()), (AVATAR_SIDE, AVATAR_SIDE));
}

#[test]
fn a_small_picture_is_not_made_larger_and_junk_is_refused() {
    let (_, side, _) = shrink(&photo(64, 80)).unwrap();
    assert_eq!(side, 64);
    assert!(shrink(b"\x89PNG\r\n\x1a\nnot really").is_err());
}

#[tokio::test]
async fn names_what_it_made_by_the_kept_files_version() {
    let kept = picture::normalize(&photo(300, 300), None).unwrap();
    let small = small(kept.png.clone()).await.unwrap();
    assert_eq!(small.version, kept.version);
    assert!(
        !format!("{small:?}").contains("137, 80"),
        "no bytes in Debug"
    );
}
