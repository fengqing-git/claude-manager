#![allow(unsafe_code)]

use std::io;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::StationsAndDesktops::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};

use super::{container::Sid, files, identity, permissions::Descriptor};

static CREATE: Mutex<()> = Mutex::new(());

pub(super) fn with_stable_station<T>(operation: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let _serial = CREATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    operation()
}

pub(super) struct Desktop {
    station: HWINSTA,
    desktop: HDESK,
    name: Vec<u16>,
}

// SAFETY: these private handles are retained only to keep the child's desktop alive.
unsafe impl Send for Desktop {}

impl Desktop {
    pub(super) fn new(logon: &Sid) -> io::Result<Self> {
        let mut session = u32::MAX;
        // SAFETY: the service queries its own process and supplies a valid output.
        if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if session != 0 {
            return Err(io::Error::other(
                "Linux desktop requires service session zero",
            ));
        }
        let sid = identity::sid_text(logon.pointer())?;
        let descriptor = Descriptor::parse(&format!(
            "O:SYG:SYD:P(A;;GA;;;SY)(A;;GA;;;{sid})S:(ML;;NW;;;LW)"
        ))?;
        let attributes = descriptor.attributes();
        let station_name = format!("CM.Linux.{}", uuid::Uuid::new_v4());
        let station_text = files::wide(std::ffi::OsStr::new(&station_name))?;
        let desktop_text = files::wide(std::ffi::OsStr::new("default"))?;
        let name = files::wide(std::ffi::OsStr::new(&format!("{station_name}\\default")))?;
        let _serial = CREATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: the service saves its existing process-wide station before the short switch.
        let original = unsafe { GetProcessWindowStation() };
        if original.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the current thread keeps this desktop reference during the guarded switch.
        let original_desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
        if original_desktop.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: create-only prevents opening another process's object with the same name.
        let station =
            unsafe { CreateWindowStationW(station_text.as_ptr(), 1, 0x000f_037f, &attributes) };
        if station.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut result = Self {
            station,
            desktop: null_mut(),
            name,
        };
        // SAFETY: the station is private, owned and held throughout desktop creation.
        if unsafe { SetProcessWindowStation(station) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let restore = Restore {
            station: original,
            desktop: original_desktop,
        };
        // SAFETY: both strings and the private security descriptor remain live during creation.
        result.desktop = unsafe {
            CreateDesktopW(
                desktop_text.as_ptr(),
                null(),
                null(),
                0,
                0x000f_01ff,
                &attributes,
            )
        };
        let error = result.desktop.is_null().then(io::Error::last_os_error);
        drop(restore);
        if let Some(error) = error {
            return Err(error);
        }
        Ok(result)
    }

    pub(super) fn name(&self) -> *mut u16 {
        self.name.as_ptr().cast_mut()
    }
}

struct Restore {
    station: HWINSTA,
    desktop: HDESK,
}
impl Drop for Restore {
    fn drop(&mut self) {
        // SAFETY: the saved station remains owned by the service and must be restored.
        if unsafe { SetProcessWindowStation(self.station) } == 0 {
            std::process::abort();
        }
        // SAFETY: CreateDesktop may associate the caller thread with its new desktop.
        if unsafe { GetThreadDesktop(GetCurrentThreadId()) } != self.desktop
            && unsafe { SetThreadDesktop(self.desktop) } == 0
        {
            std::process::abort();
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: service threads never attach to this desktop; the child owns its own references.
        unsafe {
            if !self.desktop.is_null() {
                CloseDesktop(self.desktop);
            }
            CloseWindowStation(self.station);
        }
    }
}
