//! The Application log source the service reports under, so `Get-WinEvent -ProviderName`
//! finds its events. The message file is the one .NET Framework registers for every source
//! of its own; it shows each event's text as written.

use std::io;

use windows_sys::Win32::System::Registry::{KEY_SET_VALUE, REG_EXPAND_SZ};

use super::registry::{Key, MACHINE, delete_key};

const MESSAGES: &str = r"%SystemRoot%\Microsoft.NET\Framework64\v4.0.30319\EventLogMessages.dll";
/// Error, warning and information events.
const TYPES: u32 = 7;

fn path() -> String {
    format!(
        r"SYSTEM\CurrentControlSet\Services\EventLog\Application\{}",
        crate::protocol::SERVICE
    )
}

pub(super) fn register() -> io::Result<()> {
    let key = Key::create(MACHINE, &path(), KEY_SET_VALUE, None)?;
    key.set_string("EventMessageFile", MESSAGES, REG_EXPAND_SZ)?;
    key.set_dword("TypesSupported", TYPES)
}

pub(super) fn unregister() -> io::Result<()> {
    delete_key(MACHINE, &path())
}
