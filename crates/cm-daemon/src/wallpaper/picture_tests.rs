use cm_proto::ErrorCode;
use image::{Rgba, RgbaImage};

use super::*;
use crate::avatar::picture::VERSION_LEN;
use crate::avatar::picture::tests_support::{
    crc, deep_png_with_size, encoded, photo_pixels, png_with_size,
};

fn decoded(jpeg: &[u8]) -> RgbImage {
    assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
    image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
        .unwrap()
        .into_rgb8()
}

/// Left half red, right half blue.
fn halves(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, _| {
        if x < width / 2 {
            Rgba([230, 20, 20, 255])
        } else {
            Rgba([20, 20, 230, 255])
        }
    })
}

fn is_red(pixel: &Rgb<u8>) -> bool {
    pixel.0[0] > 180 && pixel.0[2] < 70
}

fn is_blue(pixel: &Rgb<u8>) -> bool {
    pixel.0[2] > 180 && pixel.0[0] < 70
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// `jpeg` with marker segments added right after its start.
fn with_segments(jpeg: &[u8], segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut changed = jpeg[..2].to_vec();
    for (marker, data) in segments {
        changed.extend_from_slice(&[0xff, *marker]);
        changed.extend_from_slice(&u16::try_from(data.len() + 2).unwrap().to_be_bytes());
        changed.extend_from_slice(data);
    }
    changed.extend_from_slice(&jpeg[2..]);
    changed
}

/// An EXIF segment saying the picture must be turned a quarter clockwise to stand upright.
fn exif_turned_clockwise() -> Vec<u8> {
    let mut exif = b"Exif\0\0MM\0\x2a".to_vec();
    exif.extend_from_slice(&8u32.to_be_bytes());
    exif.extend_from_slice(&1u16.to_be_bytes());
    exif.extend_from_slice(&0x0112u16.to_be_bytes());
    exif.extend_from_slice(&3u16.to_be_bytes());
    exif.extend_from_slice(&1u32.to_be_bytes());
    exif.extend_from_slice(&6u16.to_be_bytes());
    exif.extend_from_slice(&[0, 0]);
    exif.extend_from_slice(&0u32.to_be_bytes());
    exif.extend_from_slice(b"Secret camera owner");
    exif
}

#[test]
fn every_format_becomes_a_jpeg_named_by_its_bytes() {
    let source = photo_pixels(90, 60);
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Gif,
    ] {
        let bytes = encoded(&source, format);
        let picture = normalize(&bytes).unwrap_or_else(|error| panic!("{format:?}: {error:?}"));
        let pixels = decoded(&picture.jpeg);
        assert_eq!((pixels.width(), pixels.height()), (90, 60), "{format:?}");
        assert_eq!((picture.width, picture.height), (90, 60), "{format:?}");
        assert_eq!(picture.version, version_of(&picture.jpeg));
        assert_eq!(picture.version.len(), VERSION_LEN);
        let again = normalize(&bytes).unwrap();
        assert_eq!(again.jpeg, picture.jpeg, "{format:?}");
        assert_eq!(again.version, picture.version, "{format:?}");
    }
    let other = normalize(&encoded(&photo_pixels(91, 60), ImageFormat::Png)).unwrap();
    let first = normalize(&encoded(&source, ImageFormat::Png)).unwrap();
    assert_ne!(other.version, first.version);
}

#[test]
fn the_longest_edge_is_capped_keeping_the_shape() {
    let wide = normalize(&encoded(&halves(5_400, 90), ImageFormat::Png)).unwrap();
    assert_eq!((wide.width, wide.height), (WALLPAPER_MAX_EDGE, 85));
    let pixels = decoded(&wide.jpeg);
    assert_eq!((pixels.width(), pixels.height()), (WALLPAPER_MAX_EDGE, 85));
    assert!(is_red(pixels.get_pixel(100, 40)));
    assert!(is_blue(pixels.get_pixel(5_000, 40)));
    let tall = normalize(&encoded(&halves(90, 5_400), ImageFormat::Png)).unwrap();
    assert_eq!((tall.width, tall.height), (85, WALLPAPER_MAX_EDGE));
}

#[test]
fn sizes_are_fitted_in_proportion() {
    assert_eq!(fitted(100, 50, 5_120), (100, 50));
    assert_eq!(fitted(5_120, 5_120, 5_120), (5_120, 5_120));
    assert_eq!(fitted(5_121, 5_121, 5_120), (5_120, 5_120));
    assert_eq!(fitted(16_384, 3_000, 5_120), (5_120, 938));
    assert_eq!(fitted(3_000, 16_384, 5_120), (938, 5_120));
    assert_eq!(fitted(16_384, 1, 256), (256, 1));
    assert_eq!(fitted(5_120, 2_880, 2_560), (2_560, 1_440));
}

#[test]
fn the_picture_is_turned_upright_and_its_metadata_left_behind() {
    let jpeg = encoded(&halves(90, 60), ImageFormat::Jpeg);
    let mut comment = b"Secret comment".to_vec();
    comment.push(0);
    let tagged = with_segments(&jpeg, &[(0xe1, exif_turned_clockwise()), (0xfe, comment)]);
    assert!(contains(&tagged, b"Secret"));
    let picture = normalize(&tagged).unwrap();
    // Turned a quarter clockwise, the left half is on top.
    assert_eq!((picture.width, picture.height), (60, 90));
    let pixels = decoded(&picture.jpeg);
    assert!(
        is_red(pixels.get_pixel(30, 10)),
        "{:?}",
        pixels.get_pixel(30, 10)
    );
    assert!(
        is_blue(pixels.get_pixel(30, 80)),
        "{:?}",
        pixels.get_pixel(30, 80)
    );
    assert!(!contains(&picture.jpeg, b"Secret"));
    assert!(!contains(&picture.jpeg, b"Exif"));
    assert!(
        !contains(&picture.jpeg, &[0xff, 0xfe]),
        "no comment segment"
    );
}

#[test]
fn text_in_a_png_is_left_behind() {
    let mut png = encoded(&photo_pixels(30, 30), ImageFormat::Png);
    let iend = png.len() - 12;
    let data = b"Comment\0taken at 1 Secret Street";
    let mut chunk = Vec::new();
    chunk.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    chunk.extend_from_slice(b"tEXt");
    chunk.extend_from_slice(data);
    chunk.extend_from_slice(&crc(b"tEXt", data).to_be_bytes());
    png.splice(iend..iend, chunk);
    assert!(contains(&png, b"Secret"));
    let picture = normalize(&png).unwrap();
    assert!(!contains(&picture.jpeg, b"Secret"));
}

#[test]
fn see_through_pixels_are_laid_over_black() {
    let mut picture = RgbaImage::from_pixel(64, 32, Rgba([255, 255, 255, 0]));
    for x in 32..64 {
        for y in 0..32 {
            picture.put_pixel(x, y, Rgba([255, 255, 255, 128]));
        }
    }
    let wallpaper = normalize(&encoded(&picture, ImageFormat::Png)).unwrap();
    let pixels = decoded(&wallpaper.jpeg);
    for channel in pixels.get_pixel(8, 16).0 {
        assert!(channel < 6, "{:?}", pixels.get_pixel(8, 16));
    }
    for channel in pixels.get_pixel(56, 16).0 {
        assert!(
            (122..=134).contains(&channel),
            "{:?}",
            pixels.get_pixel(56, 16)
        );
    }
}

#[test]
fn refuses_what_is_not_a_usable_picture() {
    let refused = |bytes: &[u8]| {
        let error = normalize(bytes).unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid);
        assert_eq!(error.param("field"), Some("image"));
    };
    refused(&[]);
    refused(b"plain text");
    refused(b"\x89PNG\r\n\x1a\nbroken");
    refused(b"\xff\xd8\xff\xe0broken");
    refused(b"BM\x46\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00");
    let mut truncated = encoded(&photo_pixels(40, 40), ImageFormat::Jpeg);
    truncated.truncate(truncated.len() / 3);
    refused(&truncated);
    let mut huge = encoded(&photo_pixels(8, 8), ImageFormat::Png);
    huge.resize(MAX_WALLPAPER_INPUT_BYTES as usize + 1, 0);
    refused(&huge);
}

#[test]
fn refuses_decompression_bombs_before_decoding() {
    // Headers that claim far more pixels than the few bytes behind them.
    for (width, height) in [
        (60_000, 60_000),
        (9_000, 9_000),
        (16_385, 10),
        (u32::MAX, 1),
    ] {
        let error = normalize(&png_with_size(width, height)).unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid, "{width}x{height}");
    }
    // Few enough pixels, but 16-bit channels would take 392 MB.
    let error = normalize(&deep_png_with_size(7_000, 7_000)).unwrap_err();
    assert_eq!(error.code, ErrorCode::AvatarInvalid);
}

#[test]
fn too_much_detail_costs_quality_then_size() {
    // Noise, which JPEG can't make small.
    let mut state = 0x2545_f491_u32;
    let noise = RgbImage::from_fn(200, 200, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [red, green, blue, _] = state.to_le_bytes();
        Rgb([red, green, blue])
    });
    let size_at = |quality| jpeg(&noise, quality).unwrap().len();
    let (best, worst) = (size_at(QUALITIES[0]), size_at(QUALITIES[2]));
    assert!(worst < best);

    let fits = encode_within(noise.clone(), best).unwrap();
    assert_eq!((fits.width, fits.height), (200, 200));
    assert_eq!(fits.jpeg.len(), best);

    let lower = encode_within(noise.clone(), best - 1).unwrap();
    assert_eq!((lower.width, lower.height), (200, 200));
    assert!(lower.jpeg.len() < best);
    assert_eq!(lower.version, version_of(&lower.jpeg));

    let smaller = encode_within(noise.clone(), worst - 1).unwrap();
    assert!(smaller.width < 200 && smaller.width == smaller.height);
    assert!(smaller.jpeg.len() < worst);
    assert_eq!(decoded(&smaller.jpeg).width(), smaller.width);

    let error = encode_within(noise, 100).unwrap_err();
    assert_eq!(error.code, ErrorCode::AvatarInvalid);
}

#[test]
fn the_kept_picture_is_sized_from_its_header() {
    let picture = normalize(&encoded(&halves(300, 120), ImageFormat::Png)).unwrap();
    let kept = kept(picture.jpeg.clone()).unwrap();
    assert_eq!((kept.width, kept.height), (300, 120));
    assert_eq!(kept.version, picture.version);
    assert!(super::kept(b"\xff\xd8\xff\xe0broken".to_vec()).is_none());
}

#[tokio::test]
async fn a_window_gets_the_kept_picture_or_a_smaller_copy_of_it() {
    let picture = normalize(&encoded(&halves(400, 200), ImageFormat::Png)).unwrap();
    let original = picture.jpeg.clone();

    let smaller = shown(kept(original.clone()).unwrap(), Some(256))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((smaller.width, smaller.height), (256, 128));
    assert_eq!(smaller.version, picture.version, "named after the kept one");
    assert_ne!(smaller.jpeg, original);
    let pixels = decoded(&smaller.jpeg);
    assert_eq!((pixels.width(), pixels.height()), (256, 128));
    assert!(is_red(pixels.get_pixel(20, 64)));
    assert!(is_blue(pixels.get_pixel(236, 64)));

    for max_edge in [None, Some(400), Some(4_096)] {
        let same = shown(kept(original.clone()).unwrap(), max_edge)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(same.jpeg, original, "{max_edge:?}");
        assert_eq!((same.width, same.height), (400, 200));
    }

    let wallpaper = smaller.into_wallpaper();
    assert_eq!(wallpaper.version, picture.version);
    assert!(
        wallpaper
            .data_url
            .starts_with("data:image/jpeg;base64,/9j/")
    );
}

/// A 7680×4320 picture, as 8K wallpapers come, in a PNG of tens of megabytes: one with a
/// colorful gradient and some grain, as a drawing has.
fn png_8k() -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    let picture = RgbImage::from_fn(7680, 4320, |x, y| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let grain = (state & 0x03) as u8;
        Rgb([
            ((x * 255 / 7680) as u8).wrapping_add(grain),
            ((y * 255 / 4320) as u8).wrapping_add(grain),
            (((x + y) / 48) as u8).wrapping_add(grain),
        ])
    });
    encoded_rgb(&picture)
}

fn encoded_rgb(picture: &RgbImage) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

#[test]
fn an_8k_png_of_tens_of_megabytes_is_kept_at_5120_pixels() {
    let png = png_8k();
    assert!(
        png.len() > 20 * 1024 * 1024 && png.len() as u64 <= MAX_WALLPAPER_INPUT_BYTES,
        "{} bytes",
        png.len()
    );
    let picture = normalize(&png).unwrap();
    assert_eq!((picture.width, picture.height), (5120, 2880));
    assert!(picture.jpeg.len() <= MAX_STORED_BYTES);
    let kept = decoded(&picture.jpeg);
    assert_eq!(kept.dimensions(), (5120, 2880));
}

#[test]
fn the_deepest_8k_picture_fits_the_decoding_bounds() {
    // 16-bit RGBA: 8 bytes a pixel, 253 MiB in all, under the 256 MiB the bounds allow. The
    // header alone gets past the bounds; only the missing pixels stop it.
    for (width, height) in [(7680, 4320), (4320, 7680)] {
        let error = normalize(&deep_png_with_size(width, height)).unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid);
        assert!(
            error.message.contains("can't be read"),
            "{width}x{height}: {}",
            error.message
        );
    }
}
