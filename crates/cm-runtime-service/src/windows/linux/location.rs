//! An account's files outside the data folder, opened as the person who asked.
//!
//! Every folder from the drive's root down is opened by the path of the open one above it, judged
//! on its own handle (`linux_location_policy`) and held without delete sharing until Linux exits.
//! QEMU gets the paths of these same handles, so nothing can take the place of what was judged.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use uuid::Uuid;
use windows_sys::Win32::Security::PSID;
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetVolumeInformationByHandleW, QueryDosDeviceW,
};

use super::{DISK_ACCESS, FOLDER_ACCESS, SEED_ACCESS};
use crate::linux_location_policy::{self as policy, Kind, Refusal, judged};
use crate::startup_diagnostics::StartupStage;
use crate::windows::{files, permissions};

pub(super) struct Opened {
    file: File,
    /// By volume GUID, as Windows reports it for the handle.
    path: String,
}

impl Opened {
    pub(super) fn path(&self) -> io::Result<PathBuf> {
        crate::launch_path::volume_path(&self.path)
    }
}

pub(super) struct Location {
    /// The account's folder with its drive letter, for Linux's environment.
    pub(super) directory: PathBuf,
    pub(super) folder: Opened,
    pub(super) disk: Opened,
    pub(super) seed: Opened,
    pub(super) variables: Opened,
    above: Vec<File>,
}

impl Location {
    /// Opens the files of `account` in the location at `storage`. `user` is the SID of the person
    /// who asked, `guest` that of the account's Linux.
    pub(super) fn open(storage: &str, account: Uuid, user: &str, guest: &str) -> io::Result<Self> {
        let root = judged(policy::root(storage)).at("read disk location path")?;
        let mut current = open_drive(&root[..2]).at("open drive of disk location")?;
        judged(policy::above(
            &permissions::read_access(&current.file)?,
            user,
            true,
        ))
        .at("check drive of disk location")?;
        let mut above = Vec::new();
        let mut names = root[3..].split('\\').peekable();
        while let Some(name) = names.next() {
            let next = open_inside(&current, name, Kind::Folder, files::open)
                .at("open folder of disk location")?;
            let access = permissions::read_access(&next.file)?;
            if names.peek().is_some() {
                judged(policy::above(&access, user, false))
                    .at("check folder above disk location")?;
            } else {
                judged(policy::private(&access, user, None, Kind::Folder))
                    .at("check disk location")?;
            }
            above.push(std::mem::replace(&mut current, next).file);
        }
        let account = account.to_string();
        let open = |parent: &Opened, name: &str, kind: Kind| -> io::Result<Opened> {
            let opened = open_inside(parent, name, kind, permissions::writable_handle)?;
            let access = permissions::read_access(&opened.file)?;
            judged(policy::private(&access, user, Some(guest), kind))?;
            if kind == Kind::File && opened.file.metadata()?.len() == 0 {
                judged(Err(Refusal::Empty))?;
            }
            Ok(opened)
        };
        let folder =
            open(&current, &account, Kind::Folder).at("open account folder in disk location")?;
        above.push(current.file);
        let disk = open(&folder, "disk.img", Kind::File).at("open root disk in disk location")?;
        let seed = open(&folder, "seed.img", Kind::File).at("open seed disk in disk location")?;
        let variables =
            open(&folder, "uefi-vars.fd", Kind::File).at("open UEFI variables in disk location")?;
        Ok(Self {
            directory: policy::join(&root, &account).into(),
            folder,
            disk,
            seed,
            variables,
            above,
        })
    }

    /// Gives the account's Linux its access to the folder and files, and reads back that it has
    /// that and nobody new has any.
    pub(super) fn grant(&self, sid: PSID, guest: &str, user: &str) -> io::Result<()> {
        let objects = [
            (&self.folder, FOLDER_ACCESS, Kind::Folder),
            (&self.disk, DISK_ACCESS, Kind::File),
            (&self.seed, SEED_ACCESS, Kind::File),
            (&self.variables, DISK_ACCESS, Kind::File),
        ];
        for (object, access, _) in objects {
            permissions::replace_grant(&object.file, sid, access, user)
                .at("grant access in disk location")?;
        }
        for object in [&self.disk, &self.variables] {
            permissions::low_integrity(&object.file).at("set low integrity in disk location")?;
        }
        for (object, access, kind) in objects {
            judged(policy::granted(
                &permissions::read_access(&object.file)?,
                user,
                guest,
                access,
                kind,
            ))
            .at("check access in disk location")?;
        }
        Ok(())
    }

    /// Refuses a path for QEMU that is not directly in the account's folder.
    pub(super) fn holds(&self, path: &Path) -> io::Result<()> {
        judged(if path.parent() == Some(Path::new(&self.folder.path)) {
            Ok(())
        } else {
            Err(Refusal::Elsewhere)
        })
    }

    /// What must stay open while Linux runs.
    pub(super) fn into_pins(self) -> Vec<File> {
        let mut pins = self.above;
        pins.extend([self.folder, self.disk, self.seed, self.variables].map(|opened| opened.file));
        pins
    }
}

/// Opens the root of the drive with `letter`, such as `D:`, if it is a local fixed disk.
fn open_drive(letter: &str) -> io::Result<Opened> {
    let target = policy::letter_target(drive_target(letter), || {
        drive_target(&cm_platform::system_drive()?)
    })?;
    judged(policy::drive_letter(&target))?;
    let root = format!("{letter}\\");
    judged(policy::fixed(drive_type(&root)?))?;
    open_volume(&root)
}

fn open_volume(root: &str) -> io::Result<Opened> {
    let file = permissions::drive_handle(Path::new(root)).or_else(not_plain)?;
    let path = files::volume_guid_path(&file)?;
    judged(policy::volume(
        &path,
        drive_type(&path)?,
        volume_flags(&file)?,
    ))?;
    Ok(Opened { file, path })
}

fn open_inside(
    parent: &Opened,
    name: &str,
    kind: Kind,
    open: fn(&Path, bool) -> io::Result<File>,
) -> io::Result<Opened> {
    let path = policy::join(&parent.path, name);
    let file = open(Path::new(&path), kind == Kind::Folder).or_else(not_plain)?;
    let path = files::volume_guid_path(&file)?;
    judged(policy::inside(&parent.path, name, &path))?;
    judged(policy::same_to_qemu(
        &path,
        &cm_platform::read_in_code_page(&path)?,
    ))?;
    Ok(Opened { file, path })
}

/// The openers refuse a link, a second name of a file and the wrong kind of file themselves, with
/// an error that has no Windows code.
fn not_plain(error: io::Error) -> io::Result<File> {
    if error.raw_os_error().is_some() {
        Err(error)
    } else {
        judged(Err(Refusal::NotPlain))
    }
}

/// What a drive letter stands for in the sign-in of the person this thread impersonates.
fn drive_target(letter: &str) -> io::Result<String> {
    let name = files::wide(OsStr::new(letter))?;
    let mut target = vec![0u16; 32768];
    // SAFETY: the name is terminated and the output holds the length passed.
    let length =
        unsafe { QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), target.len() as u32) };
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    // Several terminated strings, the one in effect first.
    let end = target
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(target.len());
    Ok(String::from_utf16_lossy(&target[..end]))
}

fn drive_type(root: &str) -> io::Result<u32> {
    let root = files::wide(OsStr::new(root))?;
    // SAFETY: the root path is terminated and outlives the call.
    Ok(unsafe { GetDriveTypeW(root.as_ptr()) })
}

fn volume_flags(root: &File) -> io::Result<u32> {
    let mut flags = 0;
    // SAFETY: the open handle is live; only the flags are asked for, every other output is null.
    if unsafe {
        GetVolumeInformationByHandleW(
            root.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(flags)
}

#[cfg(test)]
#[path = "location_tests.rs"]
mod tests;
