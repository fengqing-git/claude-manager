use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

pub fn open_without_links(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_reparse(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    Ok(file)
}

pub fn is_reparse(metadata: &Metadata) -> bool {
    #[cfg(unix)]
    {
        metadata.file_type().is_symlink()
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
}

pub fn protect_private_file(path: &Path, file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = path;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let handle = crate::windows::owner::open_to_protect(
            OpenOptions::new().custom_flags(0x0020_0000),
            path,
        )?;
        if crate::file_identity(file)? != crate::file_identity(&handle)?
            || is_reparse(&handle.metadata()?)
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "file was replaced",
            ));
        }
        crate::windows::security::PrivateSecurity::new()?.protect_file(&handle)
    }
}

pub fn check_private_file(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if is_reparse(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "reparse point",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.uid() != nix::unistd::geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "file is not private",
            ));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        crate::windows::security::check_private_handle(file)
    }
}

pub fn check_private_directory(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0220_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    check_private_file(&file)
}

/// Allows shared reads and only the fixed account container to write guest data.
pub fn check_owned_file(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if is_reparse(&metadata) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.uid() != nix::unistd::geteuid().as_raw() || metadata.mode() & 0o022 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        crate::windows::file_acl::check(file, crate::windows::file_acl::Policy::Owned)
    }
}

/// Like [`check_owned_file`], also accepting the access Chromium grants its network sandbox
/// inside a profile it has run in.
#[cfg(windows)]
pub fn check_browser_profile_file(file: &File) -> io::Result<()> {
    if is_reparse(&file.metadata()?) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    crate::windows::file_acl::check(file, crate::windows::file_acl::Policy::BrowserProfile)
}

/// Gives everything below a private folder the access of that folder instead of lists of its
/// own, the way an app's own files have it.
#[cfg(windows)]
pub fn inherit_private_access(root: &Path) -> io::Result<()> {
    check_private_directory(root)?;
    crate::windows::security::inherit_below(root)
}

pub fn check_owned_directory(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0220_0000).share_mode(3);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    check_owned_file(&file)
}
