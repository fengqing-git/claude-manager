//! Byte paths written by Git use native Unix bytes or UTF-8 on Windows.
use std::borrow::Cow;
use std::ffi::OsStr;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub(crate) fn decode(bytes: &[u8]) -> io::Result<&OsStr> {
    use std::os::unix::ffi::OsStrExt;
    Ok(OsStr::from_bytes(bytes))
}

#[cfg(windows)]
pub(crate) fn decode(bytes: &[u8]) -> io::Result<&OsStr> {
    std::str::from_utf8(bytes)
        .map(OsStr::new)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Git path is not UTF-8"))
}

/// A pointer that git inside Linux may have written, as this computer names the place.
/// On Windows, Linux sees `C:\…` as `/mnt/cm-host/c/…`, so those paths go back to their
/// drive by the same rules the folders were shared with; anything else stays as written.
/// The Mac shares folders at their own paths.
#[cfg(windows)]
pub(crate) fn from_guest(path: &Path) -> Cow<'_, Path> {
    match path.to_str().and_then(cm_model::windows_host_path) {
        Some(host) => Cow::Owned(host.into()),
        None => Cow::Borrowed(path),
    }
}

#[cfg(not(windows))]
pub(crate) fn from_guest(path: &Path) -> Cow<'_, Path> {
    Cow::Borrowed(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn mac_paths_are_never_translated() {
        for path in ["/mnt/cm-host/c/Users/x/repo/.git", "/Users/x/repo/.git"] {
            assert_eq!(from_guest(Path::new(path)), Path::new(path));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_maps_only_well_formed_shared_drive_paths() {
        assert_eq!(
            from_guest(Path::new("/mnt/cm-host/c/Users/x/repo/.git/worktrees/cm-x")),
            Path::new(r"C:\Users\x\repo\.git\worktrees\cm-x")
        );
        // A whole drive can be shared, so its root maps too.
        assert_eq!(from_guest(Path::new("/mnt/cm-host/c")), Path::new(r"C:\"));
        for path in [
            "/mnt/cm-host/cc/Users/x/repo",
            "/mnt/cm-host/C/Users/x/repo",
            "/mnt/cm-host/c/Users/x/../x/repo",
            "/mnt/cm-host/c/Users/x/./repo",
            "/mnt/cm-host/c/Users//x",
            "/mnt/cm-host/c/Users/x/",
            "/mnt/cm-host/c/a\u{7}b",
            "/home/u/repo/.git",
            "../.git/worktrees/cm-x",
            r"C:\Users\x\repo\.git",
        ] {
            assert_eq!(from_guest(Path::new(path)), Path::new(path), "{path:?}");
        }
    }
}
