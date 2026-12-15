//! Where installed plugins live under the data folder, and the file operations that keep it
//! whole however suddenly the computer stops:
//!
//! ```text
//! plugins/
//!   installed.json            what is installed (`state.rs`), replaced in one rename
//!   .staging/<random>/        a package being unpacked; thrown away at every start
//!   .downloads/<sha256>/      a package being downloaded, resumed on the next try
//!   <id>/<version>+<build>/   a package, exactly its signed files, and beside them
//!       .cm-package.json      the signed document it was checked against
//!       .cm-component.cwasm   its component, compiled for this computer
//!   <id>/data/                the plugin's own data
//!   developer.json            developer mode's switch (`plugins/dev/mode.rs`)
//!   .dev-builds/<n>/          what a build from a folder made; thrown away at every start
//! ```
//!
//! A release folder appears whole, by one rename out of `.staging/`. No file of a package starts
//! with `.`, so the app's own files beside them never take the place of one.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::release::Release;

/// The signed document, in a release's folder.
pub(crate) const ENVELOPE: &str = ".cm-package.json";
/// The precompiled component, in a release's folder.
pub(crate) const COMPILED: &str = ".cm-component.cwasm";
const STATE: &str = "installed.json";
const STAGING: &str = ".staging";
const DOWNLOADS: &str = ".downloads";
const DATA: &str = "data";

#[derive(Debug, Clone)]
pub(crate) struct Layout {
    root: PathBuf,
}

impl Layout {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.join("plugins"),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn state_file(&self) -> PathBuf {
        self.root.join(STATE)
    }

    pub(crate) fn staging(&self) -> PathBuf {
        self.root.join(STAGING)
    }

    pub(crate) fn downloads(&self) -> PathBuf {
        self.root.join(DOWNLOADS)
    }

    /// Where the package with this hash downloads.
    pub(crate) fn download(&self, sha256: &str) -> PathBuf {
        self.downloads().join(sha256)
    }

    /// Everything of one plugin. `id` must have passed `names::is_plugin_id`.
    pub(crate) fn plugin(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub(crate) fn release(&self, id: &str, release: Release) -> PathBuf {
        self.plugin(id).join(release.folder())
    }

    pub(crate) fn data(&self, id: &str) -> PathBuf {
        self.plugin(id).join(DATA)
    }

    /// Makes the folders every operation needs; only the owner can open them.
    pub(crate) fn create(&self) -> io::Result<()> {
        for folder in [self.root.clone(), self.staging(), self.downloads()] {
            cm_platform::create_private_dir(&folder).map_err(io::Error::other)?;
        }
        Ok(())
    }

    /// A new empty folder to unpack into, removed when dropped unless kept.
    pub(crate) fn new_staging(&self) -> io::Result<tempfile::TempDir> {
        tempfile::Builder::new()
            .prefix("unpack-")
            .tempdir_in(self.staging())
    }
}

/// Moves a finished folder into place in one rename and makes the move last. A folder already
/// at `target` is replaced: nothing that is installed is ever there (`recover.rs` clears what
/// no record names).
pub(crate) fn publish(staged: tempfile::TempDir, target: &Path) -> io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("a release folder has a parent"))?;
    std::fs::create_dir_all(parent)?;
    remove_tree(target)?;
    let staged = staged.keep();
    if let Err(error) = std::fs::rename(&staged, target) {
        remove_tree(&staged)?;
        return Err(error);
    }
    sync_dir(parent)
}

/// Replaces `path` with `bytes` in one rename, so a reader finds the old or the new contents,
/// never part of either.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("a file to replace has a parent"))?;
    let mut file = tempfile::Builder::new()
        .prefix(".write-")
        .tempfile_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    sync_dir(parent)
}

/// Writes a new file and makes its contents last before anything names it.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::options().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Makes the names in a folder last. Windows has no handle for this; its renames already do.
pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Removes a file or folder and everything in it; nothing there is fine.
pub(crate) fn remove_tree(path: &Path) -> io::Result<()> {
    let removed = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_a_staged_folder_whole() {
        let data = tempfile::TempDir::new().unwrap();
        let layout = Layout::new(data.path());
        layout.create().unwrap();
        let staged = layout.new_staging().unwrap();
        std::fs::write(staged.path().join("plugin.wasm"), b"wasm").unwrap();
        let release = Release::new("1.2.0", 1).unwrap();
        let target = layout.release("5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10", release);
        publish(staged, &target).unwrap();
        assert_eq!(std::fs::read(target.join("plugin.wasm")).unwrap(), b"wasm");
        assert_eq!(
            std::fs::read_dir(layout.staging()).unwrap().count(),
            0,
            "nothing is left behind"
        );
    }

    #[test]
    fn replaces_a_folder_left_at_the_target() {
        let data = tempfile::TempDir::new().unwrap();
        let layout = Layout::new(data.path());
        layout.create().unwrap();
        let target = layout.root().join("target");
        std::fs::create_dir_all(target.join("old")).unwrap();
        let staged = layout.new_staging().unwrap();
        std::fs::write(staged.path().join("new"), b"").unwrap();
        publish(staged, &target).unwrap();
        assert!(target.join("new").exists());
        assert!(!target.join("old").exists());
    }

    #[test]
    fn writes_atomically_and_new_files_only_once() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        write_atomically(&path, b"one").unwrap();
        write_atomically(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        let new = folder.path().join("new");
        write_new(&new, b"x").unwrap();
        assert!(write_new(&new, b"y").is_err());
    }

    #[test]
    fn removing_what_is_not_there_is_fine() {
        let folder = tempfile::TempDir::new().unwrap();
        remove_tree(&folder.path().join("missing")).unwrap();
        let file = folder.path().join("file");
        std::fs::write(&file, b"").unwrap();
        remove_tree(&file).unwrap();
        assert!(!file.exists());
    }
}
