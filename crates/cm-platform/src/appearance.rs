//! Whether this computer shows apps dark now, for those that follow the system.

/// macOS keeps "Dark" in the global `AppleInterfaceStyle` while it shows apps dark, also when
/// it switches by itself through the day; Windows keeps the default app mode in the
/// registry. Elsewhere, and when it cannot be read, light.
pub fn system_prefers_dark() -> bool {
    platform::prefers_dark()
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod platform {
    use core_foundation_sys::base::{
        CFComparisonResult, CFGetTypeID, CFIndex, CFRelease, CFTypeRef, kCFAllocatorDefault,
    };
    use core_foundation_sys::preferences::{
        CFPreferencesAppSynchronize, CFPreferencesCopyAppValue, kCFPreferencesAnyApplication,
    };
    use core_foundation_sys::string::{
        CFStringCompare, CFStringCreateWithBytes, CFStringGetTypeID, CFStringRef,
        kCFStringEncodingUTF8,
    };

    /// A CoreFoundation object this side owns one reference to.
    struct Owned(CFTypeRef);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the reference came from a Create or Copy function and is released only
            // here.
            unsafe { CFRelease(self.0) };
        }
    }

    fn string(text: &str) -> Option<Owned> {
        let length = CFIndex::try_from(text.len()).ok()?;
        // SAFETY: the bytes are valid UTF-8 for `length`; the string is copied.
        let string = unsafe {
            CFStringCreateWithBytes(
                kCFAllocatorDefault,
                text.as_ptr(),
                length,
                kCFStringEncodingUTF8,
                0,
            )
        };
        (!string.is_null()).then(|| Owned(string.cast()))
    }

    pub(super) fn prefers_dark() -> bool {
        let (Some(key), Some(dark)) = (string("AppleInterfaceStyle"), string("Dark")) else {
            return false;
        };
        // SAFETY: the key is a live CFString; the value returned is owned and released by
        // `Owned`, and compared only once known to be a string.
        unsafe {
            CFPreferencesAppSynchronize(kCFPreferencesAnyApplication);
            let value = CFPreferencesCopyAppValue(key.0.cast(), kCFPreferencesAnyApplication);
            if value.is_null() {
                return false;
            }
            let value = Owned(value);
            CFGetTypeID(value.0) == CFStringGetTypeID()
                && CFStringCompare(value.0 as CFStringRef, dark.0 as CFStringRef, 0)
                    == CFComparisonResult::EqualTo
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    const APPS_USE_LIGHT_THEME: &str = "AppsUseLightTheme";

    /// Settings › Personalization › Colors › "Choose your default app mode": 0 is dark; a
    /// missing value is Windows' default, light.
    pub(super) fn prefers_dark() -> bool {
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

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub(super) fn prefers_dark() -> bool {
        false
    }
}
