#![allow(unsafe_code)]

#[cfg(windows)]
use std::fs::File;
use std::io;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::ptr::null_mut;

#[cfg(windows)]
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateDirectoryW, CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo,
    FileDispositionInfoEx, GetDriveTypeW, GetFileInformationByHandle, GetVolumeInformationW,
    OPEN_EXISTING, QueryDosDeviceW, SetFileInformationByHandle,
};
#[cfg(windows)]
use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;

#[cfg(windows)]
use super::files::{AclProblem, AclRefusal};
#[cfg(windows)]
use super::{files, ownership, permissions::Descriptor};
use crate::install_refusal::{Reason, Refusal};

#[cfg(windows)]
pub(super) fn checked(root: &Path) -> io::Result<PathBuf> {
    let normalized = normalize(root)?;
    // The drive root is this many folders above the chosen one.
    let up = normalized[3..].split('\\').count();
    let drive = files::wide(std::ffi::OsStr::new(&normalized[..2]))?;
    let mut target = vec![0u16; 32768];
    // SAFETY: the drive name is terminated and the sized output buffer remains live.
    let length =
        unsafe { QueryDosDeviceW(drive.as_ptr(), target.as_mut_ptr(), target.len() as u32) }
            as usize;
    if length == 0 {
        return Err(Refusal::error(
            Reason::DriveMissing,
            up,
            io::Error::last_os_error(),
        ));
    }
    if length > target.len() {
        return Err(invalid("the drive mapping exceeds the supported size"));
    }
    let end = target[..length]
        .iter()
        .position(|value| *value == 0)
        .ok_or_else(|| invalid("the drive mapping is not terminated"))?;
    if String::from_utf16(&target[..end])
        .ok()
        .is_none_or(|mapping| mapping.starts_with(r"\??\"))
    {
        return Err(Refusal::error(
            Reason::DriveAlias,
            up,
            invalid("SUBST and DOS directory aliases cannot be installation drives"),
        ));
    }
    let volume = files::wide(std::ffi::OsStr::new(&normalized[..3]))?;
    // SAFETY: the checked drive-root string is terminated and remains live for both calls.
    let kind = unsafe { GetDriveTypeW(volume.as_ptr()) };
    if kind != 3 {
        return Err(Refusal::error(
            Reason::NotFixedDrive,
            up,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the installation requires a local fixed disk, not drive type {kind}"),
            ),
        ));
    }
    let mut flags = 0;
    let mut filesystem = [0u16; 64];
    // SAFETY: only the filesystem flags and name are requested; other outputs are null.
    if unsafe {
        GetVolumeInformationW(
            volume.as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            filesystem.as_mut_ptr(),
            filesystem.len() as u32,
        )
    } == 0
    {
        return Err(Refusal::error(
            Reason::DriveMissing,
            up,
            io::Error::last_os_error(),
        ));
    }
    if flags & FILE_PERSISTENT_ACLS == 0 {
        let name = filesystem.iter().position(|unit| *unit == 0).unwrap_or(0);
        return Err(Refusal::error(
            Reason::NoPermissions,
            up,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "the installation filesystem must support Windows ACLs, and {} does not",
                    String::from_utf16_lossy(&filesystem[..name])
                ),
            ),
        ));
    }
    Ok(PathBuf::from(normalized))
}

#[cfg(windows)]
const PROTECTED: &str = "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)";

/// Opens and verifies every folder from the drive root down to `root`. With `create`, as for a
/// new installation, missing folders are created protected, a folder the installing
/// administrator's own account owns but that is otherwise protected is handed to Administrators
/// (that account is an administrator, so this grants nothing new), and an existing empty chosen
/// folder that isn't protected is replaced by a protected one: only its parents are kept from
/// before, and nothing that had it open can reach the new folder.
#[cfg(windows)]
pub(super) fn pin(root: &Path, create: bool) -> io::Result<Vec<File>> {
    let mut paths = root.ancestors().collect::<Vec<_>>();
    paths.reverse();
    let last = paths.len() - 1;
    let descriptor = Descriptor::parse(PROTECTED)?;
    let attributes = descriptor.attributes();
    let mut held = Vec::with_capacity(paths.len());
    for (index, path) in paths.into_iter().enumerate() {
        let up = last - index;
        let mut created = false;
        if create && index != 0 {
            created = make_directory(path, &attributes)
                .map_err(|error| refused(index, up, "create directory", error))?;
        }
        let file = open_directory(path, index, up)?;
        let file = match verify(&file, index) {
            Ok(()) => file,
            Err(error) if create => {
                let target = (index == last && !created).then_some(&attributes);
                repair(path, file, index, up, error, target)?
            }
            Err(error) => return Err(untrusted(index, up, error)),
        };
        held.push(file);
    }
    Ok(held)
}

#[cfg(windows)]
fn verify(file: &File, index: usize) -> io::Result<()> {
    if index == 0 {
        files::trusted_volume_root(file)
    } else {
        files::trusted_acl(file)
    }
}

/// The fixes [`pin`] describes, for a folder that failed verification. `target` holds the
/// protected attributes when the folder is the chosen one and existed before.
#[cfg(windows)]
fn repair(
    path: &Path,
    file: File,
    index: usize,
    up: usize,
    error: io::Error,
    target: Option<&windows_sys::Win32::Security::SECURITY_ATTRIBUTES>,
) -> io::Result<File> {
    let refusal = AclRefusal::of(&error);
    if let Some(refusal) = refusal
        && refusal.problem == AclProblem::Owner
        && refusal.owner == ownership::current_user()?
    {
        ownership::adopt_one(path)
            .map_err(|error| refused(index, up, "hand to Administrators", error))?;
        // The pinned handle, not the path, decides.
        verify(&file, index).map_err(|error| untrusted(index, up, error))?;
        return Ok(file);
    }
    let (Some(attributes), Some(_)) = (target, refusal) else {
        return Err(untrusted(index, up, error));
    };
    drop(file);
    if let Err(removal) = remove_empty(path) {
        if removal.raw_os_error() == Some(145) {
            return Err(Refusal::error(
                Reason::NotEmpty,
                0,
                io::Error::new(
                    error.kind(),
                    format!(
                        "the existing installation folder holds files and is not protected: {error}"
                    ),
                ),
            ));
        }
        return Err(refused(index, 0, "replace the empty folder", removal));
    }
    if !make_directory(path, attributes)
        .map_err(|error| refused(index, 0, "create directory", error))?
    {
        return Err(Refusal::error(
            Reason::InUse,
            0,
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the replaced installation folder came back before setup could create it",
            ),
        ));
    }
    let file = open_directory(path, index, 0)?;
    verify(&file, index).map_err(|error| untrusted(index, 0, error))?;
    Ok(file)
}

/// Creates a protected directory; whether it was created rather than already there.
#[cfg(windows)]
fn make_directory(
    path: &Path,
    attributes: &windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
) -> io::Result<bool> {
    let name = files::wide(path.as_os_str())?;
    // SAFETY: the parent is already pinned and trusted; new directories receive a protected ACL.
    if unsafe { CreateDirectoryW(name.as_ptr(), attributes) } != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::AlreadyExists {
        return Ok(false);
    }
    Err(error)
}

#[cfg(windows)]
fn open_directory(path: &Path, index: usize, up: usize) -> io::Result<File> {
    files::open(path, true).map_err(|error| {
        if error.raw_os_error().is_some() {
            return refused(index, up, "open directory", error);
        }
        let reason = match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
                Reason::Link
            }
            _ => Reason::NotFolder,
        };
        Refusal::error(reason, up, directory_error(index, "open directory", error))
    })
}

/// Deletes the empty, plain directory at `path`, so that its name is free at once even while
/// something else still has it open.
#[cfg(windows)]
fn remove_empty(path: &Path) -> io::Result<()> {
    let name = files::wide(path.as_os_str())?;
    // SAFETY: the name is terminated; a reparse point is opened as itself.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            DELETE | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateFileW returned a new handle this program now owns.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the live handle and initialized output have the documented size.
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || information.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0
    {
        return Err(invalid("the installation folder changed type"));
    }
    let posix = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    };
    // SAFETY: the handle has DELETE access and the input has the documented size.
    if unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileDispositionInfoEx,
            std::ptr::addr_of!(posix).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    } != 0
    {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    // File systems without POSIX deletion free the name once every handle is closed.
    if !matches!(error.raw_os_error(), Some(1 | 50 | 87)) {
        return Err(error);
    }
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: as above, with the classic disposition record.
    if unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileDispositionInfo,
            std::ptr::addr_of!(plain).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A failed verification, as the refusal it is for the person.
#[cfg(windows)]
fn untrusted(index: usize, up: usize, error: io::Error) -> io::Error {
    let reason = match AclRefusal::of(&error).map(|refusal| refusal.problem) {
        Some(AclProblem::Owner) => Some(Reason::ForeignOwner),
        Some(AclProblem::Writable) => Some(Reason::ChangeableByOthers),
        Some(AclProblem::Unsupported) => Some(Reason::UnsupportedPermissions),
        None if index == 0 && error.raw_os_error().is_none() => Some(Reason::DriveAlias),
        None => error.raw_os_error().and_then(Reason::of_os_error),
    };
    let operation = if index == 0 {
        "verify physical volume root and ACL"
    } else {
        "verify directory ACL"
    };
    let error = directory_error(index, operation, error);
    match reason {
        Some(reason) => Refusal::error(reason, up, error),
        None => error,
    }
}

#[cfg(windows)]
fn refused(index: usize, up: usize, operation: &str, error: io::Error) -> io::Error {
    let reason = error.raw_os_error().and_then(Reason::of_os_error);
    let error = directory_error(index, operation, error);
    match reason {
        Some(reason) => Refusal::error(reason, up, error),
        None => error,
    }
}

#[cfg(windows)]
fn directory_error(depth: usize, operation: &str, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("installation ancestor depth {depth}: {operation}: {error}"),
    )
}

fn normalize(root: &Path) -> io::Result<String> {
    let value = root
        .to_str()
        .ok_or_else(|| {
            refusal(
                Reason::AmbiguousName,
                "the installation path is not valid Unicode",
            )
        })?
        .replace('/', "\\");
    let bytes = value.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err(refusal(
            Reason::NotLocalPath,
            "choose a folder beneath a local drive root",
        ));
    }
    let value = value.strip_suffix('\\').unwrap_or(&value);
    if value.encode_utf16().count() > 100 {
        return Err(refusal(
            Reason::PathTooLong,
            "the installation folder must not exceed 100 UTF-16 code units",
        ));
    }
    for component in value[3..].split('\\') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with(['.', ' '])
            || component
                .chars()
                .any(|ch| ch.is_control() || "<>:\"|?*".contains(ch))
            || reserved(component)
        {
            return Err(refusal(
                Reason::AmbiguousName,
                "the installation path contains an unsafe or ambiguous folder name",
            ));
        }
    }
    Ok(value.to_owned())
}

fn refusal(reason: Reason, message: &'static str) -> io::Error {
    Refusal::error(reason, 0, invalid(message))
}

fn reserved(component: &str) -> bool {
    let base = component
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_local_installation_folders_are_preserved() {
        for input in [
            r"D:\Claude Manager",
            r"D:\Apps\Claude Manager",
            r"E:\程式\Claude Manager",
        ] {
            assert_eq!(normalize(Path::new(input)).unwrap(), input);
        }
        assert_eq!(
            normalize(Path::new("d:/Apps/Claude Manager/")).unwrap(),
            r"d:\Apps\Claude Manager"
        );
    }

    #[test]
    fn aliases_device_paths_and_ambiguous_components_are_rejected() {
        for input in [
            r"C:\",
            r"C:",
            r"C:Apps",
            "Apps",
            r"\Apps",
            r"\\server\share\Apps",
            r"\\?\D:\Apps",
            r"\\.\D:\Apps",
            r"D:\Apps\..\Other",
            r"D:\Apps\.\Other",
            r"D:\Apps\\Other",
            r"D:\Apps\\",
            r"D:\Apps.\Other",
            r"D:\Apps \Other",
            r"D:\Apps:stream",
            r"D:\A?ps",
            r"D:\A|ps",
            "D:\\A\0pps",
            r"D:\CON",
            r"D:\Apps\nul.txt",
            r"D:\COM1",
            r"D:\LPT9.log",
            r"D:\COM¹",
            r"D:\LPT³",
        ] {
            assert!(normalize(Path::new(input)).is_err(), "accepted {input:?}");
        }
    }

    #[test]
    fn each_refused_path_says_why() {
        let reason = |input: &str| {
            Refusal::of(&normalize(Path::new(input)).expect_err(input))
                .map(|refusal| (refusal.reason, refusal.up))
        };
        for input in [r"\\server\share\Apps", r"C:Apps", "Apps", r"\\?\D:\Apps"] {
            assert_eq!(reason(input), Some((Reason::NotLocalPath, 0)), "{input}");
        }
        for input in [
            r"D:\Apps.\Other",
            r"D:\CON",
            r"D:\A?ps",
            r"D:\Apps\..\Other",
        ] {
            assert_eq!(reason(input), Some((Reason::AmbiguousName, 0)), "{input}");
        }
        let long = format!("D:\\{}", "a".repeat(98));
        assert_eq!(reason(&long), Some((Reason::PathTooLong, 0)));
    }

    #[test]
    fn a_verbatim_program_folder_is_read_as_its_plain_drive_path() {
        assert_eq!(
            cm_platform::without_verbatim_prefix(Path::new(r"\\?\D:\Claude Manager")),
            Path::new(r"D:\Claude Manager")
        );
        for kept in [
            r"D:\Claude Manager",
            r"\\?\UNC\server\share\Claude Manager",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Claude Manager",
        ] {
            assert_eq!(
                cm_platform::without_verbatim_prefix(Path::new(kept)),
                Path::new(kept)
            );
        }
        let plain = cm_platform::without_verbatim_prefix(Path::new(r"\\?\D:\Claude Manager"));
        assert_eq!(normalize(&plain).unwrap(), r"D:\Claude Manager");
        assert!(normalize(Path::new(r"\\?\D:\Claude Manager")).is_err());
    }

    #[test]
    fn installation_length_limit_counts_utf16_units() {
        let boundary = format!("D:\\{}", "a".repeat(97));
        assert!(normalize(Path::new(&boundary)).is_ok());
        assert!(normalize(Path::new(&(boundary + "a"))).is_err());
        let astral_boundary = format!("D:\\a{}", "🗂".repeat(48));
        assert!(normalize(Path::new(&astral_boundary)).is_ok());
        assert!(normalize(Path::new(&(astral_boundary + "a"))).is_err());
    }
}
