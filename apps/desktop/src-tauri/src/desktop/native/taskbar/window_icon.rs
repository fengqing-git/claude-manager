//! The two icons of one window: the small one for its title and Alt+Tab, the big one for the
//! taskbar. Tauri's `set_icon` sets only the small one (tao's `set_window_icon` sends
//! `WM_SETICON` with `ICON_SMALL`; its `set_taskbar_icon` is not reachable through Tauri), so
//! both are made here, each drawn at its own size. The window owns them through a subclass:
//! they are destroyed once replaced, and when the window goes.
#![allow(unsafe_code)]

use std::{io, mem, ptr, slice};

use image::RgbaImage;
use tauri::WebviewWindow;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, TRUE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_BITFIELDS, BITMAPINFO, BITMAPV5HEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL,
    ICONINFO, SM_CXICON, SM_CXSMICON, SYSTEM_METRICS_INDEX, SendMessageW, USER_DEFAULT_SCREEN_DPI,
    WM_NCDESTROY, WM_SETICON,
};

use super::TaskbarError;
use super::bitmap::icon_bits;

/// `system_menu` subclasses the same windows with its own procedure; the pair is the key.
const SUBCLASS_ID: usize = 2;
const MIN_SIDE: u32 = 16;
const MAX_SIDE: u32 = 256;

/// Gives `window` icons drawn by `draw`, which returns the picture at a side in pixels: the
/// small at `SM_CXSMICON` and the big at `SM_CXICON` for the window's DPI. Call it again when
/// the window's scale changes, so each is drawn for its new size.
///
/// Call it on the main thread (`run_on_main_thread`), which owns the window: a subclass only
/// works on its window's own thread, so any other thread gets [`TaskbarError::WrongThread`].
pub(crate) fn set_window_icon(
    window: &WebviewWindow,
    draw: &dyn Fn(u32) -> RgbaImage,
) -> Result<(), TaskbarError> {
    let window = window.hwnd().map_err(TaskbarError::Window)?.0;
    let (small, big) = sides(window);
    set_icons(window, &draw(small), &draw(big))
}

fn sides(window: HWND) -> (u32, u32) {
    // SAFETY: reads a window's DPI; a handle that is no longer valid gives 0.
    let dpi = match unsafe { GetDpiForWindow(window) } {
        0 => USER_DEFAULT_SCREEN_DPI,
        dpi => dpi,
    };
    let side = |metric: SYSTEM_METRICS_INDEX| {
        // SAFETY: takes plain values.
        let pixels = unsafe { GetSystemMetricsForDpi(metric, dpi) };
        u32::try_from(pixels).unwrap_or(0).clamp(MIN_SIDE, MAX_SIDE)
    };
    (side(SM_CXSMICON), side(SM_CXICON))
}

fn set_icons(window: HWND, small: &RgbaImage, big: &RgbaImage) -> Result<(), TaskbarError> {
    // SAFETY: both take plain values; a handle that is no longer a window gives 0, no thread.
    if unsafe { GetWindowThreadProcessId(window, ptr::null_mut()) != GetCurrentThreadId() } {
        return Err(TaskbarError::WrongThread);
    }
    let icons = WindowIcons {
        small: OwnedIcon::from_image(small)?,
        big: OwnedIcon::from_image(big)?,
    };
    let mut data = 0;
    // SAFETY: on the window's thread; only reads this module's subclass data, if any.
    let is_kept = unsafe { GetWindowSubclass(window, Some(procedure), SUBCLASS_ID, &mut data) };
    if is_kept != 0 {
        show(window, &icons);
        // SAFETY: the data is the box this module gave the subclass; only the window's thread,
        // this one, touches it, and nothing else borrows it now.
        let kept = unsafe { &mut *ptr::with_exposed_provenance_mut::<WindowIcons>(data) };
        // The window shows the new icons, so the old ones go.
        drop(mem::replace(kept, icons));
        return Ok(());
    }
    let kept = Box::into_raw(Box::new(icons));
    // SAFETY: on the window's thread; the procedure frees the box when the window goes.
    let is_installed = unsafe {
        SetWindowSubclass(
            window,
            Some(procedure),
            SUBCLASS_ID,
            kept.expose_provenance(),
        )
    };
    if is_installed == 0 {
        // SAFETY: the subclass never took the box, so this is still its only owner.
        drop(unsafe { Box::from_raw(kept) });
        return Err(TaskbarError::IconsNotKept);
    }
    // SAFETY: the box lives until the window's last message, which comes after this call.
    show(window, unsafe { &*kept });
    Ok(())
}

/// The icons replace what the window had: Tauri's small icon, which tao keeps and destroys, or
/// ones this module kept.
fn show(window: HWND, icons: &WindowIcons) {
    for (kind, icon) in [(ICON_SMALL, &icons.small), (ICON_BIG, &icons.big)] {
        // SAFETY: a live window of this thread and a live icon, kept until it is replaced.
        unsafe { SendMessageW(window, WM_SETICON, kind as WPARAM, icon.0 as LPARAM) };
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        // SAFETY: the window's last message, on its thread: the subclass comes off first, so
        // nothing reaches the box after it is freed, and the window draws no icon any more.
        unsafe {
            RemoveWindowSubclass(window, Some(procedure), SUBCLASS_ID);
            drop(Box::from_raw(
                ptr::with_exposed_provenance_mut::<WindowIcons>(data),
            ));
        }
    }
    // SAFETY: these are the arguments this subclass procedure received for the same window.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

struct WindowIcons {
    small: OwnedIcon,
    big: OwnedIcon,
}

struct OwnedIcon(HICON);

impl OwnedIcon {
    fn from_image(image: &RgbaImage) -> Result<Self, TaskbarError> {
        let (width, height) = image.dimensions();
        let sides = 1..=MAX_SIDE;
        if !sides.contains(&width) || !sides.contains(&height) {
            return Err(TaskbarError::IconSize { width, height });
        }
        // At most `MAX_SIDE`, so both fit.
        let (columns, rows) = (width as i32, height as i32);
        let bits = icon_bits(image);
        // The layout Microsoft gives for an icon with alpha: 32-bit, its four channels named.
        let header = BITMAPV5HEADER {
            bV5Size: mem::size_of::<BITMAPV5HEADER>() as u32,
            bV5Width: columns,
            // Top-down, like the picture.
            bV5Height: -rows,
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_BITFIELDS,
            bV5RedMask: 0x00FF_0000,
            bV5GreenMask: 0x0000_FF00,
            bV5BlueMask: 0x0000_00FF,
            bV5AlphaMask: 0xFF00_0000,
            ..Default::default()
        };
        let mut pixels = ptr::null_mut();
        // SAFETY: a complete header; with no section, GDI allocates the pixels and says where.
        let color = Bitmap(unsafe {
            CreateDIBSection(
                ptr::null_mut(),
                (&raw const header).cast::<BITMAPINFO>(),
                DIB_RGB_COLORS,
                &mut pixels,
                ptr::null_mut(),
                0,
            )
        });
        if color.0.is_null() || pixels.is_null() {
            return Err(TaskbarError::Icon(io::Error::last_os_error()));
        }
        // SAFETY: rows of 32-bit pixels need no padding, so the section holds exactly
        // width × height × 4 bytes, which nothing else uses yet.
        unsafe { slice::from_raw_parts_mut(pixels.cast::<u8>(), bits.color.len()) }
            .copy_from_slice(&bits.color);
        // SAFETY: the mask holds `rows` rows of whole 16-bit words, as a 1-bit bitmap wants.
        let mask = Bitmap(unsafe { CreateBitmap(columns, rows, 1, 1, bits.mask.as_ptr().cast()) });
        if mask.0.is_null() {
            return Err(TaskbarError::Icon(io::Error::last_os_error()));
        }
        let info = ICONINFO {
            fIcon: TRUE,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask.0,
            hbmColor: color.0,
        };
        // SAFETY: both bitmaps are live; the icon takes copies, so they go when this returns.
        let icon = unsafe { CreateIconIndirect(&info) };
        if icon.is_null() {
            return Err(TaskbarError::Icon(io::Error::last_os_error()));
        }
        Ok(Self(icon))
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: this module made the icon, and no window shows it any more.
        if unsafe { DestroyIcon(self.0) } == 0 {
            tracing::debug!(error = %io::Error::last_os_error(), "could not destroy an icon");
        }
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this module made the bitmap, and nothing selects it.
            unsafe { DeleteObject(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use image::Rgba;
    use windows_sys::Win32::Graphics::Gdi::{BITMAP, GetObjectW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, WM_GETICON};

    use super::super::test_window::TestWindow;
    use super::*;

    fn picture(side: u32) -> RgbaImage {
        let mut image = RgbaImage::new(side, side);
        image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        image
    }

    fn shown(window: HWND, kind: u32) -> HICON {
        // SAFETY: asks a live window of this thread for its icon.
        unsafe { SendMessageW(window, WM_GETICON, kind as WPARAM, 0) as HICON }
    }

    /// The icon's side in pixels, or none once it is destroyed.
    fn side_of(icon: HICON) -> Option<i32> {
        let mut info = ICONINFO::default();
        // SAFETY: fills `info` with copies of the icon's bitmaps, deleted below.
        if unsafe { GetIconInfo(icon, &mut info) } == 0 {
            return None;
        }
        let _mask = Bitmap(info.hbmMask);
        let color = Bitmap(info.hbmColor);
        let mut bitmap = BITMAP::default();
        // SAFETY: reads a live bitmap into a buffer of its size.
        let read = unsafe {
            GetObjectW(
                color.0,
                mem::size_of::<BITMAP>() as i32,
                (&raw mut bitmap).cast(),
            )
        };
        assert!(read > 0);
        Some(bitmap.bmWidth)
    }

    #[test]
    fn window_shows_both_icons_at_their_own_sides() {
        let window = TestWindow::new();
        set_icons(window.raw(), &picture(20), &picture(40)).unwrap();
        assert_eq!(side_of(shown(window.raw(), ICON_SMALL)), Some(20));
        assert_eq!(side_of(shown(window.raw(), ICON_BIG)), Some(40));
    }

    #[test]
    fn replaced_icons_are_destroyed_and_the_last_ones_go_with_the_window() {
        let window = TestWindow::new();
        set_icons(window.raw(), &picture(16), &picture(32)).unwrap();
        let first = (
            shown(window.raw(), ICON_SMALL),
            shown(window.raw(), ICON_BIG),
        );
        set_icons(window.raw(), &picture(24), &picture(48)).unwrap();
        let second = (
            shown(window.raw(), ICON_SMALL),
            shown(window.raw(), ICON_BIG),
        );
        assert_eq!((side_of(first.0), side_of(first.1)), (None, None));
        assert_eq!((side_of(second.0), side_of(second.1)), (Some(24), Some(48)));
        window.destroy();
        assert_eq!((side_of(second.0), side_of(second.1)), (None, None));
    }

    #[test]
    fn another_thread_cannot_set_the_icons() {
        let window = TestWindow::new();
        let raw = window.raw().expose_provenance();
        let is_refused = std::thread::spawn(move || {
            let window = ptr::with_exposed_provenance_mut(raw);
            let result = set_icons(window, &picture(16), &picture(32));
            matches!(result, Err(TaskbarError::WrongThread))
        })
        .join()
        .unwrap();
        assert!(is_refused);
    }

    #[test]
    fn icon_sizes_outside_what_windows_takes_are_refused() {
        for side in [0, 257] {
            let image = RgbaImage::new(side, 16);
            assert!(matches!(
                OwnedIcon::from_image(&image),
                Err(TaskbarError::IconSize { .. })
            ));
        }
    }

    #[test]
    fn sides_follow_the_window_dpi_within_bounds() {
        let window = TestWindow::new();
        let (small, big) = sides(window.raw());
        assert!((MIN_SIDE..=MAX_SIDE).contains(&small));
        assert!(small < big && big <= MAX_SIDE);
    }
}
