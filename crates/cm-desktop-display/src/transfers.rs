//! Files the person pastes or drops: sent ones are written into a folder of this session's
//! own, shared ones must lie in a shared folder (a virtiofs or FUSE mount).

use std::collections::HashMap;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use cm_desktop_wire::{MAX_FILE_BYTES, is_file_name};

/// Sent files one session keeps at most.
const MAX_SENT_FILES: usize = 1000;
/// Other sessions' leftovers older than this are removed at start.
pub(crate) const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub(crate) enum TransferError {
    #[error("a sent file's name is not a plain file name")]
    BadName,
    #[error("a sent file is over the size limit")]
    TooLarge,
    #[error("a transfer number was used twice")]
    Duplicate,
    #[error("too many sent files")]
    TooMany,
    #[error("a file chunk or end for a transfer that is not open")]
    Unknown,
    #[error("a sent file got more bytes than announced")]
    TooLong,
    #[error("a sent file ended before all its bytes arrived")]
    TooShort,
    #[error("writing a sent file failed")]
    Io(#[source] std::io::Error),
}

struct Active {
    file: File,
    folder: PathBuf,
    path: PathBuf,
    size: u64,
    written: u64,
}

pub(crate) struct Transfers {
    root: PathBuf,
    active: HashMap<u32, Active>,
    finished: HashMap<u32, PathBuf>,
}

impl Transfers {
    /// `root` is this session's own folder; it is made on the first file.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            active: HashMap::new(),
            finished: HashMap::new(),
        }
    }

    pub fn begin(&mut self, transfer: u32, name: &str, size: u64) -> Result<(), TransferError> {
        if !is_file_name(name) {
            return Err(TransferError::BadName);
        }
        if size > MAX_FILE_BYTES {
            return Err(TransferError::TooLarge);
        }
        if self.active.contains_key(&transfer) || self.finished.contains_key(&transfer) {
            return Err(TransferError::Duplicate);
        }
        if self.active.len() + self.finished.len() >= MAX_SENT_FILES {
            return Err(TransferError::TooMany);
        }
        let private = |path: &Path, recursive: bool| {
            DirBuilder::new()
                .recursive(recursive)
                .mode(0o700)
                .create(path)
        };
        private(&self.root, true).map_err(TransferError::Io)?;
        let folder = self.root.join(transfer.to_string());
        private(&folder, false).map_err(TransferError::Io)?;
        let path = folder.join(name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(TransferError::Io)?;
        self.active.insert(
            transfer,
            Active {
                file,
                folder,
                path,
                size,
                written: 0,
            },
        );
        Ok(())
    }

    pub fn chunk(&mut self, transfer: u32, bytes: &[u8]) -> Result<(), TransferError> {
        let active = self
            .active
            .get_mut(&transfer)
            .ok_or(TransferError::Unknown)?;
        let written = active.written + bytes.len() as u64;
        if written > active.size {
            self.abort(transfer);
            return Err(TransferError::TooLong);
        }
        if let Err(error) = active.file.write_all(bytes) {
            self.abort(transfer);
            return Err(TransferError::Io(error));
        }
        active.written = written;
        Ok(())
    }

    pub fn end(&mut self, transfer: u32) -> Result<(), TransferError> {
        let active = self
            .active
            .remove(&transfer)
            .ok_or(TransferError::Unknown)?;
        if active.written != active.size {
            let _ = std::fs::remove_dir_all(&active.folder);
            return Err(TransferError::TooShort);
        }
        self.finished.insert(transfer, active.path);
        Ok(())
    }

    /// The person cancelled: what arrived goes away.
    pub fn abort(&mut self, transfer: u32) {
        if let Some(active) = self.active.remove(&transfer) {
            let _ = std::fs::remove_dir_all(&active.folder);
        }
    }

    /// A file of this session that arrived whole.
    pub fn finished(&self, transfer: u32) -> Option<&Path> {
        self.finished.get(&transfer).map(PathBuf::as_path)
    }

    pub fn remove_all(&mut self) {
        self.active.clear();
        self.finished.clear();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Removes other sessions' folders under `parent` untouched for `age`.
pub(crate) fn remove_stale(parent: &Path, age: Duration) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let is_stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| now.duration_since(modified).is_ok_and(|since| since >= age));
        if is_stale && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Mount points of shared folders (virtiofs from the Mac, FUSE from Windows) in
/// `/proc/self/mountinfo` text.
pub(crate) fn shared_mounts(mountinfo: &str) -> Vec<PathBuf> {
    mountinfo
        .lines()
        .filter_map(|line| {
            let (mount, rest) = line.split_once(" - ")?;
            let point = mount.split(' ').nth(4)?;
            let kind = rest.split(' ').next()?;
            let is_shared = kind == "virtiofs" || kind == "fuse" || kind.starts_with("fuse.");
            let point = unescape(point);
            (is_shared && point != "/").then(|| PathBuf::from(point))
        })
        .collect()
}

/// `/proc` escapes spaces, tabs, newlines and backslashes in octal.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && let Some(octal) = text.get(index + 1..index + 4)
            && let Ok(value) = u8::from_str_radix(octal, 8)
        {
            out.push(value);
            index += 4;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A shared file's real path, when it exists and, links resolved, lies in a shared folder.
pub(crate) fn shared_path(path: &str, mounts: &[PathBuf]) -> Option<PathBuf> {
    let real = Path::new(path).canonicalize().ok()?;
    mounts
        .iter()
        .any(|mount| real.starts_with(mount))
        .then_some(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfers() -> (tempfile::TempDir, Transfers) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("session");
        (folder, Transfers::new(root))
    }

    #[test]
    fn keeps_a_whole_file() {
        let (_folder, mut transfers) = transfers();
        transfers.begin(1, "報告.pdf", 5).unwrap();
        transfers.chunk(1, b"ab").unwrap();
        transfers.chunk(1, b"cde").unwrap();
        transfers.end(1).unwrap();
        let path = transfers.finished(1).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"abcde");
        assert!(path.ends_with("1/報告.pdf"));
    }

    #[test]
    fn refuses_more_bytes_than_announced_and_drops_the_file() {
        let (_folder, mut transfers) = transfers();
        transfers.begin(1, "a.txt", 2).unwrap();
        assert!(matches!(
            transfers.chunk(1, b"abc"),
            Err(TransferError::TooLong)
        ));
        assert!(transfers.finished(1).is_none());
        assert!(matches!(transfers.end(1), Err(TransferError::Unknown)));
    }

    #[test]
    fn refuses_a_short_file_bad_names_and_reused_numbers() {
        let (_folder, mut transfers) = transfers();
        transfers.begin(1, "a.txt", 2).unwrap();
        assert!(matches!(transfers.end(1), Err(TransferError::TooShort)));
        assert!(matches!(
            transfers.begin(2, "../x", 1),
            Err(TransferError::BadName)
        ));
        transfers.begin(3, "b", 0).unwrap();
        assert!(matches!(
            transfers.begin(3, "c", 0),
            Err(TransferError::Duplicate)
        ));
    }

    #[test]
    fn an_abort_removes_what_arrived() {
        let (folder, mut transfers) = transfers();
        transfers.begin(7, "a.txt", 10).unwrap();
        transfers.chunk(7, b"abc").unwrap();
        transfers.abort(7);
        assert!(!folder.path().join("session/7").exists());
    }

    #[test]
    fn finds_shared_mounts() {
        let mountinfo = "\
22 1 252:1 / / rw,relatime shared:1 - ext4 /dev/vda1 rw
40 22 0:35 / /Users/me/My\\040Project rw,relatime shared:20 - virtiofs cm1 rw
41 22 0:36 / /mnt/win rw - fuse.sshfs host: rw
42 22 0:5 / /proc rw - proc proc rw";
        assert_eq!(
            shared_mounts(mountinfo),
            vec![
                PathBuf::from("/Users/me/My Project"),
                PathBuf::from("/mnt/win")
            ]
        );
    }

    #[test]
    fn a_shared_path_must_resolve_into_a_shared_folder() {
        let folder = tempfile::tempdir().unwrap();
        let share = folder.path().join("share");
        std::fs::create_dir(&share).unwrap();
        std::fs::write(share.join("a.txt"), b"x").unwrap();
        std::fs::write(folder.path().join("secret"), b"x").unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret"), share.join("link")).unwrap();
        let mounts = vec![share.canonicalize().unwrap()];
        let inside = share.join("a.txt");
        assert!(shared_path(inside.to_str().unwrap(), &mounts).is_some());
        let link = share.join("link");
        assert!(shared_path(link.to_str().unwrap(), &mounts).is_none());
        assert!(shared_path("/nonexistent/file", &mounts).is_none());
    }
}
