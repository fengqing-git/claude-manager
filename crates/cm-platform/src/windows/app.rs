use crate::CommandError;

#[derive(Debug, thiserror::Error)]
pub enum OpenAppError {
    #[error("{0:?} is not an application identifier")]
    InvalidBundleId(String),
    #[error(transparent)]
    Command(#[from] CommandError),
    #[error("open exited with status {0:?}")]
    Failed(Option<i32>),
    #[error("Windows cannot activate a macOS bundle identifier")]
    Unsupported,
}
pub fn open_app(_bundle_id: &str) -> Result<(), OpenAppError> {
    Err(OpenAppError::Unsupported)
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
