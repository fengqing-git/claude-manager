use std::io;

#[cfg(unix)]
pub(super) struct HiddenEcho(nix::sys::termios::Termios);

#[cfg(unix)]
impl HiddenEcho {
    pub(super) fn begin() -> io::Result<Self> {
        use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
        let original = tcgetattr(io::stdin())?;
        let mut hidden = original.clone();
        hidden.local_flags.remove(LocalFlags::ECHO);
        hidden.local_flags.insert(LocalFlags::ECHONL);
        tcsetattr(io::stdin(), SetArg::TCSANOW, &hidden)?;
        Ok(Self(original))
    }
}

#[cfg(unix)]
impl Drop for HiddenEcho {
    fn drop(&mut self) {
        let _ =
            nix::sys::termios::tcsetattr(io::stdin(), nix::sys::termios::SetArg::TCSANOW, &self.0);
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use super::io;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Console::{
        ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
    };

    pub(crate) struct HiddenEcho(HANDLE, u32);

    impl HiddenEcho {
        pub(crate) fn begin() -> io::Result<Self> {
            // SAFETY: The process owns the standard console handle and mode storage.
            let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut original = 0;
            // SAFETY: handle is valid and original points to writable DWORD storage.
            if unsafe { GetConsoleMode(handle, &mut original) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: Only echo is disabled; all other console flags are preserved.
            if unsafe { SetConsoleMode(handle, original & !ENABLE_ECHO_INPUT) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle, original))
        }
    }

    impl Drop for HiddenEcho {
        fn drop(&mut self) {
            // SAFETY: The borrowed process console handle remains live while reading.
            unsafe { SetConsoleMode(self.0, self.1) };
        }
    }
}

#[cfg(windows)]
pub(super) use windows::HiddenEcho;
