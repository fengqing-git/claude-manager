#![allow(unsafe_code)]

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce, OWNER_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, OPEN_EXISTING, VOLUME_NAME_GUID,
};
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};

use crate::install_acl_policy::{is_volume_guid_root, writes_installed_object};
use crate::launch_path::LaunchRoot;
use crate::manifest::{self, Release, Role};

/// How much of an installed release is checked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Every member, as the service needs before it starts guests.
    Assets,
    /// The client and service programs.
    Control,
    /// The client and service programs' ownership and ACL only.
    Repair,
}

pub struct InstalledRelease {
    pub root: PathBuf,
    pub manifest: Release,
    pub manifest_sha256: String,
    launch_root: Option<LaunchRoot>,
    _handles: Vec<File>,
}

impl InstalledRelease {
    pub fn current() -> io::Result<Self> {
        Self::load(&program_dir()?)
    }

    /// Verifies only the installed control binaries; the authenticated service verifies all guest assets.
    pub fn control_current() -> io::Result<Self> {
        Self::load_scoped(&program_dir()?, false)
    }
    pub fn load(root: &Path) -> io::Result<Self> {
        Self::load_scoped(root, true)
    }
    pub(super) fn load_scoped(root: &Path, assets: bool) -> io::Result<Self> {
        Self::load_with(
            root,
            if assets {
                Scope::Assets
            } else {
                Scope::Control
            },
        )
    }

    /// The checks of [`Self::control_current`] for a folder an interrupted update left behind:
    /// the folder, its signed inventory and every control program's ownership and ACL must be
    /// trusted, but those programs may differ from the inventory or be missing.
    pub(super) fn load_for_repair(root: &Path) -> io::Result<()> {
        Self::load_with(root, Scope::Repair).map(|_| ())
    }

    fn load_with(root: &Path, scope: Scope) -> io::Result<Self> {
        let assets = scope == Scope::Assets;
        let root = super::install_path::checked(root)?;
        let mut handles = super::install_path::pin(&root, false)?;
        let launch_root = if assets {
            let directory = handles
                .last()
                .ok_or_else(|| invalid("installation directory is not pinned"))?;
            Some(LaunchRoot::new(&volume_guid_path(directory)?)?)
        } else {
            None
        };
        let mut read = |name: &str, limit: u64| -> io::Result<Vec<u8>> {
            let member = Path::new(name);
            let file = open(&root.join(name), false)
                .map_err(|error| member_error(member, "open metadata", error))?;
            trusted_acl(&file)
                .map_err(|error| member_error(member, "verify metadata ACL", error))?;
            let mut bytes = Vec::new();
            (&file)
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| member_error(member, "read metadata", error))?;
            if bytes.len() as u64 > limit {
                return Err(member_error(
                    member,
                    "read metadata",
                    invalid("release metadata exceeds limit"),
                ));
            }
            handles.push(file);
            Ok(bytes)
        };
        let bytes = read("runtime-release.json", manifest::MAX_MANIFEST as u64)?;
        let signature = read("runtime-release.sig", 64)?;
        let release = manifest::verify(&bytes, &signature).map_err(|error| {
            member_error(
                Path::new("runtime-release.json"),
                "verify signed inventory",
                io::Error::other(error),
            )
        })?;
        let mut directories = HashSet::new();
        for member in &release.files {
            let path = root.join(&member.path);
            if path.as_os_str().encode_wide().count() >= 260 {
                return Err(member_error(
                    &member.path,
                    "validate installation path",
                    invalid("installed member exceeds the Windows path limit"),
                ));
            }
            if !assets && !matches!(member.role, Role::Client | Role::Service) {
                continue;
            }
            let mut parent = path.parent();
            while let Some(directory) = parent {
                if directory == root {
                    break;
                }
                if !directory.starts_with(&root) {
                    return Err(invalid("asset escapes installation"));
                }
                if directories.insert(directory.to_path_buf()) {
                    let pinned = open(directory, true).map_err(|error| {
                        member_error(&member.path, "open parent directory", error)
                    })?;
                    trusted_acl(&pinned)
                        .map_err(|error| member_error(&member.path, "verify parent ACL", error))?;
                    handles.push(pinned);
                }
                parent = directory.parent();
            }
            let file = match open(&path, false) {
                // Reinstalling puts a missing program back.
                Err(error) if scope == Scope::Repair && error.kind() == io::ErrorKind::NotFound => {
                    continue;
                }
                opened => opened.map_err(|error| member_error(&member.path, "open file", error))?,
            };
            trusted_acl(&file)
                .map_err(|error| member_error(&member.path, "verify file ACL", error))?;
            if scope == Scope::Repair {
                handles.push(file);
                continue;
            }
            if file
                .metadata()
                .map_err(|error| member_error(&member.path, "read file size", error))?
                .len()
                != member.size
            {
                return Err(member_error(
                    &member.path,
                    "verify file size",
                    invalid("installed file size differs from release"),
                ));
            }
            let mut hash = Sha256::new();
            let mut reader = (&file).take(member.size + 1);
            let mut buffer = [0u8; 65536];
            let mut total = 0u64;
            loop {
                let count = reader
                    .read(&mut buffer)
                    .map_err(|error| member_error(&member.path, "hash file", error))?;
                if count == 0 {
                    break;
                }
                total += count as u64;
                hash.update(&buffer[..count]);
            }
            if total != member.size {
                return Err(member_error(
                    &member.path,
                    "hash file",
                    invalid("installed file changed while hashing"),
                ));
            }
            let actual = hash
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            if actual != member.sha256 {
                return Err(member_error(
                    &member.path,
                    "verify SHA-256",
                    invalid("installed file differs from signed release"),
                ));
            }
            handles.push(file);
        }
        Ok(Self {
            root: root.to_owned(),
            manifest: release,
            manifest_sha256: Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            launch_root,
            _handles: handles,
        })
    }

    pub fn member_path(&self, role: Role) -> Option<PathBuf> {
        self.manifest
            .files
            .iter()
            .find(|member| member.role == role)
            .map(|member| self.root.join(&member.path))
    }

    pub fn has_role(&self, path: &Path, role: Role) -> bool {
        self.manifest
            .files
            .iter()
            .any(|member| member.role == role && equal_path(&self.root.join(&member.path), path))
    }

    pub(super) fn launch_path(&self, member: &Path) -> io::Result<PathBuf> {
        self.launch_root
            .as_ref()
            .ok_or_else(|| invalid("guest runtime assets were not verified"))?
            .join(member)
    }
}

/// The folder of this program, spelled as a plain drive path even when it was started
/// through a `\\?\` path.
fn program_dir() -> io::Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let parent = executable
        .parent()
        .ok_or_else(|| invalid("executable has no installation directory"))?;
    Ok(cm_platform::without_verbatim_prefix(parent))
}

fn member_error(member: &Path, operation: &str, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!(
            "{operation} failed for signed member {}: {error}",
            member.display()
        ),
    )
}

pub(super) fn equal_path(a: &Path, b: &Path) -> bool {
    let key = |p: &Path| {
        p.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    key(a) == key(b)
}

pub(super) fn wide(path: &std::ffi::OsStr) -> io::Result<Vec<u16>> {
    let mut text: Vec<u16> = path.encode_wide().take(32768).collect();
    if text.len() >= 32768 || text.contains(&0) {
        return Err(invalid("invalid Windows string"));
    }
    text.push(0);
    Ok(text)
}

pub(super) fn open(path: &Path, directory: bool) -> io::Result<File> {
    let name = wide(path.as_os_str())?;
    // Refusing delete sharing is what stops a folder being renamed or removed. Refusing write
    // sharing as well would stop every program moving anything into it.
    let sharing = if directory {
        FILE_SHARE_READ | FILE_SHARE_WRITE
    } else {
        FILE_SHARE_READ
    };
    // SAFETY: the path is terminated; denying write/delete sharing pins the exact installed file.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_GENERIC_READ | 0x20000,
            sharing,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT
                | if directory {
                    FILE_FLAG_BACKUP_SEMANTICS
                } else {
                    0
                },
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreateFileW transferred this owned handle.
    let file = unsafe { File::from_raw_handle(handle) };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the live handle and initialized output have the documented size.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (information.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (!directory && information.nNumberOfLinks != 1)
    {
        return Err(invalid("untrusted installed file type"));
    }
    Ok(file)
}

pub(super) fn trusted_acl(file: &File) -> io::Result<()> {
    trusted_acl_handle(file.as_raw_handle(), SE_FILE_OBJECT)
}

pub(super) fn trusted_acl_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
    kind: windows_sys::Win32::Security::Authorization::SE_OBJECT_TYPE,
) -> io::Result<()> {
    trusted_acl_policy(handle, kind, false)
}

pub(super) fn trusted_volume_root(file: &File) -> io::Result<()> {
    if !is_volume_guid_root(&volume_guid_path(file)?) {
        return Err(invalid(
            "the drive alias does not resolve to a physical volume root",
        ));
    }
    trusted_acl_policy(file.as_raw_handle(), SE_FILE_OBJECT, true)
}

pub(super) fn volume_guid_path(file: &File) -> io::Result<String> {
    let mut path = vec![0u16; 32768];
    // SAFETY: the pinned handle is valid and the sized output buffer remains live.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            path.as_mut_ptr(),
            path.len() as u32,
            VOLUME_NAME_GUID,
        )
    } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    if length >= path.len() {
        return Err(invalid("the pinned volume path exceeds the supported size"));
    }
    String::from_utf16(&path[..length])
        .map_err(|_| invalid("the pinned volume path is not valid Unicode"))
}

fn trusted_acl_policy(
    handle: windows_sys::Win32::Foundation::HANDLE,
    kind: windows_sys::Win32::Security::Authorization::SE_OBJECT_TYPE,
    verified_volume_root: bool,
) -> io::Result<()> {
    use super::identity::sid_text;
    let mut owner = null_mut();
    let mut acl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: all security outputs are live and the file is open for READ_CONTROL.
    let status = unsafe {
        GetSecurityInfo(
            handle,
            kind,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let result = (|| {
        let owner = sid_text(owner)?;
        if acl.is_null() {
            return Err(AclRefusal::error(AclProblem::Writable, owner));
        }
        // SAFETY: successful GetSecurityInfo owns this valid ACL until LocalFree.
        for index in 0..unsafe { (*acl).AceCount } {
            let mut value = null_mut();
            // SAFETY: index is bounded by the returned ACL count.
            if unsafe { GetAce(acl, u32::from(index), &mut value) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: each ACE starts with its validated Windows header.
            let header = unsafe { &*value.cast::<windows_sys::Win32::Security::ACE_HEADER>() };
            if u32::from(header.AceFlags) & windows_sys::Win32::Security::INHERIT_ONLY_ACE != 0 {
                continue;
            }
            if u32::from(header.AceType) == ACCESS_DENIED_ACE_TYPE {
                continue;
            }
            if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE
                || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>()
            {
                return Err(AclRefusal::error(AclProblem::Unsupported, owner));
            }
            // SAFETY: the ACE type and extent were checked above.
            let allowed = unsafe { &*value.cast::<ACCESS_ALLOWED_ACE>() };
            let writes = if kind == windows_sys::Win32::Security::Authorization::SE_REGISTRY_KEY {
                writes_registry(allowed.Mask)
            } else {
                writes_installed_object(allowed.Mask, verified_volume_root)
            };
            if writes
                && !privileged(&sid_text(
                    std::ptr::addr_of!(allowed.SidStart).cast_mut().cast(),
                )?)
            {
                return Err(AclRefusal::error(AclProblem::Writable, owner));
            }
        }
        if !privileged(&owner) {
            return Err(AclRefusal::error(AclProblem::Owner, owner));
        }
        Ok(())
    })();
    // SAFETY: GetSecurityInfo allocated this descriptor with LocalAlloc.
    unsafe { LocalFree(descriptor) };
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AclProblem {
    Owner,
    Writable,
    Unsupported,
}

/// Why a path's owner or DACL is not trusted, with the owner's SID.
#[derive(Debug)]
pub(super) struct AclRefusal {
    pub problem: AclProblem,
    pub owner: String,
}

impl AclRefusal {
    fn error(problem: AclProblem, owner: String) -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, Self { problem, owner })
    }

    pub(super) fn of(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
}

impl std::fmt::Display for AclRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.problem {
            AclProblem::Owner => "installed path has no privileged owner",
            AclProblem::Writable => "installed path is writable outside administrators",
            AclProblem::Unsupported => "unsupported installed ACL entry",
        })?;
        write!(formatter, " (owner {})", self.owner)
    }
}

impl std::error::Error for AclRefusal {}

fn privileged(sid: &str) -> bool {
    matches!(
        sid,
        "S-1-5-18"
            | "S-1-5-32-544"
            | "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"
    )
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn writes_registry(mask: u32) -> bool {
    use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_WRITE};
    use windows_sys::Win32::Storage::FileSystem::{DELETE, WRITE_DAC, WRITE_OWNER};
    use windows_sys::Win32::System::Registry::{
        KEY_CREATE_LINK, KEY_CREATE_SUB_KEY, KEY_SET_VALUE,
    };
    mask & (GENERIC_ALL
        | GENERIC_WRITE
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | KEY_CREATE_LINK
        | KEY_CREATE_SUB_KEY
        | KEY_SET_VALUE)
        != 0
}

#[cfg(test)]
#[path = "files_pin_tests.rs"]
mod pin_tests;

#[cfg(test)]
mod acl_tests {
    use super::*;
    #[test]
    fn execute_is_read_only_and_parent_creation_cannot_modify_a_pinned_child() {
        use windows_sys::Win32::Storage::FileSystem::*;
        assert!(!writes_registry(
            windows_sys::Win32::System::Registry::KEY_READ
        ));
        assert!(writes_registry(
            windows_sys::Win32::System::Registry::KEY_CREATE_LINK
        ));
        assert!(!writes_installed_object(
            FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
            false
        ));
        assert!(writes_installed_object(FILE_APPEND_DATA, false));
        assert!(!writes_installed_object(FILE_APPEND_DATA, true));
        for mask in [FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER] {
            assert!(writes_installed_object(mask, true));
        }
        for mask in [DELETE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_EA] {
            assert!(writes_installed_object(mask, false));
            assert!(!writes_installed_object(mask, true));
        }
    }
}
