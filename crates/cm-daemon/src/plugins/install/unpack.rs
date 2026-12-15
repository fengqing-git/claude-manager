//! Unpacking a downloaded package into an empty folder, trusting nothing the zip says: every
//! file must be one the signed document lists, with its size and SHA-256, and every file it
//! lists must be there exactly once. Folder entries are skipped. Links, special files, encrypted
//! entries and compression other than stored or deflate are refused. Files are written new with
//! the app's own permissions, whatever the zip asks for.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use zip::{CompressionMethod, ZipArchive};

use super::layout::sync_dir;
use super::names::{is_package_path, is_sha256};

/// Most entries a package may have, folders included.
pub(crate) const MAX_ENTRIES: u64 = 5000;

/// How large a package may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) zip: u64,
    pub(crate) unpacked: u64,
}

impl Limits {
    /// A zip of at most `zip` bytes that unpacks to at most four times that.
    pub(crate) const fn for_zip(zip: u64) -> Self {
        Self {
            zip,
            unpacked: zip.saturating_mul(4),
        }
    }
}

/// A file the signed document lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Listed<'a> {
    pub(crate) path: &'a str,
    pub(crate) size: u64,
    pub(crate) sha256: &'a str,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum UnpackError {
    #[error("a file name is not one a package may use")]
    BadName,
    #[error("the package has too many entries")]
    TooManyEntries,
    #[error("the package is or unpacks to too much")]
    TooLarge,
    #[error("the package is not a zip of stored or deflated files")]
    NotZip,
    #[error("an entry is a link or another special file")]
    Link,
    #[error("two entries unpack to the same place")]
    Duplicate,
    #[error("the zip holds a file the signed document does not list")]
    Unexpected,
    #[error("a file the signed document lists is not in the zip")]
    Missing,
    #[error("a file is not what the signed document says")]
    Differs,
    #[error("unpacking was stopped")]
    Cancelled,
    #[error("could not write the unpacked files")]
    Io(#[from] io::Error),
}

impl UnpackError {
    /// What `plugin_package_invalid` names in its `reason`; `None` when the package is fine but
    /// the work stopped.
    pub(crate) fn reason(&self) -> Option<&'static str> {
        Some(match self {
            Self::BadName => "bad_path",
            Self::TooManyEntries => "too_many_entries",
            Self::TooLarge => "too_large",
            Self::NotZip => "not_zip",
            Self::Link => "link",
            Self::Duplicate => "duplicate",
            Self::Unexpected => "unexpected_file",
            Self::Missing => "missing_file",
            Self::Differs => "differs",
            Self::Cancelled | Self::Io(_) => return None,
        })
    }
}

/// Unpacks `zip` into the empty folder `into` and makes every file last. Blocking. On an error
/// part of the files may be there: the caller throws the folder away.
pub(crate) fn unpack(
    zip: &Path,
    into: &Path,
    listed: &[Listed<'_>],
    limits: Limits,
    cancel: &CancellationToken,
) -> Result<(), UnpackError> {
    let listed = check_list(listed, limits)?;
    let mut file = File::open(zip)?;
    let length = file.metadata()?.len();
    if length > limits.zip {
        return Err(UnpackError::TooLarge);
    }
    let declared = declared_entries(&mut file, length)?;
    if declared > MAX_ENTRIES {
        return Err(UnpackError::TooManyEntries);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(|_| UnpackError::NotZip)?;
    // The reader keeps one entry of each name; the others would go unseen.
    if archive.has_duplicate_names() {
        return Err(UnpackError::Duplicate);
    }
    if u64::try_from(archive.len()).ok() != Some(declared) {
        return Err(UnpackError::NotZip);
    }
    let found = match_entries(&mut archive, &listed)?;
    let mut folders = HashSet::from([into.to_path_buf()]);
    let mut buffer = vec![0_u8; 64 * 1024];
    for (path, index) in found {
        if cancel.is_cancelled() {
            return Err(UnpackError::Cancelled);
        }
        let expected = listed[path];
        let entry = archive.by_index(index).map_err(|_| UnpackError::NotZip)?;
        let target = into.join(path);
        if let Some(parent) = target.parent() {
            create_folders(into, parent, &mut folders)?;
        }
        write_checked(entry, &target, expected, &mut buffer)?;
    }
    for folder in folders {
        sync_dir(&folder)?;
    }
    Ok(())
}

/// The listed files by path, once the list itself is one a package may have.
fn check_list<'a>(
    listed: &[Listed<'a>],
    limits: Limits,
) -> Result<HashMap<&'a str, Listed<'a>>, UnpackError> {
    if u64::try_from(listed.len()).unwrap_or(u64::MAX) > MAX_ENTRIES {
        return Err(UnpackError::TooManyEntries);
    }
    let mut total: u64 = 0;
    let mut by_path = HashMap::with_capacity(listed.len());
    let mut folded = HashSet::with_capacity(listed.len());
    for file in listed {
        if !is_package_path(file.path) || !is_sha256(file.sha256) {
            return Err(UnpackError::BadName);
        }
        total = total
            .checked_add(file.size)
            .filter(|total| *total <= limits.unpacked)
            .ok_or(UnpackError::TooLarge)?;
        if by_path.insert(file.path, *file).is_some()
            || !folded.insert(file.path.to_ascii_lowercase())
        {
            return Err(UnpackError::Duplicate);
        }
    }
    // macOS and Windows ignore case: no file may also be the folder of another.
    let is_folder_of_a_file = folded.iter().any(|path| {
        path.match_indices('/')
            .any(|(end, _)| folded.contains(&path[..end]))
    });
    if is_folder_of_a_file {
        return Err(UnpackError::Duplicate);
    }
    Ok(by_path)
}

/// Which entry holds each listed file, in the order of the zip.
fn match_entries<'a, R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    listed: &HashMap<&'a str, Listed<'a>>,
) -> Result<Vec<(&'a str, usize)>, UnpackError> {
    let files: HashSet<String> = listed
        .keys()
        .map(|path| path.to_ascii_lowercase())
        .collect();
    let mut found = Vec::with_capacity(listed.len());
    let mut seen = HashSet::with_capacity(listed.len());
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|_| UnpackError::NotZip)?;
        if entry.encrypted()
            || !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(UnpackError::NotZip);
        }
        let name = std::str::from_utf8(entry.name_raw()).map_err(|_| UnpackError::BadName)?;
        let kind = (entry.external_attributes() >> 16) & 0o170_000;
        if let Some(folder) = name.strip_suffix('/') {
            if !matches!(kind, 0 | 0o040_000) {
                return Err(UnpackError::Link);
            }
            if !is_package_path(folder) || entry.size() != 0 {
                return Err(UnpackError::BadName);
            }
            if files.contains(&folder.to_ascii_lowercase()) {
                return Err(UnpackError::Duplicate);
            }
            continue;
        }
        if !matches!(kind, 0 | 0o100_000) {
            return Err(UnpackError::Link);
        }
        if !is_package_path(name) {
            return Err(UnpackError::BadName);
        }
        let Some((path, expected)) = listed.get_key_value(name) else {
            return Err(UnpackError::Unexpected);
        };
        if entry.size() != expected.size {
            return Err(UnpackError::Differs);
        }
        if !seen.insert(*path) {
            return Err(UnpackError::Duplicate);
        }
        found.push((*path, index));
    }
    if found.len() != listed.len() {
        return Err(UnpackError::Missing);
    }
    Ok(found)
}

/// Makes the folders down to `folder`, remembering each to make its names last.
fn create_folders(
    root: &Path,
    folder: &Path,
    made: &mut HashSet<PathBuf>,
) -> Result<(), UnpackError> {
    let mut current = root.to_path_buf();
    let relative = folder
        .strip_prefix(root)
        .map_err(|_| UnpackError::BadName)?;
    for part in relative.components() {
        current.push(part);
        if made.insert(current.clone()) {
            match std::fs::create_dir(&current) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Writes one entry to a new file while hashing it, and keeps it only when it is exactly the
/// listed bytes.
fn write_checked(
    entry: impl Read,
    target: &Path,
    expected: Listed<'_>,
    buffer: &mut [u8],
) -> Result<(), UnpackError> {
    let mut out = File::options().write(true).create_new(true).open(target)?;
    let mut content = entry.take(expected.size.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut written: u64 = 0;
    loop {
        let read = match content.read(buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            // The zip reader's own checks (CRC, inflating) fail as read errors.
            Err(_) => return Err(UnpackError::Differs),
        };
        let chunk = &buffer[..read];
        hasher.update(chunk);
        out.write_all(chunk)?;
        written = written.saturating_add(read as u64);
    }
    if written != expected.size || hex(&hasher.finalize()) != expected.sha256 {
        return Err(UnpackError::Differs);
    }
    out.sync_all()?;
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

const EOCD: &[u8; 4] = b"PK\x05\x06";
const EOCD_LEN: u64 = 22;
const ZIP64_LOCATOR: &[u8; 4] = b"PK\x06\x07";
const ZIP64_LOCATOR_LEN: u64 = 20;
const ZIP64_EOCD: &[u8; 4] = b"PK\x06\x06";

/// How many entries the zip's end record declares, read before the zip reader sets aside room
/// for them. The record must end the file exactly (after its comment).
fn declared_entries(file: &mut File, length: u64) -> Result<u64, UnpackError> {
    if length < EOCD_LEN {
        return Err(UnpackError::NotZip);
    }
    let tail_start = length - length.min(EOCD_LEN + u64::from(u16::MAX));
    let mut tail = Vec::new();
    file.seek(SeekFrom::Start(tail_start))?;
    file.read_to_end(&mut tail)?;
    let last = tail
        .len()
        .checked_sub(EOCD_LEN as usize)
        .ok_or(UnpackError::NotZip)?;
    let at = (0..=last)
        .rev()
        .find(|at| {
            tail.get(*at..at + 4) == Some(EOCD.as_slice())
                && u16_at(&tail, at + 20).map(usize::from) == Some(last - at)
        })
        .ok_or(UnpackError::NotZip)?;
    let entries = u16_at(&tail, at + 10).ok_or(UnpackError::NotZip)?;
    if entries != u16::MAX {
        return Ok(u64::from(entries));
    }
    // ZIP64: the locator just before the end record says where the larger record is.
    let locator_at = (tail_start + at as u64)
        .checked_sub(ZIP64_LOCATOR_LEN)
        .ok_or(UnpackError::NotZip)?;
    let mut locator = [0_u8; ZIP64_LOCATOR_LEN as usize];
    file.seek(SeekFrom::Start(locator_at))?;
    file.read_exact(&mut locator)?;
    if &locator[..4] != ZIP64_LOCATOR {
        return Err(UnpackError::NotZip);
    }
    let record_at = u64_at(&locator, 8).ok_or(UnpackError::NotZip)?;
    if record_at.checked_add(56).is_none_or(|end| end > locator_at) {
        return Err(UnpackError::NotZip);
    }
    let mut record = [0_u8; 56];
    file.seek(SeekFrom::Start(record_at))?;
    file.read_exact(&mut record)?;
    if &record[..4] != ZIP64_EOCD {
        return Err(UnpackError::NotZip);
    }
    u64_at(&record, 32).ok_or(UnpackError::NotZip)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

#[cfg(test)]
#[path = "unpack_tests.rs"]
mod tests;
