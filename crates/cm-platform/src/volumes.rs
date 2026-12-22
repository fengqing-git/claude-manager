//! The volumes mounted on this Mac and their space (`docs/crew.md`〈機器與建置名額〉).
#![allow(unsafe_code)]

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Mounted between counting and listing.
const SPARE: usize = 16;
const MAX_MOUNTS: usize = 4096;
/// A volume name is at most 255 UTF-16 units, each up to three bytes of UTF-8, and a NUL.
const NAME_BYTES: usize = 768;

/// A mounted volume and its space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountedVolume {
    /// Where it is mounted, such as `/Volumes/Backup`.
    pub mount_point: PathBuf,
    /// What is mounted there, such as `/dev/disk3s5`.
    pub device: String,
    /// Its file system, such as `apfs` or `smbfs`.
    pub file_system: String,
    /// Bytes available to unprivileged users (`f_bavail * f_bsize`, saturating).
    pub available_bytes: u64,
    pub total_bytes: u64,
    /// On one of this computer's disks, rather than another computer's.
    pub is_local: bool,
    pub is_read_only: bool,
    /// Everyone who signs in counts as the owner of everything on it, as macOS has it for other
    /// disks than its own unless told otherwise.
    pub ignores_ownership: bool,
    /// Finder shows it: not a hidden part of the system.
    pub is_browsable: bool,
    /// Mounted on demand.
    pub is_automounted: bool,
}

/// Every mounted volume as the kernel last knew it: asking never waits on one, so the space of
/// another computer's may be out of date. `None` when the kernel does not say.
pub fn mounted_volumes() -> Option<Vec<MountedVolume>> {
    // SAFETY: without a buffer the call only counts.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let room = usize::try_from(count).ok().filter(|count| *count > 0)? + SPARE;
    if room > MAX_MOUNTS {
        return None;
    }
    let mut records: Vec<MaybeUninit<libc::statfs>> = Vec::with_capacity(room);
    records.resize_with(room, MaybeUninit::zeroed);
    let bytes = i32::try_from(room * size_of::<libc::statfs>()).ok()?;
    // SAFETY: `records` is writable for `bytes` bytes.
    let filled = unsafe { libc::getfsstat(records.as_mut_ptr().cast(), bytes, libc::MNT_NOWAIT) };
    let filled = usize::try_from(filled).ok().filter(|filled| *filled > 0)?;
    if filled >= room {
        // More than there was room for: some may be missing.
        return None;
    }
    Some(
        records[..filled]
            .iter()
            .map(|record| {
                // SAFETY: the kernel filled this record in, and it started zeroed.
                volume(unsafe { record.assume_init_ref() })
            })
            .collect(),
    )
}

/// The volume holding `path`, read now: on another computer's volume this waits for it.
/// Errors are the OS error, such as `NotFound`.
pub fn volume_space(path: &Path) -> io::Result<MountedVolume> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut record = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: `path` is NUL-terminated and `record` is valid for writing one `statfs` record.
    if unsafe { libc::statfs(path.as_ptr(), record.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the record started zeroed and statfs filled it in; every bit pattern is valid.
    Ok(volume(unsafe { record.assume_init_ref() }))
}

/// The volume an open file or folder is on.
pub(crate) fn volume_of(file: &File) -> io::Result<MountedVolume> {
    let mut record = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: the descriptor is open and `record` is valid for writing one `statfs` record.
    if unsafe { libc::fstatfs(file.as_raw_fd(), record.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the record started zeroed and fstatfs filled it in; every bit pattern is valid.
    Ok(volume(unsafe { record.assume_init_ref() }))
}

/// The name of the volume mounted at `mount_point`, as Finder shows it.
pub fn volume_name(mount_point: &Path) -> io::Result<String> {
    #[repr(C)]
    struct Answer {
        length: u32,
        name: libc::attrreference_t,
        rest: [u8; NAME_BYTES],
    }
    let path = CString::new(mount_point.as_os_str().as_bytes())?;
    // SAFETY: every field of the request is an integer, for which zero is valid.
    let mut asked: libc::attrlist = unsafe { std::mem::zeroed() };
    asked.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    asked.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_NAME;
    let mut answer = MaybeUninit::<Answer>::zeroed();
    // SAFETY: `path` is NUL-terminated, `asked` is a valid request, and `answer` is writable for
    // the size given.
    let result = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            (&raw mut asked).cast(),
            answer.as_mut_ptr().cast(),
            size_of::<Answer>(),
            libc::FSOPT_NOFOLLOW,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it started zeroed and the call filled in what it returned.
    let answer = unsafe { answer.assume_init_ref() };
    // The name starts this far after its reference, which follows the length.
    let unreadable = || io::Error::other("the volume's name is not where it should be");
    let start = usize::try_from(answer.name.attr_dataoffset)
        .ok()
        .and_then(|offset| offset.checked_sub(size_of::<libc::attrreference_t>()))
        .ok_or_else(unreadable)?;
    let length = usize::try_from(answer.name.attr_length).map_err(|_| unreadable())?;
    let bytes = answer
        .rest
        .get(start..start.saturating_add(length))
        .ok_or_else(unreadable)?;
    Ok(String::from_utf8_lossy(text(bytes)).into_owned())
}

fn volume(record: &libc::statfs) -> MountedVolume {
    let flag = |flag: libc::c_int| record.f_flags & flag.unsigned_abs() != 0;
    let block = u64::from(record.f_bsize);
    let chars = |chars: &[libc::c_char]| chars.iter().map(|&unit| unit as u8).collect::<Vec<u8>>();
    let name = |field: &[libc::c_char]| String::from_utf8_lossy(text(&chars(field))).into_owned();
    MountedVolume {
        mount_point: PathBuf::from(OsStr::from_bytes(text(&chars(&record.f_mntonname)))),
        device: name(&record.f_mntfromname),
        file_system: name(&record.f_fstypename),
        available_bytes: record.f_bavail.saturating_mul(block),
        total_bytes: record.f_blocks.saturating_mul(block),
        is_local: flag(libc::MNT_LOCAL),
        is_read_only: flag(libc::MNT_RDONLY),
        ignores_ownership: flag(libc::MNT_IGNORE_OWNERSHIP),
        is_browsable: !flag(libc::MNT_DONTBROWSE),
        is_automounted: flag(libc::MNT_AUTOMOUNTED),
    }
}

/// The bytes before the first NUL, or all of them.
fn text(bytes: &[u8]) -> &[u8] {
    bytes
        .iter()
        .position(|&byte| byte == 0)
        .map_or(bytes, |end| &bytes[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_mounted_volumes_with_the_system_ones_hidden() {
        let volumes = mounted_volumes().unwrap();
        let root = volumes
            .iter()
            .find(|volume| volume.mount_point == Path::new("/"))
            .unwrap();
        assert!(root.is_local && root.total_bytes > 0, "{root:?}");
        assert!(!root.ignores_ownership, "{root:?}");
        let data = volumes
            .iter()
            .find(|volume| volume.mount_point == Path::new("/System/Volumes/Data"));
        assert!(data.is_none_or(|data| !data.is_browsable), "{data:?}");
    }

    #[test]
    fn reads_the_space_of_the_volume_holding_a_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let volume = volume_space(dir.path()).unwrap();
        assert!(volume.mount_point.is_absolute(), "{volume:?}");
        assert!(volume.is_local && !volume.is_read_only, "{volume:?}");
        assert!(
            volume.available_bytes > 0 && volume.total_bytes >= volume.available_bytes,
            "{volume:?}"
        );
        let error = volume_space(&dir.path().join("missing")).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOENT));

        let opened = volume_of(&File::open(dir.path()).unwrap()).unwrap();
        assert_eq!(opened.mount_point, volume.mount_point);
        assert_eq!(opened.device, volume.device);
        assert!(opened.device.starts_with("/dev/"), "{opened:?}");
    }

    #[test]
    fn names_a_volume_as_finder_does() {
        let name = volume_name(Path::new("/")).unwrap();
        assert!(!name.is_empty() && !name.contains('\0'), "{name:?}");
        assert!(volume_name(Path::new("/no/such/volume")).is_err());
    }

    #[test]
    fn text_ends_at_the_first_nul() {
        assert_eq!(text(b"Backup\0\0x"), b"Backup");
        assert_eq!(text(b"Backup"), b"Backup");
        assert_eq!(text(b""), b"");
    }
}
