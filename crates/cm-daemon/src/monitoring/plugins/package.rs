//! The rules a plugin package keeps (`docs/receiver-plugins.md`〈外掛包〉), checked here before
//! it is sent to Linux, which checks them again as it unpacks. Nothing is inflated: names,
//! kinds, methods, the layout of the bytes and the sizes the directory declares are checked,
//! and Linux holds the unpacked size to them. Entries under `__MACOSX/` (the AppleDouble files
//! Finder's Compress and `ditto` add) keep every rule, but Linux never unpacks them, so they
//! are left out when finding `install.sh` and the top folder.

use std::collections::{BTreeMap, BTreeSet};

/// Largest package, in bytes.
pub(crate) const MAX_SIZE: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 1000;
const MAX_UNPACKED: u64 = 64 * 1024 * 1024;
/// Longest name shown in an error.
const SHOWN_NAME: usize = 80;

const END_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const ZIP64_END_SIGNATURE: u32 = 0x0606_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const DESCRIPTOR_SIGNATURE: u32 = 0x0807_4b50;
const END_LENGTH: usize = 22;
const ZIP64_LOCATOR_LENGTH: usize = 20;
const ZIP64_END_LENGTH: usize = 56;
const CENTRAL_LENGTH: usize = 46;
const LOCAL_LENGTH: usize = 30;
const ZIP64_EXTRA: u16 = 0x0001;
const ENCRYPTED_FLAG: u16 = 1;
/// The CRC and sizes follow the data in a data descriptor.
const DESCRIPTOR_FLAG: u16 = 1 << 3;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// The top folder whose entries Linux never unpacks.
const MAC_METADATA: &str = "__MACOSX";
/// Hosts whose external attributes carry a Unix mode in their upper half.
const UNIX_HOSTS: [u8; 2] = [3, 19];
const MODE_TYPE: u32 = 0o170_000;
const MODE_FILE: u32 = 0o100_000;
const MODE_DIRECTORY: u32 = 0o040_000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PackageError {
    #[error("the package is larger than 16 MiB")]
    TooLarge,
    #[error("the package is not a readable zip file")]
    NotZip,
    #[error("the package has more than {MAX_ENTRIES} entries")]
    TooManyEntries,
    #[error("the package unpacks to more than 64 MiB")]
    UnpacksTooLarge,
    #[error("the entry {0:?} is not a relative UTF-8 path")]
    Name(String),
    #[error("the package has {0:?} more than once")]
    Duplicate(String),
    #[error("the entry {0:?} is a symbolic link or another special file")]
    Special(String),
    #[error("install.sh is not at the package's root or in its only top folder")]
    NoInstallScript,
    #[error("{0} in the package is not a file")]
    ScriptNotFile(&'static str),
}

/// Checks `zip` against every rule.
pub(crate) fn check(zip: &[u8]) -> Result<(), PackageError> {
    if zip.len() as u64 > MAX_SIZE {
        return Err(PackageError::TooLarge);
    }
    let directory = directory(zip)?;
    if directory.entries > MAX_ENTRIES as u64 {
        return Err(PackageError::TooManyEntries);
    }
    let mut entries: BTreeMap<String, bool> = BTreeMap::new();
    let mut spans = Vec::new();
    let mut unpacked: u64 = 0;
    let mut at = directory.offset;
    for _ in 0..directory.entries {
        let entry = central_entry(zip, at, directory.offset + directory.size)?;
        at = entry.next;
        spans.push(check_local_header(zip, &entry, directory.offset)?);
        unpacked = unpacked
            .checked_add(entry.unpacked)
            .filter(|total| *total <= MAX_UNPACKED)
            .ok_or(PackageError::UnpacksTooLarge)?;
        let name = std::str::from_utf8(entry.name)
            .map_err(|_| PackageError::Name(shown(&String::from_utf8_lossy(entry.name))))?;
        let normalized = normalize(name)?;
        let is_directory = name.ends_with('/');
        if !is_regular(&entry, is_directory) {
            return Err(PackageError::Special(shown(name)));
        }
        if entries.insert(normalized.clone(), is_directory).is_some() {
            return Err(PackageError::Duplicate(shown(&normalized)));
        }
    }
    if at != directory.offset + directory.size {
        return Err(PackageError::NotZip);
    }
    check_packing(spans, directory.offset)?;
    check_tree(&entries)?;
    check_layout(&entries)
}

struct Directory {
    entries: u64,
    offset: u64,
    size: u64,
}

struct CentralEntry<'a> {
    name: &'a [u8],
    host: u8,
    flags: u16,
    method: u16,
    crc: u32,
    external: u32,
    packed: u64,
    unpacked: u64,
    local: u64,
    next: u64,
}

/// Where the central directory is and how many entries it has, from the end records.
fn directory(zip: &[u8]) -> Result<Directory, PackageError> {
    let end = find_end(zip).ok_or(PackageError::NotZip)?;
    let disk = u16_at(zip, end + 4)?;
    let directory_disk = u16_at(zip, end + 6)?;
    let on_disk = u16_at(zip, end + 8)?;
    let entries = u16_at(zip, end + 10)?;
    let size = u32_at(zip, end + 12)?;
    let offset = u32_at(zip, end + 16)?;
    if disk != 0 || directory_disk != 0 || on_disk != entries {
        return Err(PackageError::NotZip);
    }
    let is_zip64 = entries == u16::MAX || size == u32::MAX || offset == u32::MAX;
    let (directory, limit) = if is_zip64 {
        let locator = end
            .checked_sub(ZIP64_LOCATOR_LENGTH)
            .ok_or(PackageError::NotZip)?;
        if u32_at(zip, locator)? != ZIP64_LOCATOR_SIGNATURE {
            return Err(PackageError::NotZip);
        }
        let record = index(u64_at(zip, locator + 8)?)?;
        if record + ZIP64_END_LENGTH > locator || u32_at(zip, record)? != ZIP64_END_SIGNATURE {
            return Err(PackageError::NotZip);
        }
        let on_disk = u64_at(zip, record + 24)?;
        let entries = u64_at(zip, record + 32)?;
        if on_disk != entries {
            return Err(PackageError::NotZip);
        }
        let directory = Directory {
            entries,
            size: u64_at(zip, record + 40)?,
            offset: u64_at(zip, record + 48)?,
        };
        (directory, record as u64)
    } else {
        let directory = Directory {
            entries: u64::from(entries),
            size: u64::from(size),
            offset: u64::from(offset),
        };
        (directory, end as u64)
    };
    if directory.offset.checked_add(directory.size) != Some(limit) {
        return Err(PackageError::NotZip);
    }
    Ok(directory)
}

/// The end record whose comment runs exactly to the end of the file.
fn find_end(zip: &[u8]) -> Option<usize> {
    let last = zip.len().checked_sub(END_LENGTH)?;
    let first = last.saturating_sub(usize::from(u16::MAX));
    (first..=last).rev().find(|&at| {
        u32_at(zip, at).ok() == Some(END_SIGNATURE)
            && u16_at(zip, at + 20)
                .is_ok_and(|comment| at + END_LENGTH + usize::from(comment) == zip.len())
    })
}

fn central_entry(zip: &[u8], at: u64, end: u64) -> Result<CentralEntry<'_>, PackageError> {
    let start = index(at)?;
    if at + CENTRAL_LENGTH as u64 > end || u32_at(zip, start)? != CENTRAL_SIGNATURE {
        return Err(PackageError::NotZip);
    }
    let made_by = u16_at(zip, start + 4)?;
    let flags = u16_at(zip, start + 8)?;
    let method = u16_at(zip, start + 10)?;
    let crc = u32_at(zip, start + 16)?;
    let mut packed = u64::from(u32_at(zip, start + 20)?);
    let mut unpacked = u64::from(u32_at(zip, start + 24)?);
    let name_length = usize::from(u16_at(zip, start + 28)?);
    let extra_length = usize::from(u16_at(zip, start + 30)?);
    let comment_length = usize::from(u16_at(zip, start + 32)?);
    let disk = u16_at(zip, start + 34)?;
    let external = u32_at(zip, start + 38)?;
    let mut local = u64::from(u32_at(zip, start + 42)?);
    let name_start = start + CENTRAL_LENGTH;
    let extra_start = name_start + name_length;
    let next = (extra_start + extra_length + comment_length) as u64;
    if next > end
        || disk != 0
        || flags & ENCRYPTED_FLAG != 0
        || ![STORED, DEFLATED].contains(&method)
    {
        return Err(PackageError::NotZip);
    }
    let name = &zip[name_start..extra_start];
    if let Some(mut fields) = zip64_extra(&zip[extra_start..extra_start + extra_length]) {
        for value in [&mut unpacked, &mut packed, &mut local] {
            if *value == u64::from(u32::MAX) {
                *value = take_u64(&mut fields).ok_or(PackageError::NotZip)?;
            }
        }
    }
    Ok(CentralEntry {
        name,
        host: made_by.to_be_bytes()[0],
        flags,
        method,
        crc,
        external,
        packed,
        unpacked,
        local,
        next,
    })
}

/// The ZIP64 extended information in an extra field, if there is one.
fn zip64_extra(mut extra: &[u8]) -> Option<&[u8]> {
    while extra.len() >= 4 {
        let id = u16::from_le_bytes([extra[0], extra[1]]);
        let length = usize::from(u16::from_le_bytes([extra[2], extra[3]]));
        let data = extra.get(4..4 + length)?;
        if id == ZIP64_EXTRA {
            return Some(data);
        }
        extra = &extra[4 + length..];
    }
    None
}

fn take_u64(fields: &mut &[u8]) -> Option<u64> {
    let (value, rest) = fields.split_first_chunk::<8>()?;
    *fields = rest;
    Some(u64::from_le_bytes(*value))
}

/// The entry's local header names it the same way, with the same method and flags, and its
/// data lies before the directory, as unpacking expects; where the entry starts and ends.
///
/// A data descriptor puts the CRC and sizes after the data. Finder's Compress and `ditto`
/// write one with deflated entries, which end on their own; a stored entry with one can't be
/// delimited without the directory, so readers could disagree about it.
fn check_local_header(
    zip: &[u8],
    entry: &CentralEntry,
    directory: u64,
) -> Result<(u64, u64), PackageError> {
    let start = index(entry.local)?;
    if entry.local + LOCAL_LENGTH as u64 > directory || u32_at(zip, start)? != LOCAL_SIGNATURE {
        return Err(PackageError::NotZip);
    }
    let flags = u16_at(zip, start + 6)?;
    let method = u16_at(zip, start + 8)?;
    let kept = ENCRYPTED_FLAG | DESCRIPTOR_FLAG;
    let described = entry.flags & DESCRIPTOR_FLAG != 0;
    if method != entry.method
        || flags & kept != entry.flags & kept
        || (described && entry.method != DEFLATED)
    {
        return Err(PackageError::NotZip);
    }
    let name_length = usize::from(u16_at(zip, start + 26)?);
    let extra_length = usize::from(u16_at(zip, start + 28)?);
    let name_start = start + LOCAL_LENGTH;
    let data = (name_start + name_length + extra_length) as u64;
    let data_end = data
        .checked_add(entry.packed)
        .filter(|end| *end <= directory)
        .ok_or(PackageError::NotZip)?;
    if zip.get(name_start..name_start + name_length) != Some(entry.name) {
        return Err(PackageError::NotZip);
    }
    let end = if described {
        data_end + descriptor_length(zip, index(data_end)?, entry)?
    } else {
        data_end
    };
    Ok((entry.local, end))
}

/// How long the data descriptor at `at` is, if it repeats the directory's CRC and sizes
/// exactly: an optional signature, the CRC, then both sizes in 4 bytes each (8 with ZIP64).
fn descriptor_length(zip: &[u8], at: usize, entry: &CentralEntry) -> Result<u64, PackageError> {
    let signature = if u32_at(zip, at)? == DESCRIPTOR_SIGNATURE {
        4
    } else {
        0
    };
    let crc_at = at + signature;
    if u32_at(zip, crc_at)? != entry.crc {
        return Err(PackageError::NotZip);
    }
    let sizes = crc_at + 4;
    let expected = (entry.packed, entry.unpacked);
    let narrow = (
        u64::from(u32_at(zip, sizes)?),
        u64::from(u32_at(zip, sizes + 4)?),
    );
    let size_bytes = if narrow == expected {
        8
    } else if (u64_at(zip, sizes)?, u64_at(zip, sizes + 8)?) == expected {
        16
    } else {
        return Err(PackageError::NotZip);
    };
    Ok((signature + 4 + size_bytes) as u64)
}

/// Nothing before the first entry, between two entries or after the last one: every byte up to
/// the directory belongs to exactly one entry.
fn check_packing(mut spans: Vec<(u64, u64)>, directory: u64) -> Result<(), PackageError> {
    spans.sort_unstable();
    let mut next = 0;
    for (start, end) in spans {
        if start != next {
            return Err(PackageError::NotZip);
        }
        next = end;
    }
    if next != directory {
        return Err(PackageError::NotZip);
    }
    Ok(())
}

/// A plain file or folder: no symbolic link, device or other special file, and a kind that
/// agrees with the name.
fn is_regular(entry: &CentralEntry, is_directory: bool) -> bool {
    if !UNIX_HOSTS.contains(&entry.host) {
        return true;
    }
    match (entry.external >> 16) & MODE_TYPE {
        0 => true,
        MODE_FILE => !is_directory,
        MODE_DIRECTORY => is_directory,
        _ => false,
    }
}

/// The name without empty and `.` segments; refused when it is absolute, climbs out, or
/// carries a backslash or NUL.
fn normalize(name: &str) -> Result<String, PackageError> {
    let is_refused = name.is_empty()
        || name.starts_with('/')
        || name.contains(['\\', '\0'])
        || name.split('/').any(|segment| segment == "..");
    let segments: Vec<&str> = name
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if is_refused || segments.is_empty() {
        return Err(PackageError::Name(shown(name)));
    }
    Ok(segments.join("/"))
}

/// No file is also used as a folder by another entry.
fn check_tree(entries: &BTreeMap<String, bool>) -> Result<(), PackageError> {
    for path in entries.keys() {
        let mut parent = path.as_str();
        while let Some((above, _)) = parent.rsplit_once('/') {
            if entries.get(above) == Some(&false) {
                return Err(PackageError::Duplicate(shown(above)));
            }
            parent = above;
        }
    }
    Ok(())
}

/// `install.sh` at the root, or in the one top folder holding everything else but `__MACOSX`.
fn check_layout(entries: &BTreeMap<String, bool>) -> Result<(), PackageError> {
    let root = if entries.contains_key("install.sh") {
        String::new()
    } else {
        let tops: BTreeSet<&str> = entries
            .keys()
            .map(|path| path.split('/').next().unwrap_or(path))
            .filter(|top| *top != MAC_METADATA)
            .collect();
        match tops.into_iter().collect::<Vec<_>>().as_slice() {
            [top] if entries.get(*top) != Some(&false) => format!("{top}/"),
            _ => return Err(PackageError::NoInstallScript),
        }
    };
    match entries.get(&format!("{root}install.sh")) {
        Some(false) => {}
        Some(true) => return Err(PackageError::ScriptNotFile("install.sh")),
        None => return Err(PackageError::NoInstallScript),
    }
    if entries.get(&format!("{root}uninstall.sh")) == Some(&true) {
        return Err(PackageError::ScriptNotFile("uninstall.sh"));
    }
    Ok(())
}

fn shown(name: &str) -> String {
    if name.chars().count() <= SHOWN_NAME {
        return name.to_owned();
    }
    let mut short: String = name.chars().take(SHOWN_NAME - 1).collect();
    short.push('…');
    short
}

fn index(offset: u64) -> Result<usize, PackageError> {
    usize::try_from(offset).map_err(|_| PackageError::NotZip)
}

fn u16_at(zip: &[u8], at: usize) -> Result<u16, PackageError> {
    zip.get(at..at + 2)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or(PackageError::NotZip)
}

fn u32_at(zip: &[u8], at: usize) -> Result<u32, PackageError> {
    zip.get(at..at + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or(PackageError::NotZip)
}

fn u64_at(zip: &[u8], at: usize) -> Result<u64, PackageError> {
    zip.get(at..at + 8)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or(PackageError::NotZip)
}

#[cfg(any(test, feature = "fake"))]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
