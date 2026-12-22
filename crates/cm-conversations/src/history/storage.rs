//! Where a conversation's records are: `<project folder>/<session>.jsonl`, and its subagents'
//! in `<project folder>/<session>/subagents/agent-<id>.jsonl`. Nothing is opened through a
//! link or waited on as a pipe. On Unix every step goes through a handle on the project folder,
//! which must still be the folder it was when first opened; Windows has no such handles in
//! std, so there each step looks at the path again and refuses links.

use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cm_chat_proto::is_session_id;

use super::error::HistoryError;
use super::strings::is_plain_name;

const MAX_AGENT_ID: usize = 64;

/// Tells a file or folder from another put in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Identity {
    device: u64,
    inode: u64,
}

impl Identity {
    /// As the Linux that holds the file numbers it.
    pub(crate) fn in_linux(device: u64, inode: u64) -> Self {
        Self { device, inode }
    }

    pub(crate) fn of(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            }
        }
        #[cfg(not(unix))]
        {
            // Without inodes, when it was made tells a replaced file from a grown one.
            let made = metadata
                .created()
                .ok()
                .and_then(|made| made.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |since| {
                    u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
                });
            Self {
                device: 0,
                inode: made,
            }
        }
    }

    /// As [`Self::of`], for an open file. On Windows a file made anew under the name of one just
    /// removed gets its time too (file system tunneling), so the volume's own number for it counts.
    #[cfg_attr(not(windows), allow(unused_variables))]
    pub(crate) fn of_file(file: &File, metadata: &Metadata) -> Self {
        #[cfg(windows)]
        if let Ok(information) = winapi_util::file::information(file) {
            return Self {
                device: information.volume_serial_number(),
                inode: information.file_index(),
            };
        }
        Self::of(metadata)
    }

    /// A number for cursors: the same while the file is the same.
    pub(crate) fn mark(&self) -> u64 {
        self.device.rotate_left(32) ^ self.inode
    }
}

/// What is known of a transcript besides its bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stat {
    pub(crate) identity: Identity,
    pub(crate) len: u64,
    pub(crate) modified: Option<SystemTime>,
    /// When the file was made: the time of records before any that says, the same however
    /// the file grows.
    pub(crate) created: Option<SystemTime>,
}

impl Stat {
    pub(crate) fn of(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            identity: Identity::of_file(file, &metadata),
            len: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
        })
    }
}

/// One conversation's storage on this computer.
#[derive(Debug, Clone)]
pub struct Storage {
    folder: PathBuf,
    session: String,
    identity: Identity,
}

impl Storage {
    /// The conversation `session` (a lower-case session id) in the project folder `folder`,
    /// which is opened once here to remember which folder it is.
    pub fn new(folder: &Path, session: &str) -> Result<Self, HistoryError> {
        if !is_session_id(session) {
            return Err(HistoryError::BadSession);
        }
        let identity = platform::folder_identity(folder).map_err(HistoryError::Folder)?;
        Ok(Self {
            folder: folder.to_owned(),
            session: session.to_owned(),
            identity,
        })
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The main transcript, a plain file.
    pub(crate) fn transcript(&self) -> Result<File, HistoryError> {
        let name = format!("{}.jsonl", self.session);
        platform::open_file(&self.folder, self.identity, &[], &name)
    }

    /// A subagent's own transcript; `agent` is checked to stay in its folder.
    pub(crate) fn subagent(&self, agent: &str) -> Result<File, HistoryError> {
        if !is_plain_name(agent, MAX_AGENT_ID) {
            return Err(HistoryError::NoItem);
        }
        let name = format!("agent-{agent}.jsonl");
        let folders = [self.session.as_str(), "subagents"];
        platform::open_file(&self.folder, self.identity, &folders, &name)
    }
}

fn plain_file(file: File) -> Result<File, HistoryError> {
    let metadata = file.metadata().map_err(HistoryError::Open)?;
    if metadata.is_file() {
        Ok(file)
    } else {
        Err(HistoryError::not_a_file())
    }
}

#[cfg(unix)]
mod platform {
    use nix::fcntl::{OFlag, open, openat};
    use nix::sys::stat::Mode;

    use super::*;

    const FOLDER: OFlag = OFlag::O_RDONLY
        .union(OFlag::O_CLOEXEC)
        .union(OFlag::O_DIRECTORY)
        .union(OFlag::O_NOFOLLOW);
    const FILE: OFlag = OFlag::O_RDONLY
        .union(OFlag::O_CLOEXEC)
        .union(OFlag::O_NOFOLLOW)
        .union(OFlag::O_NONBLOCK);

    fn open_folder(path: &Path) -> io::Result<File> {
        Ok(File::from(open(path, FOLDER, Mode::empty())?))
    }

    pub(super) fn folder_identity(path: &Path) -> io::Result<Identity> {
        Ok(Identity::of(&open_folder(path)?.metadata()?))
    }

    pub(super) fn open_file(
        root: &Path,
        identity: Identity,
        folders: &[&str],
        name: &str,
    ) -> Result<File, HistoryError> {
        let mut folder = open_folder(root).map_err(HistoryError::Folder)?;
        let opened = folder.metadata().map_err(HistoryError::Folder)?;
        if Identity::of(&opened) != identity {
            return Err(HistoryError::Replaced);
        }
        for step in folders {
            let inner = openat(&folder, *step, FOLDER, Mode::empty())
                .map_err(|error| HistoryError::Open(error.into()))?;
            folder = File::from(inner);
        }
        let file = openat(&folder, name, FILE, Mode::empty())
            .map_err(|error| HistoryError::Open(error.into()))?;
        plain_file(File::from(file))
    }
}

#[cfg(not(unix))]
mod platform {
    use std::fs;

    use super::*;

    fn folder_at(path: &Path) -> io::Result<Metadata> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_dir() {
            Ok(metadata)
        } else {
            Err(io::ErrorKind::NotADirectory.into())
        }
    }

    pub(super) fn folder_identity(path: &Path) -> io::Result<Identity> {
        Ok(Identity::of(&folder_at(path)?))
    }

    pub(super) fn open_file(
        root: &Path,
        identity: Identity,
        folders: &[&str],
        name: &str,
    ) -> Result<File, HistoryError> {
        let opened = folder_at(root).map_err(HistoryError::Folder)?;
        if Identity::of(&opened) != identity {
            return Err(HistoryError::Replaced);
        }
        let mut path = root.to_owned();
        for step in folders {
            path.push(step);
            folder_at(&path).map_err(HistoryError::Open)?;
        }
        path.push(name);
        if !fs::symlink_metadata(&path)
            .map_err(HistoryError::Open)?
            .is_file()
        {
            return Err(HistoryError::not_a_file());
        }
        plain_file(File::open(&path).map_err(HistoryError::Open)?)
    }
}
