use std::io::Cursor;

use image::codecs::png::PngDecoder;
use image::{ColorType, ImageDecoder, ImageEncoder, Rgba, RgbaImage};

use super::tests_support::{crc, deep_png_with_size, encoded, photo_pixels, png_with_size};
use super::*;

fn decoded(png: &[u8]) -> (u32, u32, ColorType) {
    let decoder = PngDecoder::new(Cursor::new(png)).unwrap();
    let (width, height) = decoder.dimensions();
    (width, height, decoder.color_type())
}

fn pixel(png: &[u8], x: u32, y: u32) -> [u8; 4] {
    image::load_from_memory(png)
        .unwrap()
        .to_rgba8()
        .get_pixel(x, y)
        .0
}

#[test]
fn every_format_becomes_a_square_png() {
    let source = photo_pixels(90, 60);
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Gif,
    ] {
        let bytes = encoded(&source, format);
        let picture =
            normalize(&bytes, None).unwrap_or_else(|error| panic!("{format:?}: {error:?}"));
        assert!(picture.png.starts_with(b"\x89PNG\r\n\x1a\n"), "{format:?}");
        let (width, height, color) = decoded(&picture.png);
        assert_eq!((width, height), (AVATAR_SIZE, AVATAR_SIZE), "{format:?}");
        assert_eq!(
            color,
            ColorType::Rgb8,
            "{format:?}: opaque pictures drop alpha"
        );
        assert_eq!(picture.version, version_of(&picture.png));
        assert_eq!(picture.version.len(), VERSION_LEN);
        assert!(
            picture
                .version
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
    }
}

#[test]
fn the_same_picture_gives_the_same_version() {
    let bytes = encoded(&photo_pixels(70, 70), ImageFormat::Png);
    let first = normalize(&bytes, None).unwrap();
    let second = normalize(&bytes, None).unwrap();
    assert_eq!(first.png, second.png);
    assert_eq!(first.version, second.version);
    let other = normalize(&encoded(&photo_pixels(71, 70), ImageFormat::Png), None).unwrap();
    assert_ne!(other.version, first.version);
}

#[test]
fn keeps_transparency_only_when_there_is_some() {
    let mut picture = RgbaImage::from_pixel(40, 40, Rgba([200, 30, 30, 255]));
    picture.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
    let png = encoded(&picture, ImageFormat::Png);
    let (_, _, color) = decoded(&normalize(&png, None).unwrap().png);
    assert_eq!(color, ColorType::Rgba8);
}

#[test]
fn leaves_metadata_behind() {
    let mut png = encoded(&photo_pixels(30, 30), ImageFormat::Png);
    let iend = png.len() - 12;
    let data = b"Comment\0taken at 1 Secret Street";
    let mut chunk = Vec::new();
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    chunk.extend_from_slice(b"tEXt");
    chunk.extend_from_slice(data);
    chunk.extend_from_slice(&crc(b"tEXt", data).to_be_bytes());
    png.splice(iend..iend, chunk);
    assert!(png.windows(6).any(|window| window == b"Secret"));
    let picture = normalize(&png, None).unwrap();
    assert!(!picture.png.windows(6).any(|window| window == b"Secret"));
    assert!(!picture.png.windows(4).any(|window| window == b"tEXt"));
}

#[test]
fn keeps_the_chosen_square() {
    // Left half red, right half blue: the right square is all blue.
    let mut picture = RgbaImage::from_pixel(200, 100, Rgba([255, 0, 0, 255]));
    for x in 100..200 {
        for y in 0..100 {
            picture.put_pixel(x, y, Rgba([0, 0, 255, 255]));
        }
    }
    let png = encoded(&picture, ImageFormat::Png);
    let right = normalize(
        &png,
        Some(AvatarCrop {
            x: 100.0,
            y: 0.0,
            size: 100.0,
        }),
    )
    .unwrap();
    assert_eq!(pixel(&right.png, 10, 10), [0, 0, 255, 255]);
    assert_eq!(pixel(&right.png, 500, 500), [0, 0, 255, 255]);
    let left = normalize(
        &png,
        Some(AvatarCrop {
            x: 0.0,
            y: 0.0,
            size: 100.0,
        }),
    )
    .unwrap();
    assert_eq!(pixel(&left.png, 10, 10), [255, 0, 0, 255]);
    // Without a square, the centered one: red on the left, blue on the right.
    let centered = normalize(&png, None).unwrap();
    assert_eq!(pixel(&centered.png, 5, 256), [255, 0, 0, 255]);
    assert_eq!(pixel(&centered.png, 506, 256), [0, 0, 255, 255]);
}

#[test]
fn squares_are_rounded_and_kept_inside() {
    assert_eq!(
        square(300, 200, None).unwrap(),
        Square {
            x: 50,
            y: 0,
            size: 200
        }
    );
    assert_eq!(
        square(200, 300, None).unwrap(),
        Square {
            x: 0,
            y: 50,
            size: 200
        }
    );
    let crop = |x, y, size| Some(AvatarCrop { x, y, size });
    assert_eq!(
        square(300, 200, crop(10.4, 20.6, 99.5)).unwrap(),
        Square {
            x: 10,
            y: 21,
            size: 100
        }
    );
    // A client's rounding past an edge stays inside.
    assert_eq!(
        square(300, 200, crop(-0.6, 100.4, 100.4)).unwrap(),
        Square {
            x: 0,
            y: 100,
            size: 100
        }
    );
    assert_eq!(
        square(300, 200, crop(100.0, 0.0, 200.9)).unwrap(),
        Square {
            x: 100,
            y: 0,
            size: 200
        }
    );
    for refused in [
        crop(-2.0, 0.0, 50.0),
        crop(0.0, 0.0, 0.5),
        crop(250.0, 0.0, 100.0),
        crop(0.0, 150.0, 60.0),
        crop(f64::NAN, 0.0, 50.0),
        crop(0.0, 0.0, f64::INFINITY),
        crop(0.0, 0.0, 1e300),
    ] {
        let error = square(300, 200, refused).unwrap_err();
        assert_eq!(
            error.code,
            cm_proto::ErrorCode::InvalidRequest,
            "{refused:?}"
        );
    }
}

#[test]
fn big_photos_shrink_quickly_and_cleanly() {
    let picture = normalize(
        &encoded(&photo_pixels(2_200, 2_100), ImageFormat::Jpeg),
        None,
    )
    .unwrap();
    let (width, height, _) = decoded(&picture.png);
    assert_eq!((width, height), (AVATAR_SIZE, AVATAR_SIZE));
}

#[test]
fn refuses_what_is_not_a_usable_picture() {
    let refused = |bytes: &[u8]| {
        let error = normalize(bytes, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid);
    };
    refused(&[]);
    refused(b"plain text");
    refused(b"\x89PNG\r\n\x1a\nbroken");
    refused(b"GIF89a broken");
    let mut truncated = encoded(&photo_pixels(40, 40), ImageFormat::Jpeg);
    truncated.truncate(truncated.len() / 3);
    refused(&truncated);
    refused(b"BM\x46\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00");
    let mut huge = encoded(&photo_pixels(8, 8), ImageFormat::Png);
    huge.resize(MAX_AVATAR_INPUT_BYTES as usize + 1, 0);
    refused(&huge);
}

#[test]
fn refuses_decompression_bombs_before_decoding() {
    // Headers that claim far more pixels than the few bytes behind them.
    for (width, height) in [(9_000, 9_000), (16_385, 10), (10, 100_000), (u32::MAX, 1)] {
        let error = normalize(&png_with_size(width, height), None).unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid, "{width}x{height}");
    }
    // Few enough pixels, but 16-bit channels would take 392 MB.
    assert_eq!(
        normalize(&deep_png_with_size(7_000, 7_000), None)
            .unwrap_err()
            .code,
        ErrorCode::AvatarInvalid
    );
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&u16::MAX.to_le_bytes());
    gif.extend_from_slice(&u16::MAX.to_le_bytes());
    gif.extend_from_slice(&[0, 0, 0, 0x2c, 0, 0, 0, 0]);
    gif.extend_from_slice(&u16::MAX.to_le_bytes());
    gif.extend_from_slice(&u16::MAX.to_le_bytes());
    gif.extend_from_slice(&[0, 2, 2, 0x4c, 0x01, 0, 0x3b]);
    assert_eq!(
        normalize(&gif, None).unwrap_err().code,
        ErrorCode::AvatarInvalid
    );
}

#[test]
fn a_real_png_of_huge_size_is_refused() {
    // A genuine, highly compressible picture over the pixel limit.
    let side = 7_200;
    let mut bytes = Vec::new();
    let row = vec![0u8; side as usize];
    let pixels: Vec<u8> = row
        .iter()
        .copied()
        .cycle()
        .take((side * side) as usize)
        .collect();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        CompressionType::Fast,
        PngFilter::NoFilter,
    )
    .write_image(&pixels, side, side, image::ExtendedColorType::L8)
    .unwrap();
    assert!(bytes.len() < 10 * 1024 * 1024, "{}", bytes.len());
    assert_eq!(
        normalize(&bytes, None).unwrap_err().code,
        ErrorCode::AvatarInvalid
    );
}
