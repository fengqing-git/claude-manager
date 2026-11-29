//! Windows: the update is the NSIS setup program (`scripts/windows/installer.nsi`). While this
//! app still runs, it asks for administrator rights and starts the setup program in its update
//! mode (`/UPDATE`), which shows its own progress window, waits for the app to quit, and records
//! how the update ended in `<install>\installer\update-status.txt`. A declined prompt changes
//! nothing. A detached PowerShell started as the person (`windows_helper.ps1`) waits for that
//! record, copies it to `<data>\app-update\result.txt`, and opens the app again, which then shows
//! the outcome once (`outcome`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use cm_model::Language;
use cm_platform::ElevatedStart;
use cm_proto::{ApiError, UpdateFile};

use super::handover::{self, Helper};
use super::{failed, records_dir};

/// The setup program's record of the last update, inside the installation folder.
pub(super) const STATUS: &str = r"installer\update-status.txt";

pub(super) struct Prepared {
    setup: PathBuf,
    app: PathBuf,
    status: PathBuf,
    records: PathBuf,
    version: String,
    attempt: String,
}

pub(super) fn prepare(file: &UpdateFile) -> Result<Prepared, ApiError> {
    let setup = PathBuf::from(&file.path);
    let is_program = setup
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        && setup.is_file();
    if !is_program {
        return Err(failed("the downloaded update is not a setup program"));
    }
    let app = installed_app()?;
    let install = app
        .parent()
        .ok_or_else(|| failed("the app has no folder"))?;
    let records = records_dir().ok_or_else(|| failed("the data folder is unavailable"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    Ok(Prepared {
        status: install.join(STATUS),
        setup,
        app,
        records,
        version: file.version.clone(),
        attempt: handover::attempt_id(nanos, std::process::id()),
    })
}

/// This program, as Windows spells its folder for people.
pub(super) fn installed_app() -> Result<PathBuf, ApiError> {
    let app = std::env::current_exe()
        .map_err(|error| failed(&format!("the app's program is unknown: {error}")))?;
    Ok(cm_platform::without_verbatim_prefix(&app))
}

impl Prepared {
    pub(super) fn version(&self) -> &str {
        &self.version
    }

    /// Asks for administrator rights and starts the setup program. Blocks while Windows asks;
    /// `owner` (a window handle, or 0) brings the prompt to the front.
    pub(super) fn start_installer(
        &self,
        language: Language,
        owner: isize,
    ) -> Result<u32, ApiError> {
        let parameters = handover::installer_parameters(language, &self.attempt);
        match cm_platform::start_elevated(&self.setup, OsStr::new(&parameters), owner) {
            Ok(ElevatedStart::Started { process_id }) => Ok(process_id),
            Ok(ElevatedStart::Declined) => Err(failed("administrator rights were not granted")
                .with_param("reason", "elevation_declined")),
            Err(error) => Err(failed(&format!(
                "could not start the setup program: {error}"
            ))),
        }
    }

    /// Starts the helper that waits for the setup program and opens the app again.
    pub(super) fn hand_over(&self, installer: u32) -> Result<(), ApiError> {
        cm_platform::create_private_dir(&self.records)
            .map_err(|error| failed(&format!("can't keep the update's records: {error}")))?;
        let script = handover::helper_script(&Helper {
            records: &self.records,
            app: &self.app,
            status: &self.status,
            attempt: &self.attempt,
            version: &self.version,
            installer,
        });
        let encoded = handover::encoded(&script);
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let powershell = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let args: [&OsStr; 8] = [
            OsStr::new("-NoProfile"),
            OsStr::new("-NonInteractive"),
            OsStr::new("-WindowStyle"),
            OsStr::new("Hidden"),
            OsStr::new("-ExecutionPolicy"),
            OsStr::new("Bypass"),
            OsStr::new("-EncodedCommand"),
            OsStr::new(&encoded),
        ];
        // Without a console of its own, Windows PowerShell quits before running the helper.
        cm_platform::spawn_hidden_console(&powershell, &args, |_| true)
            .map_err(|error| failed(&format!("could not start the update helper: {error}")))?;
        Ok(())
    }
}
