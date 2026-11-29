#![allow(unsafe_code)]

use std::io;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::watch;
use windows_sys::Win32::System::Services::*;

static STATUS: AtomicUsize = AtomicUsize::new(0);
static CHECKPOINT: AtomicU32 = AtomicU32::new(0);
static STOP: OnceLock<watch::Sender<bool>> = OnceLock::new();

pub fn run() -> io::Result<()> {
    let mut name = super::files::wide(std::ffi::OsStr::new(crate::protocol::SERVICE))?;
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: the table and terminated name remain live for this blocking dispatcher.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

unsafe extern "system" fn main(count: u32, values: *mut *mut u16) {
    #[cfg(feature = "helper-test")]
    if crate::helper_test::forces(&service_arguments(count, values)) {
        crate::helper_test::force();
        super::diagnostics::helper_test_forced(crate::helper_test::MARKER);
    }
    #[cfg(not(feature = "helper-test"))]
    let _ = (count, values);
    let Ok(name) = super::files::wide(std::ffi::OsStr::new(crate::protocol::SERVICE)) else {
        return;
    };
    // SAFETY: fixed name and callback remain valid for this service process.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), null()) };
    if handle.is_null() {
        super::diagnostics::service_failure(&io::Error::last_os_error());
        return;
    }
    STATUS.store(handle as usize, Ordering::Release);
    status(SERVICE_START_PENDING, 0);
    let result = (|| {
        let progress = StartupProgress::begin()?;
        let release = Arc::new(super::InstalledRelease::current()?);
        let executable = std::env::current_exe()?;
        if !release.has_role(&executable, crate::manifest::Role::Service) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "service is not installed",
            ));
        }
        super::service_control::verify_browser_dependency(&release)?;
        super::firewall::browser::prepare_startup(&release)?;
        drop(progress);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()?;
        let (stop, receiver) = watch::channel(false);
        STOP.set(stop)
            .map_err(|_| io::Error::other("service is already initialized"))?;
        status(SERVICE_RUNNING, 0);
        runtime.block_on(super::server::serve(release, receiver))
    })();
    if let Err(error) = &result {
        super::diagnostics::service_failure(error);
    }
    status(SERVICE_STOPPED, if result.is_ok() { 0 } else { 1066 });
}

/// The arguments `StartServiceW` passed, the service name first; bounded and lossy-free.
#[cfg(feature = "helper-test")]
fn service_arguments(count: u32, values: *mut *mut u16) -> Vec<String> {
    if values.is_null() {
        return Vec::new();
    }
    (0..count.min(16) as usize)
        .filter_map(|index| {
            // SAFETY: the SCM passes `count` pointers to terminated strings.
            let value = unsafe { *values.add(index) };
            if value.is_null() {
                return None;
            }
            let mut length = 0;
            // SAFETY: each argument is terminated; the scan stops at the bound.
            while length < 1024 && unsafe { *value.add(length) } != 0 {
                length += 1;
            }
            // SAFETY: the bounded scan established the argument's extent.
            String::from_utf16(unsafe { std::slice::from_raw_parts(value, length) }).ok()
        })
        .collect()
}

unsafe extern "system" fn control(
    code: u32,
    _: u32,
    _: *mut std::ffi::c_void,
    _: *mut std::ffi::c_void,
) -> u32 {
    if code == SERVICE_CONTROL_STOP || code == SERVICE_CONTROL_SHUTDOWN {
        status(SERVICE_STOP_PENDING, 0);
        if let Some(stop) = STOP.get() {
            let _ = stop.send(true);
        }
        return 0;
    }
    if code == SERVICE_CONTROL_INTERROGATE {
        return 0;
    }
    120
}
fn status(state: u32, error: u32) {
    let handle = STATUS.load(Ordering::Acquire) as SERVICE_STATUS_HANDLE;
    if handle.is_null() {
        return;
    }
    let record = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: error,
        dwServiceSpecificExitCode: u32::from(error != 0),
        dwCheckPoint: if state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING {
            CHECKPOINT.fetch_add(1, Ordering::AcqRel) + 1
        } else {
            CHECKPOINT.store(0, Ordering::Release);
            0
        },
        dwWaitHint: if state == SERVICE_STOP_PENDING || state == SERVICE_START_PENDING {
            30_000
        } else {
            0
        },
    };
    // SAFETY: the dispatcher owns the registered status handle for its lifetime.
    unsafe { SetServiceStatus(handle, &record) };
}

struct StartupProgress {
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl StartupProgress {
    fn begin() -> io::Result<Self> {
        let (stop, wait) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("runtime-verification".into())
            .spawn(move || {
                while matches!(
                    wait.recv_timeout(std::time::Duration::from_secs(2)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    status(SERVICE_START_PENDING, 0);
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for StartupProgress {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
