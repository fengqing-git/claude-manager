//! Keeps helper accounts off the sign-in screen.

use std::io;

use windows_sys::Win32::System::Registry::KEY_SET_VALUE;

use crate::windows::registry::{Key, MACHINE};

const USER_LIST: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList";

pub(super) fn hide(name: &str) -> io::Result<()> {
    Key::create(MACHINE, USER_LIST, KEY_SET_VALUE, None)?.set_dword(name, 0)
}

pub(super) fn forget(name: &str) -> io::Result<()> {
    match Key::open(MACHINE, USER_LIST, KEY_SET_VALUE)? {
        Some(key) => key.delete_value(name),
        None => Ok(()),
    }
}
