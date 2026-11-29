#![allow(unsafe_code)]
use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, open, openat, readlinkat};
use nix::sys::stat::{Mode, SFlag, fstatat, mkdirat};
use nix::unistd::{UnlinkatFlags, symlinkat, unlinkat};
use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};
pub(in crate::sftp) struct Directory(File);
pub(in crate::sftp) fn identity(file: &File) -> io::Result<(u64, u64)> {
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino()))
}
pub(in crate::sftp) fn verify_regular(file: &File) -> io::Result<()> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "not a single-link shared file",
        ));
    }
    Ok(())
}
impl Directory {
    pub fn root(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(invalid());
        }
        let mut current = Self(File::from(open(
            Path::new("/"),
            OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_DIRECTORY,
            Mode::empty(),
        )?));
        for part in path.components() {
            match part {
                Component::Normal(name) => current = current.child(name)?,
                Component::RootDir => {}
                _ => return Err(invalid()),
            }
        }
        Ok(current)
    }
    pub fn file(&self) -> &File {
        &self.0
    }
    pub fn child(&self, name: &OsStr) -> io::Result<Self> {
        Ok(Self(File::from(openat(
            &self.0,
            name,
            OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW | OFlag::O_DIRECTORY,
            Mode::empty(),
        )?)))
    }
    pub fn open(&self, name: &OsStr, flags: u32) -> io::Result<File> {
        let mut options = OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK;
        options |= match (flags & 1 != 0, flags & 2 != 0) {
            (true, true) => OFlag::O_RDWR,
            (false, true) => OFlag::O_WRONLY,
            _ => OFlag::O_RDONLY,
        };
        for (bit, option) in [
            (4, OFlag::O_APPEND),
            (8, OFlag::O_CREAT),
            (32, OFlag::O_EXCL),
        ] {
            if flags & bit != 0 {
                options |= option;
            }
        }
        let file = File::from(openat(
            &self.0,
            name,
            options,
            Mode::from_bits_truncate(0o600),
        )?);
        verify_regular(&file)?;
        if flags & 16 != 0 {
            file.set_len(0)?;
        }
        Ok(file)
    }
    pub fn metadata(&self, name: &OsStr) -> io::Result<std::fs::Metadata> {
        // Metadata for symlinks is obtained using a verified parent path only for display;
        // all data operations still use openat with O_NOFOLLOW.
        let stat = fstatat(&self.0, name, AtFlags::AT_SYMLINK_NOFOLLOW)?;
        if SFlag::from_bits_truncate(stat.st_mode).contains(SFlag::S_IFLNK) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "use lstat_info for symlinks",
            ));
        }
        let options = if SFlag::from_bits_truncate(stat.st_mode).contains(SFlag::S_IFDIR) {
            OFlag::O_DIRECTORY
        } else {
            OFlag::empty()
        };
        File::from(openat(
            &self.0,
            name,
            OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | options,
            Mode::empty(),
        )?)
        .metadata()
    }
    pub fn metadata_with_identity(
        &self,
        name: &OsStr,
    ) -> io::Result<(std::fs::Metadata, (u64, u64))> {
        let meta = self.metadata(name)?;
        let identity = (meta.dev(), meta.ino());
        Ok((meta, identity))
    }
    /// The identity of `name` when it is a plain directory; a final symlink is not followed.
    pub fn probe(&self, name: &OsStr) -> io::Result<Option<(u64, u64)>> {
        match fstatat(&self.0, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
            Ok(stat) if stat.st_mode & libc::S_IFMT == libc::S_IFDIR => {
                // dev_t is signed on macOS: widen it the way MetadataExt::dev does.
                #[allow(clippy::unnecessary_cast)]
                let device = stat.st_dev as u64;
                Ok(Some((device, stat.st_ino)))
            }
            Ok(_) | Err(Errno::ENOENT) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    pub fn link(&self, name: &OsStr) -> io::Result<bool> {
        let stat = fstatat(&self.0, name, AtFlags::AT_SYMLINK_NOFOLLOW)?;
        Ok(SFlag::from_bits_truncate(stat.st_mode).contains(SFlag::S_IFLNK))
    }
    pub fn names(&self) -> io::Result<Vec<OsString>> {
        let dir = nix::dir::Dir::from_fd(OwnedFd::from(self.0.try_clone()?))?;
        let mut names = Vec::new();
        for entry in dir.into_iter() {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name != "." && name != ".." {
                names.push(name.to_owned());
                if names.len() > 100_000 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "directory exceeds listing limit",
                    ));
                }
            }
        }
        Ok(names)
    }
    pub fn mkdir(&self, name: &OsStr) -> io::Result<()> {
        Ok(mkdirat(&self.0, name, Mode::from_bits_truncate(0o755))?)
    }
    pub fn remove(&self, name: &OsStr, directory: bool) -> io::Result<()> {
        Ok(unlinkat(
            &self.0,
            name,
            if directory {
                UnlinkatFlags::RemoveDir
            } else {
                UnlinkatFlags::NoRemoveDir
            },
        )?)
    }
    pub fn read_link(&self, name: &OsStr) -> io::Result<OsString> {
        Ok(readlinkat(&self.0, name)?)
    }
    pub fn symlink(&self, name: &OsStr, target: &OsStr) -> io::Result<()> {
        Ok(symlinkat(target, &self.0, name)?)
    }
    pub fn rename(
        &self,
        old: &OsStr,
        target: &Directory,
        new: &OsStr,
        replace: bool,
    ) -> io::Result<()> {
        if replace {
            return Ok(nix::fcntl::renameat(&self.0, old, &target.0, new)?);
        }
        let old = CString::new(old.as_bytes()).map_err(|_| invalid())?;
        let new = CString::new(new.as_bytes()).map_err(|_| invalid())?;
        #[cfg(target_os = "macos")]
        // SAFETY: Both directory descriptors and NUL-terminated component strings stay live.
        let result = unsafe {
            libc::renameatx_np(
                self.0.as_raw_fd(),
                old.as_ptr(),
                target.0.as_raw_fd(),
                new.as_ptr(),
                libc::RENAME_EXCL,
            )
        };
        #[cfg(target_os = "linux")]
        // SAFETY: Both directory descriptors and NUL-terminated component strings stay live.
        let result = unsafe {
            libc::renameat2(
                self.0.as_raw_fd(),
                old.as_ptr(),
                target.0.as_raw_fd(),
                new.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
pub(in crate::sftp) fn mode(meta: &std::fs::Metadata) -> u32 {
    meta.mode() & 0o177777
}
pub(in crate::sftp) fn permissions(file: &File, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid local shared path")
}
