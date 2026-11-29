//! Getting the app into an Applications folder, for an app that can't update itself where it
//! runs (a translocated copy, a disk image) or that was refused a start there. The running
//! bundle is copied next to its new place without quarantine (so macOS won't translocate it
//! again), checked, and put in place by the same helper as an update; the copy it came from
//! goes once the new one runs, when that place can be changed at all. A copy already in an
//! Applications folder is opened instead whenever that needs no copying: one macOS still
//! translocates, or one of the same or a newer version (never a downgrade).

use std::path::{Path, PathBuf};
use std::process::Command;

use cm_proto::{ApiError, ErrorCode};

use super::location::{
    APPLICATIONS, Location, SettleKind, destination_in, in_applications, is_writable,
    move_destination,
};
use super::macos::{Prepared, check_same_app, clear_backup, plist_value, remove_dir};
use super::{failed, records_dir};

/// Another app has the name the move would take.
const OTHER_APP: &str = "another app has that name in the Applications folder";
/// Nowhere the app may go can be written.
const NOWHERE: &str = "no Applications folder can be changed";

/// What getting the app into an Applications folder takes, decided before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Plan {
    /// Copy it to this path, replacing an older copy of the same app there.
    Move(PathBuf),
    /// It is in an Applications folder already, run translocated: open it there.
    Reopen(PathBuf),
    /// The same or a newer version is already at this path: open that one.
    Open(PathBuf),
    /// Only the person can do it, for this reason.
    Manual(&'static str),
}

impl Plan {
    pub(super) fn kind(&self) -> SettleKind {
        match self {
            Self::Move(_) => SettleKind::Move,
            Self::Reopen(_) => SettleKind::Reopen,
            Self::Open(_) => SettleKind::Open,
            Self::Manual(_) => SettleKind::Manual,
        }
    }

    /// Where the app goes, or the copy that opens instead of it.
    pub(super) fn destination(&self) -> Option<&Path> {
        match self {
            Self::Move(path) | Self::Open(path) => Some(path),
            Self::Reopen(_) | Self::Manual(_) => None,
        }
    }
}

/// How the move ends once this app quits.
pub(super) enum Settle {
    /// The helper puts a copy in place and opens it.
    Move(Prepared),
    /// This bundle, already in an Applications folder, opens.
    Open(PathBuf),
}

/// For a launch refused outside the Applications folder: into `applications`, or the person's
/// own `~/Applications` when that can't be written (it is made when missing).
pub(super) fn plan_refused(location: &Location, applications: &Path, home: Option<&Path>) -> Plan {
    if location.is_translocated && in_applications(&location.bundle, home) {
        return Plan::Reopen(location.bundle.clone());
    }
    let destination = move_destination(&location.bundle, applications).or_else(|| {
        home.and_then(|home| destination_in(&home.join("Applications"), &location.bundle, true))
    });
    plan_at(location, destination)
}

/// For a running app that can't replace itself where it is: into `applications` only.
pub(super) fn plan_move(location: &Location, applications: &Path) -> Plan {
    plan_at(location, move_destination(&location.bundle, applications))
}

fn plan_at(location: &Location, destination: Option<PathBuf>) -> Plan {
    let Some(destination) = destination else {
        return Plan::Manual(NOWHERE);
    };
    if std::fs::symlink_metadata(&destination).is_err() {
        return Plan::Move(destination);
    }
    let identifier = |bundle: &Path| plist_value(bundle, "CFBundleIdentifier").ok();
    let installed = identifier(&destination);
    if installed.is_none() || installed != identifier(&location.running) {
        return Plan::Manual(OTHER_APP);
    }
    let version = |bundle: &Path| plist_value(bundle, "CFBundleShortVersionString").ok();
    let is_older = match (version(&destination), version(&location.running)) {
        (Some(installed), Some(running)) => is_older(&installed, &running),
        _ => None,
    };
    // What can't be compared isn't replaced either.
    if is_older == Some(true) {
        Plan::Move(destination)
    } else {
        Plan::Open(destination)
    }
}

/// Whether version `a` comes before `b`; `None` when either isn't plain dotted numbers.
pub(super) fn is_older(a: &str, b: &str) -> Option<bool> {
    let parse = |version: &str| {
        version
            .split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()
    };
    Some(parse(a)? < parse(b)?)
}

/// For a running app that can't replace itself where it is (the move dialog).
pub(super) fn prepare() -> Result<Settle, ApiError> {
    let location = Location::current()
        .ok_or_else(|| failed("only an installed Claude Manager.app can move itself"))?;
    let records = records_dir().ok_or_else(|| failed("the data folder is unavailable"))?;
    let plan = plan_move(&location, Path::new(APPLICATIONS));
    let mut settle = carry_out(&location, plan, records)?;
    if let Settle::Move(prepared) = &mut settle {
        prepared.daemon = super::macos::running_daemon()?;
    }
    Ok(settle)
}

/// For a launch that started nothing. A background service that runs anyway belongs to
/// another copy; the gate stops it before a move replaces that copy.
pub(super) fn settle_refused() -> Result<Settle, ApiError> {
    let location = Location::current()
        .ok_or_else(|| failed("only an installed Claude Manager.app can move itself"))?;
    let home = cm_platform::user_home_dir().ok();
    let plan = plan_refused(&location, Path::new(APPLICATIONS), home.as_deref());
    let records = records_dir().ok_or_else(|| failed("the data folder is unavailable"))?;
    carry_out(&location, plan, records)
}

pub(super) fn carry_out(
    location: &Location,
    plan: Plan,
    records: PathBuf,
) -> Result<Settle, ApiError> {
    match plan {
        Plan::Move(destination) => stage(location, &destination, records).map(Settle::Move),
        Plan::Reopen(bundle) | Plan::Open(bundle) => {
            clear_quarantine(&bundle).map_err(|error| {
                move_failed(
                    &location.bundle,
                    error.param("detail").unwrap_or(&error.message),
                )
            })?;
            Ok(Settle::Open(bundle))
        }
        Plan::Manual(reason) => Err(move_failed(&location.bundle, reason)),
    }
}

/// Opens `bundle` once this process has ended (two minutes at most).
pub(super) fn open_after_quit(bundle: &Path) -> Result<(), ApiError> {
    const SCRIPT: &str = "tries=0; while kill -0 \"$1\" 2>/dev/null && [ $tries -lt 600 ]; do \
        tries=$((tries + 1)); sleep 0.2; done; exec /usr/bin/open \"$2\"";
    let pid = std::process::id().to_string();
    let args = [
        std::ffi::OsStr::new("-c"),
        std::ffi::OsStr::new(SCRIPT),
        std::ffi::OsStr::new("reopen"),
        std::ffi::OsStr::new(&pid),
        bundle.as_os_str(),
    ];
    let keep = |key: &std::ffi::OsStr| {
        ["PATH", "HOME", "USER", "LOGNAME", "TMPDIR"]
            .iter()
            .any(|kept| key == *kept)
    };
    cm_platform::spawn_detached(Path::new("/bin/sh"), &args, keep)
        .map(|_| ())
        .map_err(|error| failed(&format!("could not reopen the app: {error}")))
}

/// Copies the running app next to `destination` and checks the copy.
pub(super) fn stage(
    location: &Location,
    destination: &Path,
    records: PathBuf,
) -> Result<Prepared, ApiError> {
    let failure = |detail: &str| move_failed(&location.bundle, detail);
    let (Some(folder), Some(name)) = (destination.parent(), destination.file_name()) else {
        return Err(failure("the Applications folder has no usable path"));
    };
    if destination.exists() {
        let identifier = |bundle: &Path| plist_value(bundle, "CFBundleIdentifier").ok();
        if identifier(destination).is_none()
            || identifier(destination) != identifier(&location.running)
        {
            return Err(failure(OTHER_APP));
        }
    }
    if !folder.exists() {
        std::fs::create_dir(folder)
            .map_err(|error| failure(&format!("can't make the Applications folder: {error}")))?;
    }
    let backup = folder.join(format!(".{}.previous", name.to_string_lossy()));
    clear_backup(&backup).map_err(|error| {
        failure(&format!(
            "an earlier copy of the app ({}) is in the way and can't be removed: {error}",
            backup.display()
        ))
    })?;
    let staging = folder.join(format!(
        ".{}.update-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    remove_dir(&staging);
    std::fs::create_dir(&staging)
        .map_err(|error| failure(&format!("can't write in the Applications folder: {error}")))?;
    let staged = staging.join(name);
    let copied = copy(&location.running, &staged)
        .and_then(|()| check_same_app(&staged, &location.running))
        .and_then(|()| plist_value(&staged, "CFBundleShortVersionString"));
    let version = match copied {
        Ok(version) => version,
        Err(error) => {
            remove_dir(&staging);
            return Err(failure(error.param("detail").unwrap_or(&error.message)));
        }
    };
    let can_retire =
        location.bundle != destination && location.bundle.parent().is_some_and(is_writable);
    Ok(Prepared {
        current: destination.to_owned(),
        staged,
        backup,
        fallback: location.bundle.clone(),
        retire: can_retire.then(|| location.bundle.clone()),
        records,
        version,
        daemon: None,
    })
}

/// A full copy, signatures and all, minus the quarantine that makes macOS translocate it
/// (`ditto --noqtn` keeps it on plain copies).
fn copy(from: &Path, to: &Path) -> Result<(), ApiError> {
    run(
        "copy the app",
        Command::new("/usr/bin/ditto").arg(from).arg(to),
    )?;
    run(
        "copy the app",
        Command::new("/usr/bin/xattr")
            .args(["-d", "-r", "com.apple.quarantine"])
            .arg(to),
    )
}

/// Takes the quarantine off `bundle` so it opens in place; a copy of someone else's that
/// carries none needs nothing.
fn clear_quarantine(bundle: &Path) -> Result<(), ApiError> {
    let cleared = run(
        "take the quarantine off the app",
        Command::new("/usr/bin/xattr")
            .args(["-d", "-r", "com.apple.quarantine"])
            .arg(bundle),
    );
    if cleared.is_err() && !has_quarantine(bundle) {
        return Ok(());
    }
    cleared
}

pub(super) fn has_quarantine(bundle: &Path) -> bool {
    cm_platform::std_child_output(
        Command::new("/usr/bin/xattr")
            .args(["-r", "-p", "com.apple.quarantine"])
            .arg(bundle),
    )
    .is_ok_and(|output| !output.stdout.is_empty())
}

fn run(what: &str, command: &mut Command) -> Result<(), ApiError> {
    let output = cm_platform::std_child_output(command)
        .map_err(|error| failed(&format!("could not {what}: {error}")))?;
    if output.status.success() {
        return Ok(());
    }
    Err(failed(&format!(
        "could not {what}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

pub(super) fn move_failed(bundle: &Path, detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::AppMoveFailed,
        format!("the app could not move to the Applications folder: {detail}"),
    )
    .with_param("detail", detail)
    .with_param("path", bundle.display())
}

#[cfg(test)]
#[path = "relocate_tests.rs"]
mod tests;
