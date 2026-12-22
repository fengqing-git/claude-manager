//! What a person is told about a disk that qualifies: whether it can be unplugged, whether
//! BitLocker encrypts it, and whether others use this computer.
#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io;
use std::mem::offset_of;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;
use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::core::{HSTRING, w};
use windows_sys::Win32::Storage::FileSystem::{
    BusType1394, BusTypeMmc, BusTypeSd, BusTypeUsb, FILE_SHARE_READ, FILE_SHARE_WRITE,
    STORAGE_BUS_TYPE,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    IOCTL_STORAGE_GET_HOTPLUG_INFO, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_HOTPLUG_INFO, STORAGE_PROPERTY_QUERY,
};

use super::system::Disk;
use super::{windows_rules, within};
use crate::windows::security::current_sid;

/// The shell answers at once, unless something it asks hangs.
const SHELL_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether a disk can be unplugged, and whether it is encrypted.
pub(super) fn notices(disk: &Disk) -> (bool, Option<bool>) {
    let root = disk.mount_point.to_string_lossy();
    let letter = root.trim_end_matches('\\');
    let is_startup_disk =
        crate::system_drive().is_ok_and(|drive| drive.eq_ignore_ascii_case(letter));
    let is_external = !is_startup_disk
        && is_external(letter).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not ask how a disk is connected");
            false
        });
    (is_external, is_encrypted(&disk.mount_point))
}

/// Whether other people who use this computer can read a disk past its folders' permissions, as
/// anyone signed in can on one that can be unplugged.
pub(super) fn is_open_to_others(_disk: &Disk, is_external: bool) -> bool {
    is_external && has_other_users()
}

/// Whether other people have signed in to this computer, or may have: a warning too many does
/// less harm than one that is missing.
pub(super) fn has_other_users() -> bool {
    let found = current_sid().and_then(|me| {
        let profiles = crate::home::profiles()?;
        Ok(profiles
            .iter()
            .any(|profile| windows_rules::is_someone_else(profile, &me)))
    });
    found.unwrap_or_else(|error| {
        tracing::warn!(%error, "could not see who else uses this computer");
        true
    })
}

/// Whether the disk behind a drive letter such as `D:` can be unplugged.
pub(super) fn is_external(letter: &str) -> io::Result<bool> {
    let disk = OpenOptions::new()
        // These questions need no access to the disk, which only administrators get.
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(format!(r"\\.\{letter}"))?;
    // All zeros is the plain question for the disk's description.
    let question = [0; size_of::<STORAGE_PROPERTY_QUERY>()];
    let mut description = [0; size_of::<STORAGE_DEVICE_DESCRIPTOR>()];
    ask(
        &disk,
        IOCTL_STORAGE_QUERY_PROPERTY,
        &question,
        &mut description,
    )?;
    let bus = description[offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType)..]
        .first_chunk()
        .map(|bytes| STORAGE_BUS_TYPE::from_le_bytes(*bytes));
    if bus.is_some_and(|bus| [BusTypeUsb, BusType1394, BusTypeSd, BusTypeMmc].contains(&bus)) {
        return Ok(true);
    }
    // A disk connected by Thunderbolt is on the same bus as the built-in ones.
    let mut hotplug = [0; size_of::<STORAGE_HOTPLUG_INFO>()];
    ask(&disk, IOCTL_STORAGE_GET_HOTPLUG_INFO, &[], &mut hotplug)?;
    Ok(hotplug[offset_of!(STORAGE_HOTPLUG_INFO, DeviceHotplug)] != 0)
}

/// Puts a question to a device; what it leaves out of `answer` stays as it was.
fn ask(device: &File, code: u32, question: &[u8], answer: &mut [u8]) -> io::Result<()> {
    let mut written = 0;
    // SAFETY: the handle is live, and both buffers are as long as stated and outlive the call.
    let is_answered = unsafe {
        DeviceIoControl(
            device.as_raw_handle(),
            code,
            question.as_ptr().cast(),
            question.len() as u32,
            answer.as_mut_ptr().cast(),
            answer.len() as u32,
            &mut written,
            null_mut(),
        )
    };
    if is_answered == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Whether BitLocker encrypts the drive with the root `D:\`; `None` when Windows does not say.
pub(super) fn is_encrypted(root: &Path) -> Option<bool> {
    let root = HSTRING::from(root);
    // The shell wants its thread set up in a way that other users of the thread may not expect.
    let state = within(SHELL_TIMEOUT, move || protection(&root));
    match state {
        Some(Ok(state)) => windows_rules::is_encrypted(state),
        Some(Err(error)) => {
            tracing::debug!(%error, "Windows did not say whether a drive is encrypted");
            None
        }
        None => {
            tracing::warn!("Windows took too long to say whether a drive is encrypted");
            None
        }
    }
}

/// What Explorer goes by to draw a drive's lock. Everything documented is for administrators.
fn protection(root: &HSTRING) -> windows::core::Result<i32> {
    // SAFETY: this thread is new, and a success is balanced below.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let read = || {
        let mut key = PROPERTYKEY::default();
        // SAFETY: the name is terminated and the key is writable.
        unsafe { PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut key) }?;
        // SAFETY: the root is terminated, and COM is ready on this thread.
        let drive: IShellItem2 = unsafe { SHCreateItemFromParsingName(root, None) }?;
        // SAFETY: the item and the key are live.
        unsafe { drive.GetInt32(&key) }
    };
    let state = read();
    // SAFETY: balances the successful CoInitializeEx, and the item is gone already.
    unsafe { CoUninitialize() };
    state
}
