#![allow(unsafe_code)]
use crate::CommandError;
use crate::hypervisor::{
    HypervisorStatus, WhpxIrqchipFeatures, WhpxMemoryFeatures, perfmon_readable,
};
use crate::shortcut::registry::Key;
use crate::windows::security::wide;
use std::ffi::{CStr, OsStr, c_void};
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MOD_NOT_FOUND, FreeLibrary, HMODULE,
};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumePathNameW};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub mount_point: PathBuf,
    pub available_bytes: u64,
}
pub fn volume_info(path: &Path) -> io::Result<VolumeInfo> {
    use std::os::windows::ffi::OsStringExt;
    let name = wide(path.as_os_str())?;
    let mut mount = vec![0u16; 32768];
    // SAFETY: name is NUL terminated and mount is a writable buffer of the given length.
    if unsafe { GetVolumePathNameW(name.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut available = 0;
    // SAFETY: mount is NUL terminated; available points to valid output storage.
    if unsafe {
        GetDiskFreeSpaceExW(
            mount.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    mount.truncate(mount.iter().position(|&x| x == 0).unwrap_or(mount.len()));
    Ok(VolumeInfo {
        mount_point: PathBuf::from(std::ffi::OsString::from_wide(&mount)),
        available_bytes: available,
    })
}
/// Whether the Windows Hypervisor Platform is enabled and its hypervisor is running.
pub fn is_hypervisor_supported() -> io::Result<bool> {
    Ok(hypervisor_present()? == Some(true))
}

/// Why the hypervisor is or isn't running. Cheap: it loads a system library and opens a
/// registry key, neither of which needs administrator rights.
pub fn hypervisor_status() -> HypervisorStatus {
    crate::hypervisor::classify(hypervisor_present(), restart_pending)
}

/// Whether Windows has finished servicing that needs a restart, such as turning on a feature.
fn restart_pending() -> io::Result<bool> {
    const REBOOT_PENDING: &str =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending";
    match Key::open(HKEY_LOCAL_MACHINE, REBOOT_PENDING, KEY_QUERY_VALUE) {
        Ok(_) => Ok(true),
        Err(error) => match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_FILE_NOT_FOUND) => Ok(false),
            // Only an existing key can refuse access.
            Some(ERROR_ACCESS_DENIED) => Ok(true),
            _ => Err(error),
        },
    }
}

/// Whether `WHvGetCapability` reports a hypervisor, or `None` when its library is missing.
fn hypervisor_present() -> io::Result<Option<bool>> {
    let Some(platform) = Platform::load()? else {
        return Ok(None);
    };
    // WHvCapabilityCodeHypervisorPresent; the first 32 bits hold `HypervisorPresent`.
    Ok(Some(platform.capability(0)?.is_some_and(
        |(value, written)| written >= 4 && value as u32 != 0,
    )))
}

/// What the bundled QEMU needs to refill guest memory it gave back 2 MiB at a time, or `None`
/// when the library is missing.
pub fn whpx_memory_features() -> io::Result<Option<WhpxMemoryFeatures>> {
    let Some(platform) = Platform::load()? else {
        return Ok(None);
    };
    // WHvCapabilityCodeFeatures, read as QEMU does: a zeroed WHV_CAPABILITY_FEATURES it fills.
    let features = platform.capability(1)?.map_or(0, |(value, _)| value);
    Ok(Some(WhpxMemoryFeatures::new(
        platform.procedure(c"WHvAdviseGpaRange").is_some(),
        features,
    )))
}

/// What decides whether QEMU's APIC can and will run in the hypervisor, or `None` when the
/// library is missing.
pub fn whpx_irqchip_features() -> io::Result<Option<WhpxIrqchipFeatures>> {
    let Some(platform) = Platform::load()? else {
        return Ok(None);
    };
    let features = platform.capability(1)?.map_or(0, |(value, _)| value);
    // WHvCapabilityCodeProcessorPerfmonFeatures, which QEMU reads to tell a modern Windows.
    let perfmon = perfmon_readable(platform.capability(0x1009))?;
    Ok(Some(WhpxIrqchipFeatures::new(
        platform
            .procedure(c"WHvSetVirtualProcessorInterruptControllerState2")
            .is_some(),
        features,
        perfmon,
    )))
}

/// `WinHvPlatform.dll`, from System32 only. It exists only once the optional feature is on, so
/// it is loaded at run time.
struct Platform(HMODULE);

impl Drop for Platform {
    fn drop(&mut self) {
        // SAFETY: this owner holds the module handle LoadLibraryExW returned.
        unsafe { FreeLibrary(self.0) };
    }
}

impl Platform {
    /// `None` when the library is missing.
    fn load() -> io::Result<Option<Self>> {
        let name = wide(OsStr::new("WinHvPlatform.dll"))?;
        // SAFETY: the name is terminated; only System32 is searched, never the current folder.
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(code) if code == ERROR_MOD_NOT_FOUND as i32 => Ok(None),
                _ => Err(error),
            };
        }
        Ok(Some(Self(module)))
    }

    fn procedure(&self, name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
        // SAFETY: the procedure name is NUL terminated and the module stays loaded.
        unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }
    }

    /// The first 64 bits `WHvGetCapability` returns for `code` and how many bytes it wrote, or
    /// `None` when the library lacks the function.
    fn capability(&self, code: i32) -> io::Result<Option<(u64, u32)>> {
        type GetCapability = unsafe extern "system" fn(i32, *mut c_void, u32, *mut u32) -> i32;
        let Some(procedure) = self.procedure(c"WHvGetCapability") else {
            return Ok(None);
        };
        // SAFETY: WHvGetCapability has exactly this documented signature.
        let get_capability = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetCapability>(procedure)
        };
        // Larger than any WHV_CAPABILITY.
        let mut capability = [0u64; 16];
        let mut written = 0;
        // SAFETY: the buffer is as large as the size given; both outputs stay live.
        let status = unsafe {
            get_capability(
                code,
                capability.as_mut_ptr().cast(),
                std::mem::size_of_val(&capability) as u32,
                &mut written,
            )
        };
        if status < 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        Ok(Some((capability[0], written)))
    }
}
pub fn filevault_status(_mount: &Path, _timeout: Duration) -> Result<Option<bool>, CommandError> {
    Ok(None)
}
