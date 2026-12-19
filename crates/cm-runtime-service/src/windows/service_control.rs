#![allow(unsafe_code)]

use std::io;
use std::mem::size_of;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Services::*;

use super::{InstalledRelease, files};
use crate::manifest::Role;
use crate::protocol::SERVICE;
use crate::service_policy::{SERVICE_CONFIG_BYTES, is_service_command};

mod recovery;

struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        // SAFETY: only successful SCM handle-returning APIs create this owner.
        unsafe { CloseServiceHandle(self.0) };
    }
}

struct ServiceConfig(Vec<usize>);
impl ServiceConfig {
    fn query(service: &ServiceHandle) -> io::Result<Self> {
        let mut buffer = vec![0usize; SERVICE_CONFIG_BYTES / size_of::<usize>()];
        let mut needed = 0;
        // SAFETY: the aligned buffer has exactly the documented maximum configuration size.
        if unsafe {
            QueryServiceConfigW(
                service.0,
                buffer.as_mut_ptr().cast(),
                SERVICE_CONFIG_BYTES as u32,
                &mut needed,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(buffer))
    }

    fn get(&self) -> &QUERY_SERVICE_CONFIGW {
        // SAFETY: a successful query initialized this aligned structure and its strings.
        unsafe { &*self.0.as_ptr().cast::<QUERY_SERVICE_CONFIGW>() }
    }

    /// The SCM starts exactly this command, so no process handle to the LocalSystem service is needed.
    fn runs(&self, executable: &Path) -> io::Result<bool> {
        let config = self.get();
        let account = string(config.lpServiceStartName)?;
        Ok(config.dwServiceType == SERVICE_WIN32_OWN_PROCESS
            && (account == "LocalSystem" || account == r"NT AUTHORITY\SYSTEM")
            && is_service_command(
                &string(config.lpBinaryPathName)?,
                &executable.to_string_lossy(),
            ))
    }
}

fn manager(access: u32) -> io::Result<ServiceHandle> {
    // SAFETY: null names select the local active SCM database.
    let handle = unsafe { OpenSCManagerW(null(), null(), access) };
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(ServiceHandle(handle))
    }
}

pub(super) fn verify_server(pid: u32, release: &InstalledRelease) -> io::Result<()> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let name = files::wide(std::ffi::OsStr::new(SERVICE))?;
    // SAFETY: local SCM and the fixed terminated service name are valid.
    let handle = unsafe {
        OpenServiceW(
            scm.0,
            name.as_ptr(),
            SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
        )
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let service = ServiceHandle(handle);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: status has the exact declared output size.
    if unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if status.dwProcessId != pid
        || status.dwCurrentState != SERVICE_RUNNING
        || status.dwServiceType != SERVICE_WIN32_OWN_PROCESS
    {
        return Err(denied());
    }
    let executable = release.member_path(Role::Service).ok_or_else(denied)?;
    let config = ServiceConfig::query(&service)?;
    if !config.runs(&executable)? {
        return Err(denied());
    }
    Ok(())
}

fn string(value: *const u16) -> io::Result<String> {
    if value.is_null() {
        return Err(denied());
    }
    let mut length = 0;
    // SAFETY: callers use terminated strings inside a live SCM-allocated output buffer.
    while length < 4096 && unsafe { *value.add(length) } != 0 {
        length += 1;
    }
    if length == 4096 {
        return Err(denied());
    }
    // SAFETY: the bounded scan established the initialized string extent.
    String::from_utf16(unsafe { std::slice::from_raw_parts(value, length) })
        .map_err(io::Error::other)
}

pub fn install(release: &InstalledRelease) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    if !release.has_role(&executable, Role::Service) {
        return Err(denied());
    }
    super::event_source::register()?;
    let scm = manager(SC_MANAGER_CREATE_SERVICE | SC_MANAGER_CONNECT)?;
    let name = files::wide(std::ffi::OsStr::new(SERVICE))?;
    let command = files::wide(std::ffi::OsStr::new(&format!(
        "\"{}\" --service",
        executable.display()
    )))?;
    // SAFETY: the executable came from this immutable signed release; null account means LocalSystem.
    let handle = unsafe {
        CreateServiceW(
            scm.0,
            name.as_ptr(),
            name.as_ptr(),
            SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG | SERVICE_START | SERVICE_CHANGE_CONFIG,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            command.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        )
    };
    let service = if handle.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(1073) {
            return Err(error);
        }
        // SAFETY: only the same fixed service may be reused, after checking its complete command.
        let existing = unsafe {
            OpenServiceW(
                scm.0,
                name.as_ptr(),
                SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_CHANGE_CONFIG,
            )
        };
        if existing.is_null() {
            return Err(io::Error::last_os_error());
        }
        let service = ServiceHandle(existing);
        let config = ServiceConfig::query(&service)?;
        if config.get().dwStartType != SERVICE_AUTO_START || !config.runs(&executable)? {
            return Err(denied());
        }
        service
    } else {
        ServiceHandle(handle)
    };
    // Without it a failed service stays stopped until Windows restarts: worth a line in
    // runtime-install.log, not a failed installation.
    if let Err(error) = recovery::ensure(&service) {
        eprintln!("the runtime service will not restart itself after a failure: {error}");
    }
    // SAFETY: this verified service takes no caller-controlled parameters.
    if unsafe { StartServiceW(service.0, 0, null()) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_SERVICE_ALREADY_RUNNING) {
            return Err(error);
        }
    }
    let pid = wait_until_running(&service, INSTALL_START_WAIT)?;
    verify_server(pid, release)
}

/// How long installing waits for the service to start: it verifies the whole release first.
const INSTALL_START_WAIT: std::time::Duration = std::time::Duration::from_secs(180);
/// How long a start that the daemon asks for waits, while an account waits to start.
const START_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Starts the installed service after it stopped, and waits until it runs. Windows restarts it
/// by itself only after a failure, so one stopped on purpose leaves no pipe until the next
/// boot. Only administrators and LocalSystem may start it: `install` keeps the default
/// security descriptor, which gives other users query rights alone, so for them this fails
/// with `PermissionDenied` before anything is tried.
pub fn start_service() -> io::Result<()> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let name = files::wide(std::ffi::OsStr::new(SERVICE))?;
    // SAFETY: local SCM and the fixed terminated service name are valid.
    let handle =
        unsafe { OpenServiceW(scm.0, name.as_ptr(), SERVICE_START | SERVICE_QUERY_STATUS) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let service = ServiceHandle(handle);
    // SAFETY: the fixed service takes no caller-controlled parameters.
    if unsafe { StartServiceW(service.0, 0, null()) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_SERVICE_ALREADY_RUNNING) {
            return Err(error);
        }
    }
    wait_until_running(&service, START_WAIT)?;
    Ok(())
}

/// The process id of `service` once it runs. It needs `SERVICE_QUERY_STATUS`.
fn wait_until_running(service: &ServiceHandle, wait: std::time::Duration) -> io::Result<u32> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        // SAFETY: the service handle is live and status has the exact declared output size.
        if unsafe {
            QueryServiceStatusEx(
                service.0,
                SC_STATUS_PROCESS_INFO,
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if status.dwCurrentState == SERVICE_RUNNING {
            return Ok(status.dwProcessId);
        }
        if status.dwCurrentState == SERVICE_STOPPED {
            return Err(io::Error::other(format!(
                "runtime service stopped during startup (Win32 {}, service {})",
                status.dwWin32ExitCode, status.dwServiceSpecificExitCode,
            )));
        }
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "runtime service startup timed out",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the pipe server is not the installed LocalSystem service",
    )
}

pub fn uninstall(release: &InstalledRelease) -> io::Result<()> {
    if !release.has_role(&std::env::current_exe()?, Role::Service) {
        return Err(denied());
    }
    remove_service()
}

/// Stops and deletes the fixed runtime service and the network policy it owns.
pub(super) fn remove_service() -> io::Result<()> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let name = files::wide(std::ffi::OsStr::new(SERVICE))?;
    // SAFETY: this opens only the fixed locally installed service.
    let handle = unsafe {
        OpenServiceW(
            scm.0,
            name.as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS | 0x0001_0000,
        )
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let service = ServiceHandle(handle);
    let mut record = SERVICE_STATUS::default();
    // SAFETY: output record has its required size and the service handle grants query access.
    if unsafe { QueryServiceStatus(service.0, &mut record) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // A start the SCM began, at boot or to bring a failed service back, takes no stop until it
    // is over: wait for it as long as `install` would.
    let started = std::time::Instant::now() + std::time::Duration::from_secs(180);
    while record.dwCurrentState == SERVICE_START_PENDING {
        if std::time::Instant::now() >= started {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "service did not finish starting",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        // SAFETY: same owned service handle and sized output.
        if unsafe { QueryServiceStatus(service.0, &mut record) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if record.dwCurrentState != SERVICE_STOPPED {
        // SAFETY: only our fixed service receives the stop request.
        if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut record) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while record.dwCurrentState != SERVICE_STOPPED {
            if std::time::Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "service did not stop",
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            // SAFETY: same owned service handle and sized output.
            if unsafe { QueryServiceStatus(service.0, &mut record) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    super::firewall::remove_owned()?;
    // SAFETY: service is fully stopped and its owned policy has been removed.
    if unsafe { DeleteService(service.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // The event log source stays: updates install the service again right away, and the
    // uninstaller removes it last, after `remove_linux_helpers` has written its events.
    Ok(())
}

/// Removes the Linux helper accounts when Claude Manager is uninstalled; updates keep them.
/// The runtime service must already be gone (or stopped and marked for deletion, which a
/// handle still open elsewhere leaves it), so no guest can be starting. The event log source
/// goes last, whatever happened to the helpers, so their events are written under it.
pub fn remove_linux_helpers(release: &InstalledRelease) -> io::Result<super::Removed> {
    if !release.has_role(&std::env::current_exe()?, Role::Service) {
        return Err(denied());
    }
    if !is_service_removed()? {
        return Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            "remove the runtime service first",
        ));
    }
    let removed = super::s4u::remove_helpers();
    let unregistered = super::event_source::unregister();
    let mut removed = removed?;
    removed.is_event_source_kept = unregistered.is_err();
    Ok(removed)
}

const ERROR_SERVICE_ALREADY_RUNNING: i32 = 1056;
const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
const ERROR_SERVICE_MARKED_FOR_DELETE: i32 = 1072;

fn is_service_removed() -> io::Result<bool> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let name = files::wide(std::ffi::OsStr::new(SERVICE))?;
    // SAFETY: this opens only the fixed service; nothing is changed through the handle.
    let handle = unsafe {
        OpenServiceW(
            scm.0,
            name.as_ptr(),
            SERVICE_QUERY_STATUS | SERVICE_CHANGE_CONFIG,
        )
    };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(ERROR_SERVICE_DOES_NOT_EXIST | ERROR_SERVICE_MARKED_FOR_DELETE) => Ok(true),
            _ => Err(error),
        };
    }
    let service = ServiceHandle(handle);
    let mut record = SERVICE_STATUS::default();
    // SAFETY: output record has its required size and the handle grants query access.
    if unsafe { QueryServiceStatus(service.0, &mut record) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: every field says "no change", so this only reports whether the service is
    // marked for deletion.
    let changed = unsafe {
        ChangeServiceConfigW(
            service.0,
            SERVICE_NO_CHANGE,
            SERVICE_NO_CHANGE,
            SERVICE_NO_CHANGE,
            null(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
            null(),
        )
    };
    if changed != 0 {
        return Ok(false);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(ERROR_SERVICE_MARKED_FOR_DELETE) => Ok(record.dwCurrentState == SERVICE_STOPPED),
        _ => Err(error),
    }
}

pub fn verify(release: &InstalledRelease) -> io::Result<()> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let name = files::wide(std::ffi::OsStr::new(SERVICE))?;
    // SAFETY: fixed local service name, read-only query access.
    let handle = unsafe { OpenServiceW(scm.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let service = ServiceHandle(handle);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: output matches the requested structure size.
    if unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    verify_server(status.dwProcessId, release)
}
