use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;

use crate::app_launch::{AppLaunch, IN_BACKGROUND_FLAG, app_beside};
use crate::spawn::spawn_with_environment;
use crate::windows::user_environment::user_environment;

#[derive(Debug, thiserror::Error)]
pub enum OpenAppError {
    #[error("the app's program is not beside this one")]
    NotFound,
    #[error("could not read the person's environment")]
    Environment(#[source] io::Error),
    #[error("could not start the app")]
    Start(#[source] io::Error),
}

/// Starts the app beside this program with the person's whole environment, of which this
/// program may have only a part. An app that runs already takes over from the new one: with
/// [`AppLaunch::InFront`] it shows its window, otherwise it does nothing. Blocking.
pub fn open_app(_app_id: &str, launch: AppLaunch) -> Result<(), OpenAppError> {
    let program = app_program().ok_or(OpenAppError::NotFound)?;
    let mut environment = user_environment().map_err(OpenAppError::Environment)?;
    if !crate::is_installed_app() {
        environment.extend(std::env::vars_os().filter(|(name, _)| is_own_setting(name)));
    }
    let flag: &[&OsStr] = match launch {
        AppLaunch::InFront => &[],
        AppLaunch::InBackground => &[OsStr::new(IN_BACKGROUND_FLAG)],
    };
    spawn_with_environment(&program, flag, environment).map_err(OpenAppError::Start)?;
    Ok(())
}

fn app_program() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|daemon| app_beside(&daemon))
        .or_else(|| app_beside(&installed_app_dir()?.join("cm-daemon.exe")))
}

/// The development settings (`CM_HOME` and the like), which lead the app to this very daemon.
fn is_own_setting(name: &OsString) -> bool {
    name.to_string_lossy()
        .get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("CM_"))
}

/// The folder the administrator installer put Claude Manager in, from its uninstall record,
/// when that names a plain folder on a drive.
pub fn installed_app_dir() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_SZ,
    };
    const UNINSTALL_RECORD: &str =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager";
    let record = crate::shortcut::registry::Key::open(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_RECORD,
        KEY_READ | KEY_WOW64_64KEY,
    )
    .ok()?;
    let location = record.value("InstallLocation").ok()??;
    if location.kind != REG_SZ {
        return None;
    }
    let text = location.text().ok()?;
    crate::path_list::install_location(&text).map(std::path::PathBuf::from)
}
