#![allow(unsafe_code)]

use image::ImageFormat;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard, RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

use super::{ClipboardImage, ClipboardImageError, ImageLimits, dib, png};

const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

pub(super) fn read(limits: ImageLimits) -> Result<Option<ClipboardImage>, ClipboardImageError> {
    // SAFETY: This reads the generation counter of the current window station.
    let generation = unsafe { GetClipboardSequenceNumber() };
    // SAFETY: A null owner is supported for read-only access; the guard closes it.
    if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
        return Err(ClipboardImageError::Busy);
    }
    let clipboard = Clipboard;
    let name: Vec<u16> = "PNG\0".encode_utf16().collect();
    // SAFETY: The registered name is a valid, nul-terminated UTF-16 string.
    let png_format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    let mut selected = None;
    for format in [png_format, CF_DIB, CF_DIBV5] {
        // SAFETY: Access is held; this only queries a format identifier.
        if format == 0 || unsafe { IsClipboardFormatAvailable(format) } == 0 {
            continue;
        }
        let limit = if format == png_format {
            limits.max_png_bytes
        } else {
            limits.max_pixels as usize * 4 + 124
        };
        selected = Some((format == png_format, data(format, limit)?));
        break;
    }
    // SAFETY: The generation counter remains readable while the clipboard is open.
    if unsafe { GetClipboardSequenceNumber() } != generation {
        return Err(ClipboardImageError::Changed);
    }
    drop(clipboard);
    let image = match selected {
        Some((true, data)) => Some(png::convert(&data, ImageFormat::Png, limits)?),
        Some((false, data)) => Some(dib::decode(&data, limits)?),
        None => None,
    };
    // SAFETY: Conversion uses owned bytes; reject a newer clipboard generation.
    if unsafe { GetClipboardSequenceNumber() } != generation {
        return Err(ClipboardImageError::Changed);
    }
    Ok(image)
}

struct Clipboard;

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: Created only after this thread successfully opened the clipboard.
        unsafe { CloseClipboard() };
    }
}

fn data(format: u32, limit: usize) -> Result<Vec<u8>, ClipboardImageError> {
    // SAFETY: Clipboard is held on this thread; ownership remains with Windows.
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return Err(ClipboardImageError::Invalid);
    }
    // SAFETY: The clipboard format uses a system-owned global memory block.
    let length = unsafe { GlobalSize(handle) };
    if length == 0 || length > limit {
        return Err(ClipboardImageError::Invalid);
    }
    // SAFETY: The valid block remains locked until its bounded bytes are copied.
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return Err(ClipboardImageError::Invalid);
    }
    // SAFETY: GlobalSize bounds the block, and clipboard ownership prevents replacement.
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) }.to_vec();
    // SAFETY: Balances GlobalLock without freeing clipboard-owned storage.
    unsafe { GlobalUnlock(handle) };
    Ok(bytes)
}
