//! Starting applications outside this process's job, so they outlive the connection.

#![allow(unsafe_code)]

use std::path::Path;

use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_CONSOLE, CREATE_NEW_PROCESS_GROUP, CreateProcessW,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Shell::{
    AO_NONE, ApplicationActivationManager, IApplicationActivationManager,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::{command_line, error, wide};
use crate::platform::{LaunchRequest, PlatformError};

pub(super) fn launch(request: &LaunchRequest) -> Result<u32, PlatformError> {
    let app = request.app.trim();
    if is_user_model_id(app) {
        activate_package(app, &request.arguments)
    } else {
        create_process(app, &request.arguments)
    }
}

/// Store apps are started by their AppUserModelID, `PackageFamilyName!AppId`.
fn is_user_model_id(app: &str) -> bool {
    app.contains('!') && !app.contains(['\\', '/', ':'])
}

fn activate_package(app: &str, arguments: &[String]) -> Result<u32, PlatformError> {
    let arguments = command_line::join(arguments)?;
    // SAFETY: creates the system's activation manager; COM is initialized on this thread.
    let manager: IApplicationActivationManager =
        unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER) }
            .map_err(|error| error::failed("reaching the app activation service", &error))?;
    // SAFETY: both strings live through the call. The system starts the app itself, so it
    // is never in our job.
    unsafe { manager.ActivateApplication(&HSTRING::from(app), &HSTRING::from(arguments), AO_NONE) }
        .map_err(|error| error::failed(&format!("starting {app}"), &error))
}

fn create_process(app: &str, arguments: &[String]) -> Result<u32, PlatformError> {
    let line = command_line::build(app, arguments)?;
    // Apps often expect to start in their own folder, as they do from Explorer.
    let directory = Path::new(app)
        .is_absolute()
        .then(|| Path::new(app).parent())
        .flatten()
        .map(|parent| wide::to_wide(&parent.to_string_lossy()));
    // CREATE_NEW_CONSOLE: console programs get a window of their own instead of the
    // hidden console this process may have.
    let flags = CREATE_NEW_PROCESS_GROUP | CREATE_NEW_CONSOLE;
    match spawn(
        &line,
        directory.as_deref(),
        flags | CREATE_BREAKAWAY_FROM_JOB,
    ) {
        // Our job does not allow breaking away: the app will close with the connection.
        Err(failure) if failure.code() == E_ACCESSDENIED => {
            tracing::warn!(
                "this process's job does not allow breakaway; the app will end with the connection"
            );
            spawn(&line, directory.as_deref(), flags)
        }
        other => other,
    }
    .map_err(|failure| {
        let code = failure.code();
        if code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult() {
            PlatformError::NotFound(format!("the program {app}"))
        } else {
            error::failed(&format!("starting {app}"), &failure)
        }
    })
}

fn spawn(
    line: &str,
    directory: Option<&[u16]>,
    flags: PROCESS_CREATION_FLAGS,
) -> windows::core::Result<u32> {
    // CreateProcessW may write to the command line, so it gets a fresh copy each time.
    let mut line = wide::to_wide(line);
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    let directory = directory.map_or(PCWSTR::null(), |directory| PCWSTR(directory.as_ptr()));
    // SAFETY: every pointer is to a NUL-terminated buffer or struct that outlives the call;
    // no handles are inherited, so our stdio pipes stay ours.
    unsafe {
        CreateProcessW(
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            None,
            directory,
            &startup,
            &mut process,
        )
    }?;
    // SAFETY: both handles came from CreateProcessW and are closed once; the child keeps
    // running on its own.
    unsafe {
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
    }
    Ok(process.dwProcessId)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_store_app_ids_from_paths() {
        assert!(is_user_model_id(
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        ));
        assert!(!is_user_model_id(r"C:\Tools\app!.exe"));
        assert!(!is_user_model_id("notepad"));
    }
}
