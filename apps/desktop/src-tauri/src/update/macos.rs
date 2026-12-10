//! macOS: the update is a zip of `Claude Manager.app`, or a patch to the installed bundle
//! (`macos_patch`). It is unpacked (or built from the installed bundle) next to the bundle on
//! disk (the original of a translocated copy; same volume, so the swap is a rename), checked
//! (`codesign --verify --deep --strict`, the running app's own signing requirement unless it
//! is signed ad hoc, the same bundle identifier, the expected version), and swapped in by a
//! detached helper once this app and the daemon have quit. The old bundle stays until the new
//! one reports that it runs, and comes back if it doesn't.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use cm_proto::{ApiError, UpdateFile};

use super::location::{APPLICATIONS, Location, read_only, refuses_changes};
use super::{Staging, failed, invalid, macos_patch, records_dir};

const SWAP: &str = include_str!("swap.sh");
const OPENER: &str = "/usr/bin/open";
/// How long the helper waits for each old process to quit, and for the new app to report
/// that it runs.
const WAIT_SECONDS: u32 = 120;
const MARKER: &str = "launched";
const LOG: &str = "swap.log";

/// A checked new bundle, ready to replace the one at `current`.
#[derive(Debug)]
pub(super) struct Prepared {
    pub(super) current: PathBuf,
    pub(super) staged: PathBuf,
    pub(super) backup: PathBuf,
    /// Opened when the new bundle can't be put in place or doesn't start.
    pub(super) fallback: PathBuf,
    /// Removed once the new bundle runs: the copy it was moved from.
    pub(super) retire: Option<PathBuf>,
    pub(super) records: PathBuf,
    pub(super) version: String,
    /// The running daemon, read before it is asked to stop: its program is inside the bundle.
    pub(super) daemon: Option<u32>,
}

pub(super) fn prepare(file: &UpdateFile) -> Result<Prepared, Staging> {
    let location = Location::current().ok_or_else(|| {
        Staging::Other(failed(
            "only an installed Claude Manager.app can update itself",
        ))
    })?;
    let records =
        records_dir().ok_or_else(|| Staging::Other(failed("the data folder is unavailable")))?;
    let path = Path::new(&file.path);
    let mut prepared = match &file.patch_from {
        Some(from) => stage_patch(path, from, &location.bundle, &file.version, records)?,
        None => stage(path, &location.bundle, &file.version, records).map_err(Staging::Other)?,
    };
    match running_daemon() {
        Ok(daemon) => prepared.daemon = daemon,
        Err(error) => {
            prepared.discard();
            return Err(Staging::Other(error));
        }
    }
    Ok(prepared)
}

/// The running daemon, read before it is asked to stop: its program is inside the bundle.
pub(super) fn running_daemon() -> Result<Option<u32>, ApiError> {
    let paths =
        cm_platform::Paths::from_env().map_err(|_| failed("the data folder is unavailable"))?;
    Ok(std::fs::read_to_string(paths.pid_file())
        .ok()
        .and_then(|text| text.trim().parse().ok()))
}

/// Unpacks `zip` next to `current` and checks the bundle inside.
pub(super) fn stage(
    zip: &Path,
    current: &Path,
    version: &str,
    records: PathBuf,
) -> Result<Prepared, ApiError> {
    let (staging, staged, backup) = make_staging(current)?;
    let checked = unpack(zip, &staging).and_then(|()| check(&staged, current, version));
    if let Err(error) = checked {
        remove_dir(&staging);
        return Err(error);
    }
    Ok(Prepared::new(current, staged, backup, records, version))
}

/// Builds the new bundle next to `current` from it and `patch` (made against version `from`),
/// and checks it as an unpacked one. A failure from there on is [`Staging::Patch`]: the whole
/// release may still install.
pub(super) fn stage_patch(
    patch: &Path,
    from: &str,
    current: &Path,
    version: &str,
    records: PathBuf,
) -> Result<Prepared, Staging> {
    let (staging, staged, backup) = make_staging(current).map_err(Staging::Other)?;
    let checked = macos_patch::apply(patch, from, current, &staged, version)
        .and_then(|()| check(&staged, current, version));
    if let Err(error) = checked {
        remove_dir(&staging);
        return Err(Staging::Patch(error));
    }
    Ok(Prepared::new(current, staged, backup, records, version))
}

/// An empty folder next to `current` for the new bundle, and the path the old one moves to;
/// returns that folder, the new bundle's path in it, and the backup's.
fn make_staging(current: &Path) -> Result<(PathBuf, PathBuf, PathBuf), ApiError> {
    let parent = current
        .parent()
        .ok_or_else(|| failed("the app has no folder"))?;
    let name = current
        .file_name()
        .ok_or_else(|| failed("the app has no name"))?;
    let staging = parent.join(format!(
        ".{}.update-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    remove_dir(&staging);
    std::fs::create_dir(&staging).map_err(|error| {
        if refuses_changes(&error) {
            read_only(current, Path::new(APPLICATIONS), &error)
        } else {
            failed(&format!("can't write next to the app: {error}"))
        }
    })?;
    let backup = parent.join(format!(".{}.previous", name.to_string_lossy()));
    if let Err(error) = clear_backup(&backup) {
        remove_dir(&staging);
        return Err(failed(&format!(
            "an earlier copy of the app ({}) is in the way and can't be removed: {error}",
            backup.display()
        )));
    }
    let staged = staging.join(name);
    Ok((staging, staged, backup))
}

impl Prepared {
    fn new(
        current: &Path,
        staged: PathBuf,
        backup: PathBuf,
        records: PathBuf,
        version: &str,
    ) -> Self {
        Self {
            current: current.to_owned(),
            staged,
            backup,
            fallback: current.to_owned(),
            retire: None,
            records,
            version: version.to_owned(),
            daemon: None,
        }
    }

    /// Starts the helper that swaps the bundles after this app and the daemon quit.
    pub(super) fn hand_over(self) -> Result<(), ApiError> {
        let mut pids = vec![std::process::id()];
        pids.extend(self.daemon);
        self.hand_over_with(&pids, OsStr::new(OPENER), WAIT_SECONDS)
    }

    /// Removes the unpacked bundle when the update does not go ahead.
    pub(super) fn discard(self) {
        if let Some(staging) = self.staged.parent() {
            remove_dir(staging);
        }
    }

    /// The helper waits for every one of `pids` to end, then opens the new app with `opener`.
    pub(super) fn hand_over_with(
        self,
        pids: &[u32],
        opener: &OsStr,
        wait_seconds: u32,
    ) -> Result<(), ApiError> {
        cm_platform::create_private_dir(&self.records)
            .map_err(|error| failed(&format!("can't keep the update's records: {error}")))?;
        let marker = self.records.join(MARKER);
        let _ = std::fs::remove_file(&marker);
        let pids = pids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let wait = wait_seconds.to_string();
        let log = self.records.join(LOG);
        let retire = self
            .retire
            .as_deref()
            .map_or(OsStr::new(""), Path::as_os_str);
        let args: [&OsStr; 14] = [
            OsStr::new("-c"),
            OsStr::new(SWAP),
            OsStr::new("swap"),
            OsStr::new(&pids),
            self.current.as_os_str(),
            self.staged.as_os_str(),
            self.backup.as_os_str(),
            marker.as_os_str(),
            OsStr::new(&self.version),
            opener,
            OsStr::new(&wait),
            log.as_os_str(),
            self.fallback.as_os_str(),
            retire,
        ];
        let keep = |key: &OsStr| {
            ["PATH", "HOME", "USER", "LOGNAME", "TMPDIR"]
                .iter()
                .any(|kept| key == *kept)
        };
        if let Err(error) = cm_platform::spawn_detached(Path::new("/bin/sh"), &args, keep) {
            self.discard();
            return Err(failed(&format!("could not start the installer: {error}")));
        }
        Ok(())
    }
}

/// Writes this app's version where a waiting swap helper looks for it.
pub(super) fn report_launched() {
    let Some(records) = records_dir() else {
        return;
    };
    if !records.is_dir() {
        return;
    }
    let temporary = records.join(format!(".{MARKER}.{}", std::process::id()));
    let written = std::fs::write(&temporary, cm_proto::VERSION)
        .and_then(|()| std::fs::rename(&temporary, records.join(MARKER)));
    if let Err(error) = written {
        tracing::warn!(%error, "could not report that the updated app runs");
    }
}

fn unpack(zip: &Path, into: &Path) -> Result<(), ApiError> {
    // Checked here instead of by Gatekeeper: a quarantined bundle would run translocated again.
    let output = cm_platform::std_child_output(
        Command::new("/usr/bin/ditto")
            .args(["-x", "-k", "--noqtn"])
            .arg(zip)
            .arg(into),
    )
    .map_err(|error| failed(&format!("could not unpack the update: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(invalid("the update could not be unpacked"))
    }
}

/// The unpacked bundle must be intact, the same app, and the version it claims.
fn check(staged: &Path, current: &Path, version: &str) -> Result<(), ApiError> {
    if !staged.join("Contents/Info.plist").is_file() {
        return Err(invalid("the update holds no Claude Manager.app"));
    }
    check_same_app(staged, current)?;
    if plist_value(staged, "CFBundleShortVersionString")? != version {
        return Err(invalid(
            "the new app is not the version that was downloaded",
        ));
    }
    Ok(())
}

/// `staged`'s signature verifies, meets `current`'s requirement, and names the same app.
pub(super) fn check_same_app(staged: &Path, current: &Path) -> Result<(), ApiError> {
    let output = cm_platform::std_child_output(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(staged),
    )
    .map_err(|error| failed(&format!("could not check the signature: {error}")))?;
    if !output.status.success() {
        return Err(invalid("the new app's signature does not verify"));
    }
    if let Some(requirement) = signing_requirement(current)?
        && !satisfies(staged, &requirement)?
    {
        return Err(invalid("the new app is not signed by the same certificate"));
    }
    let identifier = plist_value(staged, "CFBundleIdentifier")?;
    if identifier != plist_value(current, "CFBundleIdentifier")? {
        return Err(invalid("the update is another app"));
    }
    Ok(())
}

/// Whether `bundle`'s signature verifies and meets `requirement` (inline, `=…`).
fn satisfies(bundle: &Path, requirement: &str) -> Result<bool, ApiError> {
    let output = cm_platform::std_child_output(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict", "-R", requirement])
            .arg(bundle),
    )
    .map_err(|error| failed(&format!("could not check the signature: {error}")))?;
    Ok(output.status.success())
}

/// What a bundle's signature requires of the code that replaces it: its designated requirement,
/// or nothing when it is signed ad hoc (that requirement names one build's hash only).
fn signing_requirement(bundle: &Path) -> Result<Option<String>, ApiError> {
    let output = cm_platform::std_child_output(
        Command::new("/usr/bin/codesign")
            .args(["--display", "--requirements", "-"])
            .arg(bundle),
    )
    .map_err(|error| failed(&format!("could not read the app's signature: {error}")))?;
    if !output.status.success() {
        return Err(failed("could not read the app's signature"));
    }
    designated_requirement(&String::from_utf8_lossy(&output.stdout))
        .map_err(|()| failed("the app's signature has no designated requirement"))
}

/// The requirement in `codesign --display --requirements -` output, as `-R` takes it inline.
fn designated_requirement(text: &str) -> Result<Option<String>, ()> {
    // Ad hoc signatures print their implicit requirement as a comment: `# designated => cdhash …`.
    let requirement = text
        .lines()
        .map(|line| line.trim().trim_start_matches("# "))
        .find_map(|line| line.strip_prefix("designated => "))
        .ok_or(())?;
    if requirement.starts_with("cdhash ") {
        return Ok(None);
    }
    Ok(Some(format!("={requirement}")))
}

pub(super) fn plist_value(bundle: &Path, key: &str) -> Result<String, ApiError> {
    let output = cm_platform::std_child_output(
        Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(bundle.join("Contents/Info.plist")),
    )
    .map_err(|error| failed(&format!("could not read the app's information: {error}")))?;
    if !output.status.success() {
        return Err(invalid("the app's information is unreadable"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Removes what an earlier swap left at `backup`. Anything still there would make the helper
/// move the app into it rather than aside, and restoring would then put that folder in place.
pub(super) fn clear_backup(backup: &Path) -> std::io::Result<()> {
    let removed = match std::fs::symlink_metadata(backup) {
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(backup),
        Ok(_) => std::fs::remove_file(backup),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    removed?;
    match std::fs::symlink_metadata(backup) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(std::io::Error::other("it is still there")),
    }
}

/// Removes an update folder, read-only parts of a new bundle included.
pub(super) fn remove_dir(path: &Path) {
    if let Err(error) = cm_patch::remove_all(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), %error, "could not remove an update folder");
    }
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "macos_signer_tests.rs"]
mod signer_tests;
