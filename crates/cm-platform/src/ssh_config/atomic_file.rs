//! Replacing a file through a rename, so nothing ever reads half of it.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Who may use the file once it is in place.
#[derive(Debug, Clone, Copy)]
pub(super) enum Access {
    /// The permission bits the file had; Windows files take their folder's access instead.
    Mode(#[cfg_attr(windows, allow(dead_code))] u32),
    /// The user alone.
    Private,
}

/// Puts `contents` at `path` in one step. The temporary file is created anew next to it, so
/// a link left under its name is never written through.
pub(super) fn replace(path: &Path, contents: &[u8], access: Access) -> io::Result<()> {
    let temporary = sibling(path);
    remove_if_present(&temporary)?;
    let written =
        write_new(&temporary, contents, access).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_new(path: &Path, contents: &[u8], access: Access) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mode = match access {
            Access::Mode(mode) => mode,
            Access::Private => 0o600,
        };
        options
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    match access {
        Access::Private => crate::protect_private_file(path, &file)?,
        // The mode given to open is narrowed by the umask.
        #[cfg(unix)]
        Access::Mode(mode) => {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        #[cfg(windows)]
        Access::Mode(_) => {}
    }
    file.sync_all()
}

/// A hidden name next to `path` for its temporary file.
fn sibling(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    path.with_file_name(format!(
        ".{name}.claude-manager-edit-{}",
        std::process::id()
    ))
}

pub(super) fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
