//! A folder on disk as a manifest sees it: every folder, file and link below it by its `/`
//! path, in path order, never following links.

use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::PatchError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    Dir { mode: u32 },
    File { mode: u32, size: u64 },
    Symlink { target: String },
}

/// Everything below `root`, which must be a folder.
pub(crate) fn scan(root: &Path) -> Result<BTreeMap<String, Node>, PatchError> {
    let metadata = fs::symlink_metadata(root).map_err(|error| PatchError::io(root, error))?;
    if !metadata.is_dir() {
        return Err(PatchError::Unsupported(root.display().to_string()));
    }
    let mut found = BTreeMap::new();
    walk(root, None, &mut found)?;
    Ok(found)
}

fn walk(
    folder: &Path,
    prefix: Option<&str>,
    found: &mut BTreeMap<String, Node>,
) -> Result<(), PatchError> {
    let entries = fs::read_dir(folder).map_err(|error| PatchError::io(folder, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| PatchError::io(folder, error))?;
        let full = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| PatchError::Unsupported(full.display().to_string()))?;
        let path = match prefix {
            Some(prefix) => format!("{prefix}/{name}"),
            None => name,
        };
        let metadata = fs::symlink_metadata(&full).map_err(|error| PatchError::io(&full, error))?;
        let node = node(&full, &metadata)?;
        let is_dir = matches!(node, Node::Dir { .. });
        found.insert(path.clone(), node);
        if is_dir {
            walk(&full, Some(&path), found)?;
        }
    }
    Ok(())
}

fn node(path: &Path, metadata: &Metadata) -> Result<Node, PatchError> {
    let kind = metadata.file_type();
    if kind.is_symlink() {
        let target = fs::read_link(path).map_err(|error| PatchError::io(path, error))?;
        let target = target
            .into_os_string()
            .into_string()
            .map_err(|_| PatchError::Unsupported(path.display().to_string()))?;
        Ok(Node::Symlink { target })
    } else if kind.is_dir() {
        Ok(Node::Dir {
            mode: mode(metadata),
        })
    } else if kind.is_file() {
        Ok(Node::File {
            mode: mode(metadata),
            size: metadata.len(),
        })
    } else {
        Err(PatchError::Unsupported(path.display().to_string()))
    }
}

#[cfg(unix)]
pub(crate) fn mode(metadata: &Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o7777
}

/// Windows keeps no Unix permissions; folders and files read as the usual ones.
#[cfg(not(unix))]
pub(crate) fn mode(metadata: &Metadata) -> u32 {
    if metadata.is_dir() { 0o755 } else { 0o644 }
}

/// The SHA-256 and length of a file, never through a link.
pub(crate) fn file_sha256(path: &Path) -> Result<([u8; 32], u64), PatchError> {
    let mut file = open_file(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    let mut length = 0_u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| PatchError::io(path, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        length += read as u64;
    }
    Ok((hasher.finalize().into(), length))
}

/// Opens a regular file for reading; a link or anything else at `path` is refused.
pub(crate) fn open_file(path: &Path) -> Result<fs::File, PatchError> {
    let file = open_without_links(path).map_err(|error| PatchError::io(path, error))?;
    let metadata = file
        .metadata()
        .map_err(|error| PatchError::io(path, error))?;
    if !metadata.is_file() {
        return Err(PatchError::Unsupported(path.display().to_string()));
    }
    Ok(file)
}

#[cfg(unix)]
fn open_without_links(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(not(unix))]
fn open_without_links(path: &Path) -> io::Result<fs::File> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::other("a link"));
    }
    fs::File::open(path)
}
