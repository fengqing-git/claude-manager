//! Turning what was found about the Mac and the data folder into checks. Pure, so every
//! outcome is tested with made-up facts.

use std::io;
#[cfg(any(unix, test))]
use std::path::{Path, PathBuf};

use cm_platform::{HypervisorStatus, SecretError};
use cm_proto::{Check, CheckId, CheckOutcome, CheckStatus, PROTOCOL_VERSION, VERSION};

#[cfg(any(unix, test))]
use crate::shortcuts::tilde;

const GIB: u64 = 1024 * 1024 * 1024;
/// Below this much free space accounts may fail to start or grow their disks.
const CRITICAL_FREE: u64 = 10 * GIB;
const LOW_FREE: u64 = 30 * GIB;

pub(super) fn daemon() -> Check {
    Check::new(CheckId::Daemon, CheckStatus::Ok, CheckOutcome::Ok)
        .with_param("version", VERSION)
        .with_param("protocol", PROTOCOL_VERSION)
}

/// A file or folder that only the user may access.
#[cfg(any(unix, test))]
pub(super) struct PrivatePath {
    pub(super) path: PathBuf,
    /// The mode it gets, such as `0o700`.
    pub(super) mode: u32,
    /// Its owner and mode, as found.
    pub(super) found: io::Result<(u32, u32)>,
}

/// The first problem among `paths`, owned by `me`.
#[cfg(any(unix, test))]
pub(super) fn data_dir(paths: &[PrivatePath], me: u32, home: &Path) -> Check {
    let check = |status, outcome| Check::new(CheckId::DataDir, status, outcome);
    for private in paths {
        let path = tilde(&private.path, home);
        match private.found {
            Err(_) => {
                return check(CheckStatus::Error, CheckOutcome::Unreadable)
                    .with_param("path", path);
            }
            Ok((owner, _)) if owner != me => {
                return check(CheckStatus::Error, CheckOutcome::WrongOwner)
                    .with_param("path", path);
            }
            Ok((_, mode)) if mode & 0o077 != 0 => {
                let fix = format!(
                    "chmod {:o} {}",
                    private.mode,
                    quote(&private.path.display().to_string())
                );
                return check(CheckStatus::Error, CheckOutcome::Insecure)
                    .with_param("path", path)
                    .with_param("mode", format!("{:o}", mode & 0o777))
                    .with_fix(fix);
            }
            Ok(_) => {}
        }
    }
    check(CheckStatus::Ok, CheckOutcome::Ok)
}

pub(super) fn disk_space(available: io::Result<u64>) -> Check {
    match available {
        Ok(available) => free_space(CheckId::DiskSpace, available),
        Err(_) => Check::new(
            CheckId::DiskSpace,
            CheckStatus::Warning,
            CheckOutcome::Unknown,
        ),
    }
}

/// How much room is left on a disk that accounts' disks are on.
pub(super) fn free_space(id: CheckId, available: u64) -> Check {
    let (status, outcome) = if available < CRITICAL_FREE {
        (CheckStatus::Error, CheckOutcome::Critical)
    } else if available < LOW_FREE {
        (CheckStatus::Warning, CheckOutcome::Low)
    } else {
        (CheckStatus::Ok, CheckOutcome::Ok)
    };
    Check::new(id, status, outcome).with_param("free", available / GIB)
}

/// Whether FileVault protects the data volume.
pub(super) fn filevault(enabled: Option<bool>) -> Check {
    encryption(CheckId::Filevault, enabled)
}

/// Whether a disk that accounts' disks are on is encrypted; only ever a warning.
pub(super) fn encryption(id: CheckId, enabled: Option<bool>) -> Check {
    let (status, outcome) = match enabled {
        Some(true) => (CheckStatus::Ok, CheckOutcome::Ok),
        Some(false) => (CheckStatus::Warning, CheckOutcome::Off),
        None => (CheckStatus::Info, CheckOutcome::Unknown),
    };
    Check::new(id, status, outcome)
}

pub(super) fn virtualization(hypervisor: &HypervisorStatus) -> Check {
    let (status, outcome) = match hypervisor {
        HypervisorStatus::Ready => (CheckStatus::Ok, CheckOutcome::Ok),
        HypervisorStatus::Unknown(_) => (CheckStatus::Warning, CheckOutcome::Unknown),
        HypervisorStatus::FeatureOff
        | HypervisorStatus::RestartPending
        | HypervisorStatus::NotRunning => (CheckStatus::Error, CheckOutcome::Unavailable),
    };
    Check::new(CheckId::Virtualization, status, outcome)
}

/// [`virtualization`] with the `reason` of `virtualization_unavailable`, which says what
/// would fix it on Windows.
#[cfg(any(windows, test))]
pub(super) fn windows_virtualization(hypervisor: &HypervisorStatus) -> Check {
    let check = virtualization(hypervisor);
    match hypervisor.reason() {
        Some(reason) => check.with_param("reason", reason),
        None => check,
    }
}

/// `None` when the keychain did not answer in time.
pub(super) fn keychain(answer: Option<Result<(), SecretError>>) -> Check {
    let (status, outcome) = match answer {
        Some(Ok(())) => (CheckStatus::Ok, CheckOutcome::Ok),
        Some(Err(SecretError::Denied(_))) => (CheckStatus::Warning, CheckOutcome::Denied),
        Some(Err(_)) => (CheckStatus::Warning, CheckOutcome::Failed),
        None => (CheckStatus::Warning, CheckOutcome::NoAnswer),
    };
    Check::new(CheckId::Keychain, status, outcome)
}

/// The installed base image's version, if any. Missing is normal before the first start.
pub(super) fn linux_image(version: Option<String>) -> Check {
    match version {
        Some(version) => Check::new(CheckId::LinuxImage, CheckStatus::Ok, CheckOutcome::Ok)
            .with_param("version", version),
        None => Check::new(
            CheckId::LinuxImage,
            CheckStatus::Info,
            CheckOutcome::Missing,
        ),
    }
}

/// Quotes `text` for a POSIX shell command line.
#[cfg(any(unix, test))]
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/a";

    fn outcome(check: &Check) -> (CheckStatus, CheckOutcome) {
        assert!(
            check.id.outcomes().contains(&check.outcome),
            "{} can't be {}",
            check.id,
            check.outcome
        );
        (check.status, check.outcome)
    }

    #[test]
    fn data_folders_must_be_private() {
        let me = 501;
        let private = |path: &str, found: io::Result<(u32, u32)>| PrivatePath {
            path: PathBuf::from(path),
            mode: 0o700,
            found,
        };
        let home = Path::new(HOME);
        let fine = [private("/Users/a/data", Ok((me, 0o700)))];
        assert_eq!(
            outcome(&data_dir(&fine, me, home)),
            (CheckStatus::Ok, CheckOutcome::Ok)
        );
        let open = [
            private("/Users/a/data", Ok((me, 0o700))),
            private("/Users/a/data/run", Ok((me, 0o755))),
        ];
        let check = data_dir(&open, me, home);
        assert_eq!(
            outcome(&check),
            (CheckStatus::Error, CheckOutcome::Insecure)
        );
        assert_eq!(check.params["path"], "~/data/run");
        assert_eq!(check.params["mode"], "755");
        assert_eq!(check.fix.as_deref(), Some("chmod 700 '/Users/a/data/run'"));
        let foreign = [private("/Users/a/data", Ok((0, 0o700)))];
        assert_eq!(
            outcome(&data_dir(&foreign, me, home)),
            (CheckStatus::Error, CheckOutcome::WrongOwner)
        );
        let missing = [private(
            "/Users/a/data",
            Err(io::ErrorKind::NotFound.into()),
        )];
        assert_eq!(
            outcome(&data_dir(&missing, me, home)),
            (CheckStatus::Error, CheckOutcome::Unreadable)
        );
        assert_eq!(quote("/a/it's"), r"'/a/it'\''s'");
    }

    #[test]
    fn free_space_thresholds() {
        let cases = [
            (Ok(100 * GIB), CheckStatus::Ok, CheckOutcome::Ok),
            (Ok(30 * GIB), CheckStatus::Ok, CheckOutcome::Ok),
            (Ok(30 * GIB - 1), CheckStatus::Warning, CheckOutcome::Low),
            (Ok(10 * GIB), CheckStatus::Warning, CheckOutcome::Low),
            (Ok(10 * GIB - 1), CheckStatus::Error, CheckOutcome::Critical),
            (
                Err(io::ErrorKind::Other.into()),
                CheckStatus::Warning,
                CheckOutcome::Unknown,
            ),
        ];
        for (available, status, expected) in cases {
            assert_eq!(outcome(&disk_space(available)), (status, expected));
        }
        assert_eq!(disk_space(Ok(25 * GIB + 7)).params["free"], "25");
    }

    #[test]
    fn filevault_and_virtualization() {
        assert_eq!(outcome(&filevault(Some(true))).0, CheckStatus::Ok);
        assert_eq!(
            outcome(&filevault(Some(false))),
            (CheckStatus::Warning, CheckOutcome::Off)
        );
        assert_eq!(outcome(&filevault(None)).0, CheckStatus::Info);
        assert_eq!(
            outcome(&virtualization(&HypervisorStatus::Ready)).0,
            CheckStatus::Ok
        );
        for missing in [
            HypervisorStatus::FeatureOff,
            HypervisorStatus::RestartPending,
            HypervisorStatus::NotRunning,
        ] {
            assert_eq!(
                outcome(&virtualization(&missing)),
                (CheckStatus::Error, CheckOutcome::Unavailable)
            );
        }
        let unknown = HypervisorStatus::Unknown(io::ErrorKind::Other.into());
        assert_eq!(outcome(&virtualization(&unknown)).1, CheckOutcome::Unknown);
        assert!(
            virtualization(&HypervisorStatus::NotRunning)
                .params
                .is_empty()
        );
    }

    #[test]
    fn windows_says_what_would_fix_virtualization() {
        let reason = |status| {
            windows_virtualization(&status)
                .params
                .get("reason")
                .cloned()
        };
        assert_eq!(reason(HypervisorStatus::Ready), None);
        assert_eq!(
            reason(HypervisorStatus::FeatureOff).as_deref(),
            Some("feature_off")
        );
        assert_eq!(
            reason(HypervisorStatus::RestartPending).as_deref(),
            Some("restart_pending")
        );
        assert_eq!(
            reason(HypervisorStatus::NotRunning).as_deref(),
            Some("not_running")
        );
        let unknown = windows_virtualization(&HypervisorStatus::Unknown(io::Error::other("x")));
        assert_eq!(outcome(&unknown).1, CheckOutcome::Unknown);
        assert_eq!(unknown.params["reason"], "unknown");
    }

    #[test]
    fn keychain_and_image_outcomes() {
        assert_eq!(outcome(&keychain(Some(Ok(())))).0, CheckStatus::Ok);
        assert_eq!(outcome(&keychain(None)).1, CheckOutcome::NoAnswer);
        let unreadable = SecretError::Malformed(serde_json::from_str::<()>("x").unwrap_err());
        assert_eq!(
            outcome(&keychain(Some(Err(unreadable)))),
            (CheckStatus::Warning, CheckOutcome::Failed)
        );
        assert_eq!(
            outcome(&linux_image(Some("20261001-1".into()))).0,
            CheckStatus::Ok
        );
        assert_eq!(
            outcome(&linux_image(None)),
            (CheckStatus::Info, CheckOutcome::Missing)
        );
        assert_eq!(outcome(&daemon()).0, CheckStatus::Ok);
    }
}
