use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub(super) const MAX_FILE: u64 = 512 * 1024 * 1024;

pub(super) struct Directory {
    pub path: PathBuf,
    #[cfg_attr(windows, allow(dead_code))]
    handle: File,
}

impl Directory {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_DIRECTORY);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0220_0000).share_mode(3);
        }
        let handle = options.open(path)?;
        if !handle.metadata()?.is_dir() || cm_platform::is_reparse(&handle.metadata()?) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self {
            path: path.to_owned(),
            handle,
        })
    }

    pub fn child(&self, name: &str, create: bool) -> io::Result<Self> {
        validate_name(name)?;
        #[cfg(unix)]
        {
            use nix::fcntl::{OFlag, openat};
            use nix::sys::stat::{Mode, mkdirat};
            if create {
                match mkdirat(&self.handle, name, Mode::from_bits_truncate(0o700)) {
                    Ok(()) | Err(nix::errno::Errno::EEXIST) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            let handle = File::from(openat(
                &self.handle,
                name,
                OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
                Mode::empty(),
            )?);
            Ok(Self {
                path: self.path.join(name),
                handle,
            })
        }
        #[cfg(windows)]
        {
            let path = self.path.join(name);
            if create {
                cm_platform::create_private_dir(&path).map_err(io::Error::other)?;
            }
            Self::open(&path)
        }
    }

    pub fn entries(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.path)?.take(20_001) {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str() {
                names.push(name.to_owned());
            }
        }
        if names.len() > 20_000 {
            return Err(io::Error::other("session directory entry limit exceeded"));
        }
        names.sort();
        Ok(names)
    }

    pub fn open_file(&self, name: &str, append: bool) -> io::Result<File> {
        validate_name(name)?;
        #[cfg(unix)]
        let file = {
            use nix::fcntl::{OFlag, openat};
            use nix::sys::stat::Mode;
            let flags = if append {
                OFlag::O_RDWR | OFlag::O_APPEND | OFlag::O_CREAT
            } else {
                OFlag::O_RDONLY
            };
            File::from(openat(
                &self.handle,
                name,
                flags | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC,
                Mode::from_bits_truncate(0o600),
            )?)
        };
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut options = OpenOptions::new();
            options.read(true).custom_flags(0x0020_0000).share_mode(3);
            if append {
                options.append(true).create(true);
            }
            options.open(self.path.join(name))?
        };
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || cm_platform::is_reparse(&metadata)
            || cm_platform::file_link_count(&file)? != 1
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if metadata.len() > MAX_FILE {
            return Err(super::records::rejected(super::records::Rejection::Limit));
        }
        Ok(file)
    }

    pub fn create_file(&self, name: &str) -> io::Result<File> {
        validate_name(name)?;
        #[cfg(unix)]
        let file = {
            use nix::fcntl::{OFlag, openat};
            use nix::sys::stat::Mode;
            File::from(openat(
                &self.handle,
                name,
                OFlag::O_RDWR
                    | OFlag::O_APPEND
                    | OFlag::O_CREAT
                    | OFlag::O_EXCL
                    | OFlag::O_NOFOLLOW
                    | OFlag::O_NONBLOCK
                    | OFlag::O_CLOEXEC,
                Mode::from_bits_truncate(0o600),
            )?)
        };
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            OpenOptions::new()
                .read(true)
                .append(true)
                .create_new(true)
                .custom_flags(0x0020_0000)
                .share_mode(7)
                .open(self.path.join(name))?
        };
        if !file.metadata()?.is_file() || cm_platform::file_link_count(&file)? != 1 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(file)
    }

    pub fn append_file(&self, name: &str) -> io::Result<(File, bool)> {
        match self.create_file(name) {
            Ok(file) => Ok((file, true)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                self.open_file(name, true).map(|file| (file, false))
            }
            Err(error) => Err(error),
        }
    }

    pub fn rewrite_file(&self, name: &str) -> io::Result<File> {
        validate_name(name)?;
        #[cfg(unix)]
        let file = {
            use nix::fcntl::{OFlag, openat};
            use nix::sys::stat::Mode;
            File::from(openat(
                &self.handle,
                name,
                OFlag::O_RDWR | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC,
                Mode::empty(),
            )?)
        };
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(0x0020_0000)
                .share_mode(3)
                .open(self.path.join(name))?
        };
        if !file.metadata()?.is_file()
            || cm_platform::is_reparse(&file.metadata()?)
            || cm_platform::file_link_count(&file)? != 1
            || file.metadata()?.len() > MAX_FILE
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(file)
    }

    pub fn remove_owned(&self, name: &str, file: &File) -> io::Result<()> {
        let opened = self.open_file(name, false)?;
        if cm_platform::file_identity(&opened)? != cm_platform::file_identity(file)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        #[cfg(unix)]
        {
            nix::unistd::unlinkat(&self.handle, name, nix::unistd::UnlinkatFlags::NoRemoveDir)?;
            Ok(())
        }
        #[cfg(windows)]
        {
            drop(opened);
            fs::remove_file(self.path.join(name))
        }
    }

    /// A copy-on-write clone of `source` as the new file `name`, where the volume can clone.
    pub fn clone_file(&self, name: &str, source: &File) -> io::Result<File> {
        validate_name(name)?;
        cm_platform::clone_file_into(source, &self.handle, name)?;
        self.open_file(name, false)
    }

    /// Removes the entry `name` itself (a link, never what it points to); not directories.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        validate_name(name)?;
        #[cfg(unix)]
        {
            nix::unistd::unlinkat(&self.handle, name, nix::unistd::UnlinkatFlags::NoRemoveDir)?;
            Ok(())
        }
        #[cfg(windows)]
        {
            fs::remove_file(self.path.join(name))
        }
    }

    /// Replaces `to` with `from`, both in this directory.
    pub fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        validate_name(from)?;
        validate_name(to)?;
        #[cfg(unix)]
        {
            nix::fcntl::renameat(&self.handle, from, &self.handle, to)?;
            Ok(())
        }
        #[cfg(windows)]
        {
            fs::rename(self.path.join(from), self.path.join(to))
        }
    }

    pub fn archive(&self, name: &str, archive: &Directory) -> io::Result<()> {
        validate_name(name)?;
        let destination = format!("{}-{name}", uuid::Uuid::new_v4());
        #[cfg(unix)]
        {
            nix::fcntl::renameat(&self.handle, name, &archive.handle, destination.as_str())?;
            Ok(())
        }
        #[cfg(windows)]
        {
            fs::rename(self.path.join(name), archive.path.join(destination))
        }
    }
}

pub(super) fn read_small(file: &File, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = file;
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(super::records::rejected(super::records::Rejection::Limit));
    }
    Ok(bytes)
}

pub(super) fn copy_append(mut source: &File, mut target: &File) -> io::Result<u64> {
    source.seek(SeekFrom::Start(0))?;
    let length = source.metadata()?.len();
    if cm_platform::file_link_count(target)? != 1
        || target.metadata()?.len().saturating_add(length) > MAX_FILE
    {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let copied = io::copy(&mut source.take(length), &mut target)?;
    if copied != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    target.sync_data()?;
    Ok(copied)
}

fn validate_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}
