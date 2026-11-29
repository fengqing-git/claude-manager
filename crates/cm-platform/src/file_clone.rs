//! Copy-on-write clones from open handles, so no other file can be swapped in by path.
use std::fs::File;
use std::io;

/// Clones `source` into `directory` as `name`, which must not exist yet. Fails where the
/// platform or volume cannot clone (`ENOTSUP`, `EXDEV`, `Unsupported`); callers then copy.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn clone_file_into(source: &File, directory: &File, name: &str) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::fd::AsRawFd;

    // From <sys/clonefile.h>; the clone belongs to the caller, as a new file would.
    const CLONE_NOOWNERCOPY: u32 = 0x0002;

    let name = CString::new(name)?;
    // SAFETY: both descriptors are owned by live handles for the whole call, and `name` is a
    // NUL-terminated string that outlives it; fclonefileat keeps none of them.
    let result = unsafe {
        libc::fclonefileat(
            source.as_raw_fd(),
            directory.as_raw_fd(),
            name.as_ptr(),
            CLONE_NOOWNERCOPY,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clone_file_into(_source: &File, _directory: &File, _name: &str) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "copy-on-write clone is unavailable",
    ))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn clone_has_the_source_bytes_and_leaves_the_source_alone() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source");
        std::fs::write(&source_path, b"conversation").unwrap();
        let source = File::open(&source_path).unwrap();
        let handle = File::open(directory.path()).unwrap();
        clone_file_into(&source, &handle, "clone").unwrap();
        assert_eq!(
            std::fs::read(directory.path().join("clone")).unwrap(),
            b"conversation"
        );
        std::fs::write(&source_path, b"changed").unwrap();
        assert_eq!(
            std::fs::read(directory.path().join("clone")).unwrap(),
            b"conversation"
        );
        let again = clone_file_into(&source, &handle, "clone").unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
    }
}
