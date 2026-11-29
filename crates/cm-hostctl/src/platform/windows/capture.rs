//! Screenshots through GDI: the composed screen for displays and regions, PrintWindow for
//! windows so a covered window still comes out whole.
//!
//! Windows.Graphics.Capture would also work, but it needs a Direct3D device, a frame pool
//! and an asynchronous frame per shot, and draws a yellow border while it runs. GDI gives
//! the same composed pixels synchronously.

#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsHungAppWindow, IsIconic, PW_RENDERFULLCONTENT,
};

use super::geometry::PixelRect;
use super::{access, displays, error, window_list};
use crate::platform::{CaptureTarget, Frame, PlatformError};

pub(super) fn capture(target: &CaptureTarget) -> Result<Frame, PlatformError> {
    access::ensure_input_desktop()?;
    match target {
        CaptureTarget::Display(id) => {
            let display = displays::displays()?
                .into_iter()
                .find(|display| display.id == *id)
                .ok_or_else(|| PlatformError::NotFound(format!("display {id}")))?;
            capture_screen(PixelRect::enclosing(display.bounds))
        }
        CaptureTarget::Region(region) => {
            let region = PixelRect::enclosing(*region)
                .intersect(displays::virtual_screen())
                .ok_or_else(|| {
                    PlatformError::Failed("the region lies outside every display".to_owned())
                })?;
            capture_screen(region)
        }
        CaptureTarget::Window(id) => capture_window(*id),
    }
}

fn capture_screen(region: PixelRect) -> Result<Frame, PlatformError> {
    let canvas = Canvas::new(region.width(), region.height())?;
    let screen = ScreenDc::get()?;
    // SAFETY: both device contexts are live; the canvas is exactly the copied size.
    unsafe {
        BitBlt(
            canvas.dc,
            0,
            0,
            region.width(),
            region.height(),
            Some(screen.0),
            region.left,
            region.top,
            SRCCOPY,
        )
    }
    .map_err(|error| error::failed("copying the screen", &error))?;
    let whole = PixelRect {
        left: 0,
        top: 0,
        right: region.width(),
        bottom: region.height(),
    };
    Ok(canvas.frame(whole, region))
}

fn capture_window(id: u64) -> Result<Frame, PlatformError> {
    let hwnd = window_list::window_handle(id)?;
    // SAFETY: read-only query on a live handle.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return Err(PlatformError::Failed(format!(
            "window {id} is minimized; activate it before taking its screenshot"
        )));
    }
    let frame = window_list::frame_bounds(hwnd)?;
    // PrintWindow waits for the window to paint, so a hung app would hang us too; what is
    // on screen is the best there is.
    // SAFETY: read-only query on a live handle.
    if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return capture_visible(frame);
    }
    let mut outer = RECT::default();
    // SAFETY: `outer` is a valid out pointer.
    unsafe { GetWindowRect(hwnd, &mut outer) }
        .map_err(|error| error::failed("reading the window's position", &error))?;
    let outer = PixelRect::from(outer);
    let Some(visible) = frame.intersect(outer) else {
        return capture_visible(frame);
    };
    let canvas = Canvas::new(outer.width(), outer.height())?;
    if !canvas.print(hwnd) {
        return capture_visible(frame);
    }
    let crop = visible.relative_to(outer);
    // Some GPU-drawn windows print as solid black; the screen has their real pixels.
    if canvas.is_black(crop) {
        return capture_visible(frame);
    }
    Ok(canvas.frame(crop, visible))
}

/// The part of `frame` that lies on a display, copied from the screen.
fn capture_visible(frame: PixelRect) -> Result<Frame, PlatformError> {
    let region = frame
        .intersect(displays::virtual_screen())
        .ok_or_else(|| PlatformError::Failed("the window is outside every display".to_owned()))?;
    capture_screen(region)
}

/// A 32-bit top-down DIB selected into a memory DC; everything is released on drop.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Result<Self, PlatformError> {
        if width <= 0 || height <= 0 {
            return Err(PlatformError::Failed(
                "nothing to capture: the area is empty".into(),
            ));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: rows run top to bottom, like the frame we return.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `info` describes a valid 32-bit DIB; `bits` receives its memory, owned by
        // the bitmap until DeleteObject.
        let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            .map_err(|error| error::failed("allocating the screenshot", &error))?;
        // SAFETY: a memory DC compatible with the screen; deleted in Drop.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() || bits.is_null() {
            // SAFETY: the bitmap is ours and not selected anywhere.
            let _ = unsafe { DeleteObject(bitmap.into()) };
            if !dc.is_invalid() {
                // SAFETY: the DC is ours.
                let _ = unsafe { DeleteDC(dc) };
            }
            return Err(error::last_error("preparing the screenshot"));
        }
        // SAFETY: both objects are live and ours; the previous object is restored in Drop.
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        Ok(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast(),
            width,
            height,
        })
    }

    fn print(&self, hwnd: HWND) -> bool {
        // SAFETY: a live window and our memory DC holding a bitmap of the window's size.
        unsafe { PrintWindow(hwnd, self.dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)) }.as_bool()
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: GDI may still be batching drawing into the DIB; flush before reading.
        let _ = unsafe { GdiFlush() };
        let length = self.width as usize * self.height as usize * 4;
        // SAFETY: the DIB section holds width × height 32-bit pixels and lives as long as
        // `self`; nothing writes to it while the slice is borrowed.
        unsafe { std::slice::from_raw_parts(self.bits, length) }
    }

    fn is_black(&self, crop: PixelRect) -> bool {
        let stride = self.width as usize * 4;
        let pixels = self.pixels();
        (crop.top..crop.bottom).all(|row| {
            let start = row as usize * stride + crop.left as usize * 4;
            let end = row as usize * stride + crop.right as usize * 4;
            pixels[start..end]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[..3] == [0, 0, 0])
        })
    }

    /// `crop` (canvas pixels) as an RGBA frame covering `bounds` of the screen.
    fn frame(&self, crop: PixelRect, bounds: PixelRect) -> Frame {
        Frame {
            width: crop.width() as u32,
            height: crop.height() as u32,
            rgba: bgra_to_rgba(self.pixels(), self.width as usize * 4, crop),
            bounds: bounds.to_rect(),
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: restores the DC's original bitmap before deleting ours, then the DC; each
        // object is ours and released once.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The screen's device context, released on drop.
struct ScreenDc(HDC);

impl ScreenDc {
    fn get() -> Result<Self, PlatformError> {
        // SAFETY: a null window asks for the whole virtual screen.
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() {
            return Err(error::last_error("opening the screen"));
        }
        Ok(Self(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: releases the DC GetDC(None) returned, once.
        unsafe { ReleaseDC(None, self.0) };
    }
}

/// Copies `crop` out of a BGRA image, swapping to RGBA. GDI leaves alpha undefined for
/// screen pixels, so every pixel comes out opaque.
fn bgra_to_rgba(bgra: &[u8], stride: usize, crop: PixelRect) -> Vec<u8> {
    let width = crop.width() as usize;
    let mut rgba = Vec::with_capacity(width * crop.height() as usize * 4);
    for row in crop.top..crop.bottom {
        let start = row as usize * stride + crop.left as usize * 4;
        for pixel in bgra[start..start + width * 4].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_channels_crops_and_makes_pixels_opaque() {
        // 3×2 image, BGRA, alpha 0 like GDI's screen copies.
        let bgra = [
            1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, //
            10, 11, 12, 0, 13, 14, 15, 0, 16, 17, 18, 0,
        ];
        let crop = PixelRect {
            left: 1,
            top: 0,
            right: 3,
            bottom: 2,
        };
        assert_eq!(
            bgra_to_rgba(&bgra, 12, crop),
            [6, 5, 4, 255, 9, 8, 7, 255, 15, 14, 13, 255, 18, 17, 16, 255]
        );
    }
}
