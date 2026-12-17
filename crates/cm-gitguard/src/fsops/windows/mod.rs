//! Local Windows files are accessed through pinned, non-reparse ancestor handles.
mod handles;
mod links;
#[cfg(test)]
mod tests;
mod write;

use super::{Contents, Kind, Meta};
use crate::paths;
use handles::{Parent, meta, missing, open};
pub(crate) use links::link_path;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::*;
pub(crate) use write::{place, place_link, replace, take};

pub(crate) fn inspect(path: &Path) -> io::Result<Option<Meta>> {
    let _parent = match Parent::open(path) {
        Ok(parent) => parent,
        Err(error) if missing(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    match open(path, FILE_READ_ATTRIBUTES, false, false) {
        Ok(file) => meta(&file).map(Some),
        Err(error) if missing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Contents> {
    let _parent = match Parent::open(path) {
        Ok(parent) => parent,
        Err(error) if missing(&error) => return Ok(Contents::Missing),
        Err(error) => return Err(error),
    };
    match open(path, GENERIC_READ, false, false) {
        Ok(file) => read_handle(&file, limit),
        Err(error) if missing(&error) => Ok(Contents::Missing),
        Err(error) => Err(error),
    }
}

fn read_handle(file: &File, limit: u64) -> io::Result<Contents> {
    let meta = meta(file)?;
    match meta.kind {
        Kind::Symlink => Ok(Contents::Link {
            target: links::read(file)?,
            meta,
        }),
        Kind::Directory | Kind::Other => Ok(Contents::Other(meta)),
        Kind::File => {
            if meta.size > limit {
                return Ok(Contents::TooLarge(meta));
            }
            let mut bytes = Vec::new();
            file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > limit {
                return Ok(Contents::TooLarge(meta));
            }
            Ok(Contents::File { bytes, meta })
        }
    }
}

pub(crate) fn list(path: &Path) -> io::Result<Option<Vec<(OsString, Kind)>>> {
    let _held = match handles::directories(path) {
        Ok(held) => held,
        Err(error) if missing(&error) || error.kind() == io::ErrorKind::PermissionDenied => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        handles::validate_component(&name)?;
        let kind = inspect(&path.join(&name))?.map_or(Kind::Other, |meta| meta.kind);
        entries.push((name, kind));
    }
    Ok(Some(entries))
}

pub(crate) fn last_change(path: &Path, root: &Path) -> io::Result<SystemTime> {
    let mut latest = UNIX_EPOCH;
    let mut current = Some(path);
    while let Some(here) = current {
        // As `paths::is_inside` compares: a path may name the root in another case.
        if paths::below(here, root).is_none_or(|parts| parts.is_empty()) {
            break;
        }
        if let Some(meta) = inspect(here)? {
            latest = latest.max(meta.changed);
        }
        current = here.parent();
    }
    Ok(latest)
}

fn temporary_name() -> OsString {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    OsString::from(format!(
        "{}{}-{}",
        super::TEMP_PREFIX,
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ))
}

fn child(parent: &Parent, name: &OsStr) -> PathBuf {
    parent.child(name)
}
