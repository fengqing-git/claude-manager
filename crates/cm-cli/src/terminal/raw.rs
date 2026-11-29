use std::io;

use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

/// Keystrokes pass through unprocessed while this is held; the terminal is restored when it
/// is dropped.
pub(crate) struct RawMode {
    _private: (),
}

impl RawMode {
    pub(crate) fn enable() -> io::Result<Self> {
        #[cfg(windows)]
        super::console_windows::enter();
        let enabled = enable_raw_mode();
        #[cfg(windows)]
        if enabled.is_err() {
            super::console_windows::leave();
        }
        enabled.map(|()| Self { _private: () })
    }

    /// Sets raw mode again, for example after the shell reset the terminal while this program
    /// was stopped.
    pub(crate) fn reapply(&self) -> io::Result<()> {
        disable_raw_mode()?;
        enable_raw_mode()
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        // Nothing more can be done if the terminal is gone.
        let _ = disable_raw_mode();
        #[cfg(windows)]
        super::console_windows::leave();
    }
}

/// A panic must not leave the terminal in raw mode.
pub(crate) fn restore_terminal_on_panic() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        #[cfg(windows)]
        super::console_windows::leave();
        default_hook(info);
    }));
}
