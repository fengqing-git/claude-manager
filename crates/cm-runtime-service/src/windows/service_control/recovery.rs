use std::io;

use windows_sys::Win32::Foundation::TRUE;
use windows_sys::Win32::System::Services::*;

use super::ServiceHandle;
use crate::service_policy::{FAILURE_RESET_SECONDS, RESTART_DELAYS_MS};

/// Has the SCM start the service again when its process ends without a stop, and when it stops
/// with an error code, as `dispatcher` reports any failure; a stop someone asked for stays a
/// stop. The handle needs `SERVICE_CHANGE_CONFIG`, and `SERVICE_START` for the restarts.
pub(super) fn ensure(service: &ServiceHandle) -> io::Result<()> {
    let mut actions = RESTART_DELAYS_MS.map(|delay| SC_ACTION {
        Type: SC_ACTION_RESTART,
        Delay: delay,
    });
    // Empty strings clear a reboot message or command set before; the actions use neither.
    let (mut message, mut command) = ([0u16], [0u16]);
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: FAILURE_RESET_SECONDS,
        lpRebootMsg: message.as_mut_ptr(),
        lpCommand: command.as_mut_ptr(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    // SAFETY: the structure and the buffers it points to outlive the call, which only reads them.
    if unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            (&failure as *const SERVICE_FAILURE_ACTIONSW).cast(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let flag = SERVICE_FAILURE_ACTIONS_FLAG {
        fFailureActionsOnNonCrashFailures: TRUE,
    };
    // SAFETY: the flag outlives the call, which only reads it.
    if unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS_FLAG,
            (&flag as *const SERVICE_FAILURE_ACTIONS_FLAG).cast(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
