//! Windows: the update is the NSIS setup program (`scripts/windows/installer.nsi`). While this
//! app still runs, it asks for administrator rights and starts the setup program in its update
//! mode (`/UPDATE`), which shows its own progress window, waits for the app to quit, and records
//! how the update ended in `<install>\installer\update-status.txt`. A declined prompt changes
//! nothing. A detached PowerShell started as the person (`windows_helper.ps1`) waits for that
//! record, copies it to `<data>\app-update\result.txt`, and opens the app again, which then shows
//! the outcome once (`outcome`). A patch is such a setup program too; the app waits for it to
//! stage its files before it quits (`windows_patch`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cm_model::Language;
use cm_platform::{ElevatedProcess, ElevatedStart};
use cm_proto::{ApiError, UpdateFile};

use super::handover::{self, Helper};
use super::windows_patch::{self, Progress};
use super::{failed, outcome, records_dir};

/// How often the app reads the record while a patch stages its files.
const STAGING_POLL: Duration = Duration::from_millis(250);
/// Far longer than checking and writing a patch's files takes (seconds); after this the app
/// hands over anyway and the setup program finishes on its own.
const STAGING_WAIT: Duration = Duration::from_secs(10 * 60);

/// The setup program's record of the last update, inside the installation folder.
pub(super) const STATUS: &str = r"installer\update-status.txt";

pub(super) struct Prepared {
    setup: PathBuf,
    app: PathBuf,
    status: PathBuf,
    records: PathBuf,
    version: String,
    attempt: String,
    /// The version a patch applies to; `None` for the whole release.
    patch_from: Option<String>,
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
        patch_from: file.patch_from.clone(),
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

    pub(super) fn is_patch(&self) -> bool {
        self.patch_from.is_some()
    }

    pub(super) fn records(&self) -> &Path {
        &self.records
    }

    pub(super) fn attempt(&self) -> &str {
        &self.attempt
    }

    /// Asks for administrator rights and starts the setup program. Blocks while Windows asks;
    /// `owner` (a window handle, or 0) brings the prompt to the front.
    pub(super) fn start_installer(
        &self,
        language: Language,
        owner: isize,
    ) -> Result<ElevatedProcess, ApiError> {
        let parameters = handover::installer_parameters(language, &self.attempt);
        match cm_platform::start_elevated(&self.setup, OsStr::new(&parameters), owner) {
            Ok(ElevatedStart::Started(process)) => Ok(process),
            Ok(ElevatedStart::Declined) => Err(failed("administrator rights were not granted")
                .with_param("reason", "elevation_declined")),
            Err(error) => Err(failed(&format!(
                "could not start the setup program: {error}"
            ))),
        }
    }

    /// A patch's setup program: waits until it has staged the new files, or said why not.
    /// `Waiting` after [`STAGING_WAIT`].
    pub(super) async fn wait_until_staged(&self, installer: &ElevatedProcess) -> Progress {
        let deadline = tokio::time::Instant::now() + STAGING_WAIT;
        loop {
            // Read before asking whether it ended, so a record written just before the end counts.
            let record = outcome::read_record(&self.status);
            let has_ended = installer.has_ended().unwrap_or(false);
            let progress = windows_patch::progress(record, &self.attempt, has_ended);
            if progress != Progress::Waiting || tokio::time::Instant::now() >= deadline {
                return progress;
            }
            tokio::time::sleep(STAGING_POLL).await;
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
        cm_platform::spawn_hidden_console(&powershell, &args, handover::is_helper_variable)
            .map_err(|error| failed(&format!("could not start the update helper: {error}")))?;
        Ok(())
    }
}
