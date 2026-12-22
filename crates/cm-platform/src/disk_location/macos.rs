//! The Mac's part: APFS on this computer's own disks, built in or not.
#![allow(unsafe_code)]

use std::ffi::{c_int, c_void};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use nix::unistd::{AccessFlags, access, geteuid};

use super::{DiskFolderRefusal, cloud, not_writable};
use crate::folder::{classify, is_on_missing_volume, kernel_path};
use crate::machine::{diskutil_flag, diskutil_info};
use crate::overrides::{is_inside_app_bundle, program_path};
use crate::volumes::{MountedVolume, volume_of, volume_space};

/// Where macOS puts people's home folders.
const HOMES: &str = "/Users";
/// The ids below are the system's own.
const FIRST_PERSON: u32 = 501;
/// The longest location in bytes. The system takes paths up to 1023, and an account's folder and
/// files go below.
const MAX_LOCATION: usize = 900;
/// `diskutil` answers in a fraction of a second; a disk that hangs must not hold up the rest.
const DISKUTIL_TIMEOUT: Duration = Duration::from_secs(10);

/// Finds the volume an open folder is on; tests put another in its place.
pub(super) type Volumes<'a> = &'a dyn Fn(&File) -> io::Result<MountedVolume>;

/// A chosen folder on a disk that can hold accounts' disks.
pub(super) struct Folder {
    /// As the system spells it.
    pub path: PathBuf,
    pub disk: Disk,
}

/// The disk a folder is on.
pub(super) struct Disk {
    pub mount_point: PathBuf,
    /// Spelled for people.
    pub file_system: String,
    pub available_bytes: u64,
    device: String,
    ignores_ownership: bool,
}

impl From<MountedVolume> for Disk {
    fn from(volume: MountedVolume) -> Self {
        Self {
            file_system: file_system_name(&volume.file_system),
            mount_point: volume.mount_point,
            available_bytes: volume.available_bytes,
            device: volume.device,
            ignores_ownership: volume.ignores_ownership,
        }
    }
}

pub(super) fn volume(folder: &File) -> io::Result<MountedVolume> {
    volume_of(folder)
}

/// The disk `folder` is on, which may be any. Nothing is opened: that could make macOS ask the
/// person.
pub(super) fn disk(folder: &Path) -> io::Result<Disk> {
    if !folder.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    volume_space(folder).map(Disk::from)
}

pub(super) fn open(chosen: &Path, volumes: Volumes<'_>) -> Result<Folder, DiskFolderRefusal> {
    let refuse = |error| refused(chosen, error);
    if !chosen.is_absolute() {
        return Err(DiskFolderRefusal::NotLocalPath {
            path: chosen.to_owned(),
        });
    }
    let is_plain = |path: &Path| {
        path.to_str()
            .is_some_and(|text| !text.chars().any(char::is_control))
    };
    if !is_plain(chosen) {
        return Err(DiskFolderRefusal::UnusableName {
            path: chosen.to_owned(),
        });
    }
    if cloud::is_in_synced_place(chosen) {
        return Err(DiskFolderRefusal::Cloud {
            path: chosen.to_owned(),
        });
    }
    // Opening it can make macOS ask the person, for nothing when its disk won't do anyway.
    if let Ok(volume) = volume_space(chosen) {
        judge(&volume)?;
    }
    let folder = open_folder(chosen).map_err(refuse)?;
    let volume = volumes(&folder).map_err(refuse)?;
    judge(&volume)?;
    let path = kernel_path(&folder).map_err(refuse)?;
    if !is_plain(&path) {
        return Err(DiskFolderRefusal::UnusableName { path });
    }
    if is_on_missing_volume(&path) {
        return Err(DiskFolderRefusal::DiskMissing { path });
    }
    cloud::check(&path)?;
    Ok(Folder {
        path,
        disk: volume.into(),
    })
}

/// Whether a volume can hold accounts' disks: sparse files far over 4 GiB, whole again after a
/// power cut.
fn judge(volume: &MountedVolume) -> Result<(), DiskFolderRefusal> {
    let path = volume.mount_point.clone();
    if !volume.is_local {
        return Err(DiskFolderRefusal::Network { path });
    }
    if volume.file_system != "apfs" {
        return Err(DiskFolderRefusal::FileSystem {
            path,
            file_system: file_system_name(&volume.file_system),
        });
    }
    if volume.is_read_only {
        // The sealed half of the startup disk, whose other half can be written.
        return Err(if path == Path::new("/") {
            DiskFolderRefusal::NotWritable { path }
        } else {
            DiskFolderRefusal::ReadOnly { path }
        });
    }
    Ok(())
}

fn file_system_name(kernel_name: &str) -> String {
    let name = match kernel_name {
        "apfs" => "APFS",
        "hfs" => "HFS+",
        "exfat" => "exFAT",
        "msdos" => "FAT",
        // Other makers' drivers have names of their own around it.
        other if other.to_ascii_lowercase().contains("ntfs") => "NTFS",
        other => other,
    };
    name.to_owned()
}

/// Opens the folder at `path`, unless a link is anywhere along it.
pub(super) fn open_folder(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY | libc::O_CLOEXEC)
        .open(path)
}

/// Fails unless the file or folder is this user's.
pub(super) fn check_owner(file: &File) -> io::Result<()> {
    if file.metadata()?.uid() == geteuid().as_raw() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it belongs to another user",
        ))
    }
}

/// Refuses a location whose files would have longer paths than the system takes.
pub(super) fn check_path(root: &Path) -> Result<(), DiskFolderRefusal> {
    if root.as_os_str().len() <= MAX_LOCATION {
        Ok(())
    } else {
        Err(DiskFolderRefusal::PathTooLong {
            path: root.to_owned(),
        })
    }
}

/// Whether a folder can be made in `folder`.
pub(super) fn check_writable(folder: &Path) -> Result<(), DiskFolderRefusal> {
    let Err(error) = access(folder, AccessFlags::W_OK | AccessFlags::X_OK) else {
        return Ok(());
    };
    // macOS answers for these as it does for what it keeps from the app.
    if is_locked(folder) {
        return Err(DiskFolderRefusal::NotWritable {
            path: folder.to_owned(),
        });
    }
    Err(not_writable(refused(folder, error.into())))
}

/// Whether `folder` is locked, as the Finder does it.
fn is_locked(folder: &Path) -> bool {
    use std::os::macos::fs::MetadataExt;
    let locks = libc::UF_IMMUTABLE | libc::SF_IMMUTABLE;
    fs::symlink_metadata(folder).is_ok_and(|metadata| metadata.st_flags() & locks != 0)
}

pub(super) fn refused(path: &Path, error: io::Error) -> DiskFolderRefusal {
    match error.raw_os_error() {
        Some(libc::ELOOP) => DiskFolderRefusal::Link {
            path: first_link(path).unwrap_or_else(|| path.to_owned()),
        },
        Some(libc::ENAMETOOLONG) => DiskFolderRefusal::PathTooLong {
            path: path.to_owned(),
        },
        Some(libc::EROFS) => DiskFolderRefusal::ReadOnly {
            path: path.to_owned(),
        },
        _ => classify(path, error).into(),
    }
}

fn first_link(path: &Path) -> Option<PathBuf> {
    let mut at = PathBuf::new();
    path.components().find_map(|part| {
        at.push(part);
        fs::symlink_metadata(&at)
            .is_ok_and(|metadata| metadata.is_symlink())
            .then(|| at.clone())
    })
}

/// Closes a location to everyone but its owner. Its mode alone would not do: a folder can hand
/// down an access list to what is made in it.
pub(super) fn protect(root: &Path) -> io::Result<()> {
    let folder = open_folder(root)?;
    check_owner(&folder)?;
    folder.set_permissions(Permissions::from_mode(0o700))?;
    remove_access_list(&folder)
}

unsafe extern "C" {
    fn acl_init(count: c_int) -> *mut c_void;
    fn acl_set_fd(fd: c_int, acl: *mut c_void) -> c_int;
    fn acl_free(object: *mut c_void) -> c_int;
}

fn remove_access_list(file: &File) -> io::Result<()> {
    // SAFETY: the call takes no pointer and returns an allocation or null.
    let empty = unsafe { acl_init(0) };
    if empty.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor is open and `empty` is a valid list without entries.
    let result = match unsafe { acl_set_fd(file.as_raw_fd(), empty) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    };
    // SAFETY: `acl_init` allocated the list, and nothing uses it any more.
    unsafe { acl_free(empty) };
    result
}

/// Whether a disk can be unplugged, and whether it is encrypted.
pub(super) fn notices(disk: &Disk) -> (bool, Option<bool>) {
    let facts = diskutil_info(Path::new(&disk.device), DISKUTIL_TIMEOUT).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not ask what kind of disk a folder is on");
        None
    });
    let flag = |name| diskutil_flag(facts.as_deref()?, name);
    let startup = volume_space(Path::new("/")).ok();
    let is_external = is_external(
        disk,
        startup.as_ref().map(|volume| volume.device.as_str()),
        flag("RemovableMediaOrExternalDevice"),
    );
    (is_external, flag("FileVault"))
}

/// Whether other people who use this Mac can read a disk past its folders' permissions.
pub(super) fn is_open_to_others(disk: &Disk, _is_external: bool) -> bool {
    disk.ignores_ownership && has_other_homes(Path::new(HOMES), geteuid().as_raw())
}

/// Whether anyone but `user` has a home folder in `homes`, or may have: a warning too many does
/// less harm than one that is missing.
fn has_other_homes(homes: &Path, user: u32) -> bool {
    let search = || -> io::Result<bool> {
        for entry in fs::read_dir(homes)? {
            let metadata = entry?.metadata()?;
            if metadata.is_dir() && metadata.uid() >= FIRST_PERSON && metadata.uid() != user {
                return Ok(true);
            }
        }
        Ok(false)
    };
    search().unwrap_or_else(|error| {
        tracing::warn!(%error, "could not see who else uses this Mac");
        true
    })
}

/// Whether a disk can be unplugged while this computer runs, as the one it started from can't,
/// wherever that is. Without `reported`, any other disk mounted where macOS puts them counts.
fn is_external(disk: &Disk, startup_device: Option<&str>, reported: Option<bool>) -> bool {
    let is_startup_disk = startup_device
        .and_then(whole_disk)
        .is_some_and(|startup| whole_disk(&disk.device) == Some(startup));
    !is_startup_disk && reported.unwrap_or_else(|| disk.mount_point.starts_with("/Volumes"))
}

/// The number of the disk a volume is part of: `3` of `/dev/disk3s1s1`.
fn whole_disk(device: &str) -> Option<&str> {
    let number = device.strip_prefix("/dev/disk")?;
    let end = number
        .find(|unit: char| !unit.is_ascii_digit())
        .unwrap_or(number.len());
    (end > 0).then(|| &number[..end])
}

/// The app this program is part of, or else the folder it is in.
pub(super) fn program_folders() -> Vec<PathBuf> {
    let Some(program) = program_path() else {
        return Vec::new();
    };
    let levels = if is_inside_app_bundle(&program) { 3 } else { 1 };
    program
        .ancestors()
        .nth(levels)
        .map(Path::to_owned)
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_disk_but_the_startup_disk_may_be_external() {
        let on = |device: &str, mount_point: &str| Disk {
            mount_point: PathBuf::from(mount_point),
            file_system: "APFS".to_owned(),
            available_bytes: 0,
            device: device.to_owned(),
            ignores_ownership: false,
        };
        let startup = Some("/dev/disk3s1s1");
        let data = on("/dev/disk3s5", "/System/Volumes/Data");
        let work = on("/dev/disk31s1", "/Volumes/Work");
        // The one this Mac started from may well be an external one.
        for reported in [Some(true), Some(false), None] {
            assert!(!is_external(&data, startup, reported));
        }
        assert!(is_external(&work, startup, Some(true)));
        assert!(!is_external(&work, startup, Some(false)));
        assert!(is_external(&work, startup, None));
        assert!(is_external(&work, None, None));
        assert!(!is_external(
            &on("/dev/disk4s1", "/opt/work"),
            startup,
            None
        ));
    }

    #[test]
    fn others_who_use_this_mac_have_home_folders_of_their_own() {
        let homes = tempfile::TempDir::new().unwrap();
        let me = geteuid().as_raw();
        let someone_else = me + 1;
        assert!(!has_other_homes(homes.path(), someone_else));
        fs::write(homes.path().join("file"), "").unwrap();
        assert!(!has_other_homes(homes.path(), someone_else));
        fs::create_dir(homes.path().join("home")).unwrap();
        assert!(!has_other_homes(homes.path(), me));
        assert!(has_other_homes(homes.path(), someone_else));
        assert!(has_other_homes(&homes.path().join("missing"), me));
    }

    #[test]
    fn a_disk_that_keeps_owners_apart_is_open_to_nobody_else() {
        let mut volume = volume_space(Path::new("/")).unwrap();
        assert!(!is_open_to_others(&Disk::from(volume.clone()), true));
        volume.ignores_ownership = true;
        let others = has_other_homes(Path::new(HOMES), geteuid().as_raw());
        assert_eq!(is_open_to_others(&Disk::from(volume), true), others);
    }

    #[test]
    fn a_volumes_disk_is_the_number_after_its_name() {
        for (device, disk) in [
            ("/dev/disk3s1s1", Some("3")),
            ("/dev/disk31s2", Some("31")),
            ("/dev/disk4", Some("4")),
            ("/dev/disk", None),
            ("//server/share", None),
            ("map auto_home", None),
        ] {
            assert_eq!(whole_disk(device), disk, "{device}");
        }
    }
}
