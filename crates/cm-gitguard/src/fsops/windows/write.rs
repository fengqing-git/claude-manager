//! Rename and delete act on the opened object, never on a subsequently replaced name.
#![allow(unsafe_code)]
use super::{
    Contents, Kind, Parent, child, handles, links, meta, missing, open, read_handle, temporary_name,
};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Storage::FileSystem::*;

struct Temporary {
    file: File,
    armed: bool,
}
impl Drop for Temporary {
    fn drop(&mut self) {
        if self.armed {
            let _ = handles::remove(&self.file);
        }
    }
}

fn written(parent: &Parent, bytes: &[u8], mode: u32) -> io::Result<Temporary> {
    let path = child(parent, &temporary_name());
    let mut file = Temporary {
        file: open(&path, GENERIC_READ | GENERIC_WRITE | DELETE, true, false)?,
        armed: true,
    };
    file.file.write_all(bytes)?;
    file.file.sync_all()?;
    if mode & 0o222 == 0 {
        let mut basic: FILE_BASIC_INFO = handles::info(&file.file, FileBasicInfo)?;
        basic.FileAttributes |= FILE_ATTRIBUTE_READONLY;
        // SAFETY: FileBasicInfo uses this fixed SDK structure; handle and buffer remain live.
        if unsafe {
            SetFileInformationByHandle(
                handles::handle(&file.file),
                FileBasicInfo,
                (&raw mut basic).cast(),
                std::mem::size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(file)
}

pub(crate) fn replace(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let parent = Parent::open(path)?;
    let mut temporary = written(&parent, bytes, mode)?;
    handles::rename(&temporary.file, &parent, &parent.name, true)?;
    temporary.armed = false;
    Ok(())
}

pub(crate) fn place(path: &Path, bytes: &[u8], mode: u32) -> io::Result<bool> {
    let parent = Parent::open(path)?;
    let mut temporary = written(&parent, bytes, mode)?;
    match handles::rename(&temporary.file, &parent, &parent.name, false) {
        Ok(()) => {
            temporary.armed = false;
            Ok(true)
        }
        Err(error) if matches!(error.raw_os_error(), Some(80 | 183)) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn place_link(path: &Path, target: &[u8]) -> io::Result<bool> {
    let parent = Parent::open(path)?;
    let mut temporary = Temporary {
        file: links::create(&child(&parent, &temporary_name()), target)?,
        armed: true,
    };
    match handles::rename(&temporary.file, &parent, &parent.name, false) {
        Ok(()) => {
            temporary.armed = false;
            Ok(true)
        }
        Err(error) if matches!(error.raw_os_error(), Some(80 | 183)) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn take(path: &Path, limit: u64) -> io::Result<Contents> {
    let parent = match Parent::open(path) {
        Ok(parent) => parent,
        Err(error) if missing(&error) => return Ok(Contents::Missing),
        Err(error) => return Err(error),
    };
    let file = match open(path, GENERIC_READ | DELETE, false, false) {
        Ok(file) => file,
        Err(error) if missing(&error) => return Ok(Contents::Missing),
        Err(error) => return Err(error),
    };
    if matches!(meta(&file)?.kind, Kind::Directory | Kind::Other) {
        return read_handle(&file, limit);
    }
    handles::rename(&file, &parent, &temporary_name(), false)?;
    let contents = match read_handle(&file, limit) {
        Ok(contents) => contents,
        Err(error) => {
            if let Err(restore) = handles::rename(&file, &parent, &parent.name, false) {
                tracing::error!(%restore, "could not restore unreadable staged file");
            }
            return Err(error);
        }
    };
    handles::remove(&file)?;
    Ok(contents)
}
