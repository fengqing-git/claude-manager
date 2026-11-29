//! Light or dark, as this computer shows apps now. The desktop windows follow it on their own
//! (`theme(None)`); Linux is told at `hello` and on every change, so Claude Desktop matches the
//! frame macOS draws around its window.

use tauri::Theme;

pub(in crate::desktop) fn system_theme() -> Theme {
    if is_dark() { Theme::Dark } else { Theme::Light }
}

/// macOS keeps "Dark" in the global `AppleInterfaceStyle` while it shows apps dark, also when it
/// switches by itself through the day.
#[cfg(target_os = "macos")]
fn is_dark() -> bool {
    use objc2_foundation::{NSUserDefaults, ns_string};

    NSUserDefaults::standardUserDefaults()
        .stringForKey(ns_string!("AppleInterfaceStyle"))
        .is_some_and(|style| style.to_string() == "Dark")
}

#[cfg(windows)]
fn is_dark() -> bool {
    windows::apps_use_dark_theme()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn is_dark() -> bool {
    false
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    const APPS_USE_LIGHT_THEME: &str = "AppsUseLightTheme";

    /// Settings › Personalization › Colors › "Choose your default app mode": 0 is dark; a
    /// missing value is Windows' default, light.
    pub(super) fn apps_use_dark_theme() -> bool {
        let key = wide(PERSONALIZE);
        let name = wide(APPS_USE_LIGHT_THEME);
        let mut value: u32 = 1;
        let mut size = u32::try_from(size_of::<u32>()).unwrap_or(4);
        // SAFETY: both names are NUL-terminated and outlive the call; `value` has `size`
        // writable bytes, and RRF_RT_REG_DWORD makes Windows write at most that many.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&raw mut value).cast(),
                &mut size,
            )
        };
        status == ERROR_SUCCESS && value == 0
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}
