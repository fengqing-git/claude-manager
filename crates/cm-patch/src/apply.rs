//! Applying a `.cmpatch`: the new bundle is built where nothing is yet, from the manifest
//! alone. Unchanged files are copies of the installed ones (APFS clones where the volume can,
//! which cost no space), blobs are decoded in order, and then every file is checked against the
//! manifest and nothing else may be there. Every file is created where nothing is, never through
//! a link, and loses the quarantine macOS puts on downloaded apps before its mode is set (which
//! may make it read-only). A failure leaves nothing behind.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read};
use std::path::Path;

use crate::codec::{self, fits_window};
use crate::manifest::{Content, Item, MANIFEST_NAME, MAX_MANIFEST, Manifest, Plan};
use crate::tree::{Node, file_sha256, open_file, scan};
use crate::{Header, PatchError};

/// What applying did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    pub files: usize,
    pub copied: usize,
    pub decoded: usize,
}

/// Builds the bundle `expected` describes at `staged` (which must not exist), from the patch
/// file and the bundle installed at `installed`.
pub fn apply(
    patch: &Path,
    installed: &Path,
    staged: &Path,
    expected: &Header,
) -> Result<Applied, PatchError> {
    let mut created = false;
    let applied = build(patch, installed, staged, expected, &mut created);
    if applied.is_err() && created {
        let _ = remove_all(staged);
    }
    applied
}

/// Removes `folder` and everything in it, also what was made read-only.
pub fn remove_all(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            allow_removal(folder);
            fs::remove_dir_all(folder)
        }
        removed => removed,
    }
}

/// Lets the owner change every folder below `folder` (never through a link).
fn allow_removal(folder: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(metadata) = fs::symlink_metadata(folder) else {
            return;
        };
        if !metadata.is_dir() {
            return;
        }
        let mode = metadata.permissions().mode() | 0o700;
        let _ = fs::set_permissions(folder, fs::Permissions::from_mode(mode));
        if let Ok(entries) = fs::read_dir(folder) {
            for entry in entries.flatten() {
                allow_removal(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = folder;
}

fn build(
    patch: &Path,
    installed: &Path,
    staged: &Path,
    expected: &Header,
    created: &mut bool,
) -> Result<Applied, PatchError> {
    let mut archive = open_patch(patch)?;
    let mut entries = archive
        .entries()
        .map_err(|error| PatchError::io(patch, error))?;
    let plan = read_plan(&mut entries, patch)?;
    check_header(&plan.header, expected)?;
    fs::create_dir(staged).map_err(|error| PatchError::io(staged, error))?;
    *created = true;
    let mut applied = Applied::default();
    for item in &plan.items {
        let target = staged.join(item.path());
        match item {
            Item::Dir { .. } => {
                fs::create_dir(&target).map_err(|error| PatchError::io(&target, error))?;
            }
            Item::Symlink { target: to, .. } => make_link(to, &target)?,
            Item::File {
                path,
                size,
                content,
                ..
            } => match content {
                Content::Unchanged => {
                    copy(&installed.join(path), &target, path)?;
                    applied.copied += 1;
                }
                Content::Patch(blob) | Content::Full(blob) => {
                    let reference = matches!(content, Content::Patch(_))
                        .then(|| reference(&installed.join(path), path, *size))
                        .transpose()?;
                    let entry = next_entry(&mut entries, patch, blob)?;
                    let output = create_new(&target)?;
                    codec::decode(entry, reference.as_deref(), *size, BufWriter::new(output))
                        .map_err(|error| PatchError::Blob {
                            path: path.clone(),
                            detail: error.to_string(),
                        })?;
                    clear_quarantine(&target)?;
                    applied.decoded += 1;
                }
            },
        }
    }
    if entries.next().is_some() {
        return Err(PatchError::Malformed(
            "the patch holds more than its manifest names".into(),
        ));
    }
    applied.files = verify(&plan, staged)?;
    Ok(applied)
}

pub(crate) type Entries<'a> = tar::Entries<'a, BufReader<File>>;

pub(crate) fn open_patch(patch: &Path) -> Result<tar::Archive<BufReader<File>>, PatchError> {
    Ok(tar::Archive::new(BufReader::new(open_file(patch)?)))
}

/// The manifest, the tar's first file, checked.
pub(crate) fn read_plan(entries: &mut Entries<'_>, patch: &Path) -> Result<Plan, PatchError> {
    let entry = next_entry(entries, patch, MANIFEST_NAME)?;
    let mut bytes = Vec::new();
    entry
        .take(MAX_MANIFEST + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| PatchError::io(patch, error))?;
    if bytes.len() as u64 > MAX_MANIFEST {
        return Err(PatchError::Malformed("the manifest is too large".into()));
    }
    Ok(Manifest::parse(&bytes)?)
}

/// The next file of the tar, which must be the regular file `name`.
pub(crate) fn next_entry<'a>(
    entries: &mut Entries<'a>,
    patch: &Path,
    name: &str,
) -> Result<tar::Entry<'a, BufReader<File>>, PatchError> {
    let entry = entries
        .next()
        .ok_or_else(|| PatchError::Malformed(format!("{name} is missing")))?
        .map_err(|error| PatchError::io(patch, error))?;
    if entry.path_bytes().as_ref() != name.as_bytes() || !entry.header().entry_type().is_file() {
        return Err(PatchError::Malformed(format!(
            "{name} is not where it belongs"
        )));
    }
    Ok(entry)
}

pub(crate) fn check_header(found: &Header, expected: &Header) -> Result<(), PatchError> {
    for (what, found, expected) in [
        ("platform", &found.platform, &expected.platform),
        ("version", &found.from, &expected.from),
        ("new version", &found.to, &expected.to),
    ] {
        if found != expected {
            return Err(PatchError::Mismatch {
                what,
                found: found.clone(),
                expected: expected.clone(),
            });
        }
    }
    Ok(())
}

/// The installed file a patch blob was made against.
pub(crate) fn reference(source: &Path, path: &str, size: u64) -> Result<Vec<u8>, PatchError> {
    let mut file = open_file(source).map_err(|_| PatchError::Missing(path.to_owned()))?;
    let length = file
        .metadata()
        .map_err(|error| PatchError::io(source, error))?
        .len();
    if !fits_window(length, size) {
        return Err(PatchError::Verify {
            path: path.to_owned(),
            what: "size of the installed file",
        });
    }
    let mut bytes = Vec::with_capacity(length as usize);
    file.read_to_end(&mut bytes)
        .map_err(|error| PatchError::io(source, error))?;
    Ok(bytes)
}

/// A new file at `target`, where nothing (not even a link) may be.
fn create_new(target: &Path) -> Result<File, PatchError> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options
        .open(target)
        .map_err(|error| PatchError::io(target, error))
}

/// Copies the installed file `source` to the new `target`, never through a link on either side.
fn copy(source: &Path, target: &Path, path: &str) -> Result<(), PatchError> {
    match fs::symlink_metadata(source) {
        Ok(metadata) if metadata.is_file() => {}
        _ => return Err(PatchError::Missing(path.to_owned())),
    }
    if !clone(source, target)? {
        let mut input = open_file(source).map_err(|_| PatchError::Missing(path.to_owned()))?;
        let mut output = create_new(target)?;
        std::io::copy(&mut input, &mut output).map_err(|error| PatchError::io(target, error))?;
    }
    clear_quarantine(target)
}

/// An APFS clone of `source` at `target`, which must not exist; `false` where the volume can't
/// clone.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn clone(source: &Path, target: &Path) -> Result<bool, PatchError> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let text = |path: &Path| {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| PatchError::Unsupported(path.display().to_string()))
    };
    // <sys/clonefile.h>; the libc crate doesn't name it.
    const CLONE_NOFOLLOW: u32 = 0x0001;
    let (from, to) = (text(source)?, text(target)?);
    // SAFETY: both strings are NUL terminated and outlive the call. clonefile never follows a
    // link at `source` with CLONE_NOFOLLOW and fails when anything is at `target`.
    if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW) } == 0 {
        // A clone keeps the installed file's mode; the manifest's comes once all is checked,
        // and until then the owner may need to change the file (its quarantine).
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(target, fs::Permissions::from_mode(0o600))
            .map_err(|error| PatchError::io(target, error))?;
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOTSUP | libc::EXDEV) => Ok(false),
        _ => Err(PatchError::io(target, error)),
    }
}

#[cfg(not(target_os = "macos"))]
fn clone(_source: &Path, _target: &Path) -> Result<bool, PatchError> {
    Ok(false)
}

/// Takes off the quarantine an installed file from a download carries (a clone keeps it), so
/// macOS won't translocate the new app; nothing when it has none.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn clear_quarantine(file: &Path) -> Result<(), PatchError> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let path = CString::new(file.as_os_str().as_bytes())
        .map_err(|_| PatchError::Unsupported(file.display().to_string()))?;
    // SAFETY: both strings are NUL terminated and outlive the call; XATTR_NOFOLLOW acts on a
    // link itself, never on what it points to.
    let removed = unsafe {
        libc::removexattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            libc::XATTR_NOFOLLOW,
        )
    };
    if removed == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOATTR) => Ok(()),
        _ => Err(PatchError::io(file, error)),
    }
}

#[cfg(not(target_os = "macos"))]
fn clear_quarantine(_file: &Path) -> Result<(), PatchError> {
    Ok(())
}

#[cfg(unix)]
fn make_link(to: &str, link: &Path) -> Result<(), PatchError> {
    std::os::unix::fs::symlink(to, link).map_err(|error| PatchError::io(link, error))
}

#[cfg(not(unix))]
fn make_link(_to: &str, link: &Path) -> Result<(), PatchError> {
    Err(PatchError::Unsupported(link.display().to_string()))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), PatchError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| PatchError::io(path, error))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), PatchError> {
    Ok(())
}

/// Every file is the manifest's, byte for byte, and nothing else is there. Returns the number
/// of files.
fn verify(plan: &Plan, staged: &Path) -> Result<usize, PatchError> {
    let mut files = 0;
    for item in &plan.items {
        if let Item::File {
            path,
            mode,
            size,
            sha256,
            ..
        } = item
        {
            let target = staged.join(path);
            let (digest, length) = file_sha256(&target)?;
            let what = if length != *size {
                "size"
            } else if digest != *sha256 {
                "SHA-256"
            } else {
                ""
            };
            if !what.is_empty() {
                return Err(PatchError::Verify {
                    path: path.clone(),
                    what,
                });
            }
            set_mode(&target, *mode)?;
            files += 1;
        }
    }
    let found = scan(staged)?;
    let is_exact = found.len() == plan.items.len()
        && plan.items.iter().all(|item| {
            let node = found.get(item.path());
            match item {
                Item::Dir { .. } => matches!(node, Some(Node::Dir { .. })),
                Item::File { .. } => matches!(node, Some(Node::File { .. })),
                Item::Symlink { target, .. } => {
                    matches!(node, Some(Node::Symlink { target: found }) if found == target)
                }
            }
        });
    if !is_exact {
        return Err(PatchError::Verify {
            path: String::new(),
            what: "list of entries",
        });
    }
    // Folders last, deepest first, so none closes before what is in it is done.
    for item in plan.items.iter().rev() {
        if let Item::Dir { path, mode } = item {
            set_mode(&staged.join(path), *mode)?;
        }
    }
    set_mode(staged, 0o755)?;
    Ok(files)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_copy_never_writes_through_a_link_or_over_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let outside = dir.path().join("outside");
        fs::write(&source, b"new bytes").unwrap();
        fs::write(&outside, b"keep").unwrap();
        let link = dir.path().join("link");
        symlink(&outside, &link).unwrap();
        assert!(matches!(
            copy(&source, &link, "link"),
            Err(PatchError::Io { .. })
        ));
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        assert!(create_new(&link).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        assert!(copy(&source, &outside, "outside").is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        let target = dir.path().join("target");
        copy(&source, &target, "target").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new bytes");
        // A link as the source is not an installed file.
        assert!(matches!(
            copy(&link, &dir.path().join("other"), "link"),
            Err(PatchError::Missing(_))
        ));
    }

    #[test]
    fn removal_gets_through_read_only_folders() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("bundle");
        fs::create_dir_all(folder.join("locked/inner")).unwrap();
        fs::write(folder.join("locked/inner/file"), b"x").unwrap();
        for path in ["locked/inner", "locked"] {
            fs::set_permissions(folder.join(path), fs::Permissions::from_mode(0o555)).unwrap();
        }
        remove_all(&folder).unwrap();
        assert!(!folder.exists());
        remove_all(&folder).unwrap_err();
    }
}
