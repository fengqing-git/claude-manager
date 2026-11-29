//! How long ago the person last used the keyboard, mouse or trackpad, as the system counts it:
//! macOS's HID system idle time (`HIDIdleTime` of `IOHIDSystem`, which `ioreg` shows and no
//! permission guards), Windows' `GetLastInputInfo` for the session the program runs in. `None`
//! where the system does not say.

use std::time::Duration;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// The time since the last keyboard or pointer input; `None` when it cannot be read.
pub fn since_last_input() -> Option<Duration> {
    #[cfg(target_os = "macos")]
    {
        macos::since_last_input()
    }
    #[cfg(windows)]
    {
        windows::since_last_input()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

#[cfg(all(test, any(target_os = "macos", windows)))]
mod tests {
    use super::*;

    #[test]
    fn the_system_says_how_long_ago_someone_touched_it() {
        let first = since_last_input().expect("the system counts it");
        let again = since_last_input().expect("the system counts it");
        // Input in between makes it smaller; otherwise it only grows.
        assert!(
            again <= first + Duration::from_secs(1),
            "{first:?} then {again:?}"
        );
        assert!(first < Duration::from_secs(10 * 365 * 24 * 60 * 60));
    }
}
