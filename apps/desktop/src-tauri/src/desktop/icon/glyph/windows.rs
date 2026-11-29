//! Windows: GDI draws the initial in Segoe UI Bold, whose font links cover CJK, with grayscale
//! anti-aliasing (not ClearType: the result is tinted and scaled) into a 32-bit DIB.

#![allow(unsafe_code)]

use std::ffi::c_void;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CENTER, DT_NOCLIP, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FF_DONTCARE, FW_BOLD, GdiFlush, HDC, HGDIOBJ, OUT_TT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};

const WHITE: u32 = 0x00FF_FFFF;

/// `text` in white, its line box centred on a clear `canvas`-sided square and moved by
/// `offset` (x right, y down): premultiplied RGBA pixels, top row first.
pub(super) fn draw(
    text: &str,
    canvas: u32,
    font_size: f64,
    offset: (f64, f64),
) -> Option<Vec<[u8; 4]>> {
    let side = i32::try_from(canvas).ok()?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    let length = i32::try_from(wide.len()).ok()?;

    // SAFETY: a memory device context compatible with the screen; `DeviceContext` deletes it.
    let context = DeviceContext(unsafe { CreateCompatibleDC(std::ptr::null_mut()) });
    if context.0.is_null() {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a top-down 32-bit DIB; `bits` receives its memory, which lives
    // as long as the bitmap `GdiObject` deletes.
    let bitmap = GdiObject(unsafe {
        CreateDIBSection(
            context.0,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        )
    });
    if bitmap.0.is_null() || bits.is_null() {
        return None;
    }
    let byte_count = canvas as usize * canvas as usize * 4;
    // SAFETY: the DIB holds exactly `byte_count` bytes at `bits` and nothing draws into it yet.
    unsafe { std::ptr::write_bytes(bits.cast::<u8>(), 0, byte_count) };

    let face: Vec<u16> = "Segoe UI".encode_utf16().chain([0]).collect();
    let height = -(font_size.round() as i32);
    // SAFETY: plain values and a nul-terminated face name that outlives the call.
    let font = GdiObject(unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            FW_BOLD as i32,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            u32::from(OUT_TT_PRECIS),
            u32::from(CLIP_DEFAULT_PRECIS),
            u32::from(ANTIALIASED_QUALITY),
            u32::from(DEFAULT_PITCH | FF_DONTCARE),
            face.as_ptr(),
        )
    });
    if font.0.is_null() {
        return None;
    }
    let _bitmap_selected = Selection::new(context.0, bitmap.0)?;
    let _font_selected = Selection::new(context.0, font.0)?;
    // SAFETY: plain settings on our own device context.
    unsafe {
        SetBkMode(context.0, TRANSPARENT as i32);
        SetTextColor(context.0, WHITE);
    }
    let left = offset.0.round() as i32;
    let top = offset.1.round() as i32;
    let mut rect = RECT {
        left,
        top,
        right: left + side,
        bottom: top + side,
    };
    let format = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP;
    // SAFETY: `wide` holds `length` UTF-16 units and `rect` is ours for the call.
    let drawn = unsafe { DrawTextW(context.0, wide.as_ptr(), length, &mut rect, format) };
    if drawn == 0 {
        return None;
    }
    // SAFETY: takes nothing; GDI may batch drawing, so flush before reading the DIB's memory.
    unsafe { GdiFlush() };
    // SAFETY: the DIB holds `byte_count` bytes at `bits`; `bitmap` outlives this borrow.
    let bytes = unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), byte_count) };
    // Grayscale anti-aliasing draws all three channels alike: green is the coverage.
    let pixels = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| [pixel[1]; 4])
        .collect();
    Some(pixels)
}

struct DeviceContext(HDC);

impl Drop for DeviceContext {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: our memory device context, deleted once, after everything selected into
            // it has been put back.
            unsafe { DeleteDC(self.0) };
        }
    }
}

struct GdiObject(HGDIOBJ);

impl Drop for GdiObject {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: our bitmap or font, no longer selected into any device context.
            unsafe { DeleteObject(self.0) };
        }
    }
}

/// An object selected into a device context; the previous one goes back on drop.
struct Selection {
    context: HDC,
    previous: HGDIOBJ,
}

impl Selection {
    fn new(context: HDC, object: HGDIOBJ) -> Option<Self> {
        // SAFETY: both handles are live and ours; the previous object is restored on drop.
        let previous = unsafe { SelectObject(context, object) };
        (!previous.is_null()).then_some(Self { context, previous })
    }
}

impl Drop for Selection {
    fn drop(&mut self) {
        // SAFETY: puts back what the device context held before `new`.
        unsafe { SelectObject(self.context, self.previous) };
    }
}
