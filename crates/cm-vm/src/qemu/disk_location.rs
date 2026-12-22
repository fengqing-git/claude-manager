//! The folder the Windows runtime service is told about when an account's files are not in the
//! data folder.

use std::io;
use std::path::Path;

use uuid::Uuid;

use crate::VmError;

/// The `reason` of a service from before disk locations, which only reinstalling replaces.
const WINDOWS_RUNTIME_SERVICE_OUTDATED: &str = "windows_runtime_service_outdated";

/// The disk location of the account whose files are in `folder`: `<location>/<id>`, or `None` for
/// `vm`, the folder every account has in the data folder. The service finds that one by itself,
/// and its request stays the same as before there were locations.
pub(super) fn of(account: Uuid, folder: &Path) -> Result<Option<String>, VmError> {
    let unknown = || VmError::InvalidSpec("the account's files are in an unknown folder".into());
    let name = folder.file_name().ok_or_else(unknown)?;
    if name == "vm" {
        return Ok(None);
    }
    if name != account.to_string().as_str() {
        return Err(unknown());
    }
    folder
        .parent()
        .and_then(Path::to_str)
        .map(|location| Some(location.to_owned()))
        .ok_or_else(unknown)
}

/// Why the service gave no answer to a start. One from before disk locations hangs up on a
/// request that names one, which says nothing about the disk.
pub(super) fn unanswered(error: io::Error, names_location: bool) -> VmError {
    let hung_up = matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
    ) || matches!(error.raw_os_error(), Some(109 | 232 | 233));
    if names_location && hung_up {
        tracing::warn!(%error, "the runtime service hung up on a start that names a disk location");
        return VmError::RuntimeRejected {
            stage: "Linux disk location without an answer, as an older service does",
            reason: Some(WINDOWS_RUNTIME_SERVICE_OUTDATED),
        };
    }
    VmError::io("starting isolated QEMU")(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_account_outside_the_data_folder_names_a_location() {
        let account = Uuid::from_u128(7);
        let instances = Path::new("/data/instances").join(account.to_string());
        assert_eq!(of(account, &instances.join("vm")).unwrap(), None);
        let location = Path::new("/disks/Claude Manager Linux");
        assert_eq!(
            of(account, &location.join(account.to_string())).unwrap(),
            Some("/disks/Claude Manager Linux".to_owned())
        );
    }

    #[test]
    fn files_in_any_other_folder_are_not_started() {
        let account = Uuid::from_u128(7);
        for folder in [
            "/".into(),
            "/disks/Claude Manager Linux".into(),
            format!("/disks/Claude Manager Linux/{}", Uuid::from_u128(8)),
            format!("/disks/Claude Manager Linux/.moving-{account}"),
            format!("/disks/Claude Manager Linux/{account}/copy"),
            format!("/disks/Claude Manager Linux/{}", account.simple()),
        ] {
            assert!(
                matches!(
                    of(account, Path::new(&folder)),
                    Err(VmError::InvalidSpec(_))
                ),
                "{folder}"
            );
        }
    }

    #[test]
    fn a_service_from_before_locations_asks_for_reinstalling_and_never_blames_the_disk() {
        let hang_ups = || {
            [
                io::Error::from(io::ErrorKind::UnexpectedEof),
                io::Error::from(io::ErrorKind::BrokenPipe),
                io::Error::from_raw_os_error(233),
            ]
        };
        for error in hang_ups() {
            let error = unanswered(error, true);
            assert_eq!(error.reason(), Some("windows_runtime_service_outdated"));
        }
        // The same without a location, or anything else going wrong, stays as it was.
        for error in hang_ups() {
            let error = unanswered(error, false);
            assert!(matches!(
                error,
                VmError::Io {
                    context: "starting isolated QEMU",
                    ..
                }
            ));
            assert_eq!(error.reason(), None);
        }
        for kind in [io::ErrorKind::TimedOut, io::ErrorKind::InvalidData] {
            assert_eq!(unanswered(io::Error::from(kind), true).reason(), None);
        }
    }
}
