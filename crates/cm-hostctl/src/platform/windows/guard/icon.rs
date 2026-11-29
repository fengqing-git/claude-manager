//! The tray icon, drawn in code so it stays crisp at any DPI: an orange disc with a white
//! stop square, the same "something is in control, press to stop" sign as a recording dot.

#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP,
};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SM_CXSMICON,
};

use crate::platform::PlatformError;
use crate::platform::windows::error;

/// Claude's coral orange.
const DISC: [u8; 3] = [0xD9, 0x77, 0x57];
const MARK: [u8; 3] = [0xFF, 0xFF, 0xFF];
/// Samples per pixel side for anti-aliased edges.
const SUPERSAMPLING: u32 = 4;

/// An icon handle destroyed on drop.
pub(super) struct Icon(HICON);

impl Icon {
    pub(super) fn handle(&self) -> HICON {
        self.0
    }

    /// The stop badge at the tray's icon size for the system DPI.
    pub(super) fn stop_badge() -> Result<Self, PlatformError> {
        // SAFETY: plain queries.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) }.clamp(16, 256);
        let size = size as u32;
        let rgba = draw_stop_badge(size);
        let color = color_bitmap(size, &rgba)?;
        // An all-zero AND mask: the alpha channel decides transparency.
        let mask_bits = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
        // SAFETY: a monochrome bitmap whose rows (word-aligned) `mask_bits` covers.
        let mask = unsafe {
            CreateBitmap(
                size as i32,
                size as i32,
                1,
                1,
                Some(mask_bits.as_ptr().cast()),
            )
        };
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        // SAFETY: both bitmaps are live; the icon copies them, so they are freed after.
        let icon = unsafe { CreateIconIndirect(&info) };
        // SAFETY: our bitmaps, no longer needed once the icon exists (or failed).
        unsafe {
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
        }
        icon.map(Self)
            .map_err(|failure| error::failed("drawing the tray icon", &failure))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: our icon, destroyed once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

fn color_bitmap(size: u32, rgba: &[u8]) -> Result<HBITMAP, PlatformError> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a 32-bit top-down DIB; `bits` receives its memory.
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
        .map_err(|failure| error::failed("drawing the tray icon", &failure))?;
    if bits.is_null() {
        // SAFETY: our bitmap.
        let _ = unsafe { DeleteObject(bitmap.into()) };
        return Err(error::last_error("drawing the tray icon"));
    }
    // SAFETY: the DIB holds size × size 32-bit pixels, exactly `rgba.len()` bytes.
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len()) };
    let sources = rgba.as_chunks::<4>().0;
    for (target, source) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(sources) {
        target.copy_from_slice(&[source[2], source[1], source[0], source[3]]);
    }
    Ok(bitmap)
}

/// Straight-alpha RGBA pixels of the badge.
fn draw_stop_badge(size: u32) -> Vec<u8> {
    let size_f = f64::from(size);
    let center = size_f / 2.0;
    let radius = size_f / 2.0 - 0.5;
    let half_mark = size_f * 0.17;
    let corner = size_f * 0.06;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for column in 0..size {
            let (mut disc, mut mark) = (0u32, 0u32);
            for sample in 0..SUPERSAMPLING * SUPERSAMPLING {
                let x = f64::from(column)
                    + (f64::from(sample % SUPERSAMPLING) + 0.5) / f64::from(SUPERSAMPLING);
                let y = f64::from(row)
                    + (f64::from(sample / SUPERSAMPLING) + 0.5) / f64::from(SUPERSAMPLING);
                if (x - center).hypot(y - center) <= radius {
                    disc += 1;
                    if in_rounded_square(x - center, y - center, half_mark, corner) {
                        mark += 1;
                    }
                }
            }
            let samples = f64::from(SUPERSAMPLING * SUPERSAMPLING);
            let alpha = f64::from(disc) / samples;
            let mark_share = if disc == 0 {
                0.0
            } else {
                f64::from(mark) / f64::from(disc)
            };
            let blend = |channel: usize| {
                (f64::from(DISC[channel]) * (1.0 - mark_share)
                    + f64::from(MARK[channel]) * mark_share)
                    .round() as u8
            };
            rgba.extend_from_slice(&[blend(0), blend(1), blend(2), (alpha * 255.0).round() as u8]);
        }
    }
    rgba
}

fn in_rounded_square(dx: f64, dy: f64, half: f64, corner: f64) -> bool {
    let (x, y) = (dx.abs(), dy.abs());
    if x > half || y > half {
        return false;
    }
    let inner = half - corner;
    if x <= inner || y <= inner {
        return true;
    }
    (x - inner).hypot(y - inner) <= corner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * size + x) * 4) as usize;
        [
            rgba[start],
            rgba[start + 1],
            rgba[start + 2],
            rgba[start + 3],
        ]
    }

    #[test]
    fn draws_a_white_square_on_an_orange_disc_with_clear_corners() {
        let size = 32;
        let rgba = draw_stop_badge(size);
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        assert_eq!(pixel(&rgba, size, 16, 16), [255, 255, 255, 255]);
        assert_eq!(pixel(&rgba, size, 16, 3), [0xD9, 0x77, 0x57, 255]);
        assert_eq!(pixel(&rgba, size, 0, 0)[3], 0);
        let edge = pixel(&rgba, size, 16, 0)[3];
        assert!(
            edge > 0 && edge < 255,
            "the rim is anti-aliased, got alpha {edge}"
        );
    }
}
