//! The shared folders as one file system: a virtual root with one directory per key.
//!
//! The guest is not trusted. Every host operation is a `*at` call on a verified directory fd with
//! one validated name and no symlink following, so nothing outside the shared roots is reachable.
//! Operations here return host errno values; the FUSE layer translates them for the guest.
#![cfg(target_os = "macos")]

mod attr;
mod attr_ops;
mod dir;
mod entry_ops;
mod fd_budget;
mod fd_cache;
mod fd_pressure;
mod file_ops;
mod handles;
mod hidden;
mod name;
mod nodes;
#[allow(unsafe_code)]
mod pages;
mod refusals;
mod resolve;
mod share;
mod state;
#[allow(unsafe_code)]
mod sys;
mod table;
mod view;
mod view_ops;
mod view_records;
mod xattr_ops;

use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Weak};

use nix::errno::Errno;
use parking_lot::Mutex;

pub(crate) use attr::Attr;
pub(crate) use attr_ops::{FsStats, SetAttr, TimeChange};
pub(crate) use dir::{DirItem, DirSink};
pub(crate) use entry_ops::{Entry, RenameMode};
pub(crate) use name::Name;
pub(crate) use refusals::Operation;
pub(crate) use xattr_ops::XattrWrite;

use hidden::HiddenFolders;
use state::State;

pub(crate) type NodeId = u64;
pub(crate) type FsResult<T> = Result<T, Errno>;

fn errno_of(error: &std::io::Error) -> Errno {
    error.raw_os_error().map_or(Errno::EIO, Errno::from_raw)
}

/// The virtual root's id, fixed by the FUSE protocol.
pub(crate) const ROOT_NODE: NodeId = 1;

const NODE_LIMIT: usize = 4 << 20;
const FD_CACHE_LIMIT: usize = 8192;
/// Open handles of any kind, for memory; most also count against the descriptor budget.
const HANDLE_LIMIT: usize = 1 << 20;
/// Descriptors kept out of reach of guest handles: the cache's plus some for the rest of the
/// process.
const RESERVED_FDS: u64 = 256;
const MIN_HANDLE_FDS: u64 = 64;
const SNAPSHOT_BYTES: usize = 128 << 20;
const TOTAL_SNAPSHOT_BYTES: usize = 512 << 20;

/// The guest user every shared file appears to belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
}

/// One shared folder. `path` must be canonical: a symlink anywhere along it is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub key: String,
    pub path: PathBuf,
    pub read_only: bool,
    pub conversations: Option<Conversations>,
}

/// Makes a share an account's conversation view (`docs/conversation-sync.md`): its root shows
/// the account's own project folders from `path` and the projects of its shared folders from
/// `library`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversations {
    /// Canonical, like a share's path.
    pub library: PathBuf,
    pub rules: cm_conversations::Rules,
    /// Gets one [`cm_conversations::Origin`] line per conversation the guest starts in the library.
    pub origin_log: PathBuf,
    pub account: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub(crate) nodes: usize,
    pub(crate) fd_cache: usize,
    pub(crate) handles: usize,
    /// Descriptors that open handles, and the nodes they keep reachable, may hold.
    pub(crate) handle_fds: usize,
    pub(crate) snapshot_bytes: usize,
    pub(crate) total_snapshot_bytes: usize,
}

impl Limits {
    /// Sizes the fd users to what the process may actually open.
    fn for_fd_limit(fd_limit: u64) -> Self {
        let fd_cache = FD_CACHE_LIMIT.min((fd_limit / 4) as usize);
        let handle_fds = fd_limit
            .saturating_sub(fd_cache as u64 + RESERVED_FDS)
            .max(MIN_HANDLE_FDS);
        Self {
            nodes: NODE_LIMIT,
            fd_cache,
            handles: HANDLE_LIMIT,
            handle_fds: handle_fds as usize,
            snapshot_bytes: SNAPSHOT_BYTES,
            total_snapshot_bytes: TOTAL_SNAPSHOT_BYTES,
        }
    }
}

/// See the module documentation. `replace` is in `share.rs`.
pub struct SharedTree {
    /// For what goes on after a call returned.
    me: Weak<Self>,
    owner: Owner,
    limits: Limits,
    state: Mutex<State>,
    snapshot_bytes: Arc<AtomicUsize>,
    hidden: HiddenFolders,
}

impl SharedTree {
    pub fn new(owner: Owner) -> Arc<Self> {
        Self::with_hidden(owner, Vec::new())
    }

    /// Also keeps the guest from seeing the `hidden` folders (absolute; they need not exist
    /// yet) inside any shared folder; see `hidden.rs`.
    ///
    /// Caps this process's open file limit, soft and hard, at its share of the system's file
    /// table (`fd_budget.rs`), for good: processes started after this inherit the cap.
    pub fn with_hidden(owner: Owner, hidden: Vec<PathBuf>) -> Arc<Self> {
        let (max_files, max_per_process) = sys::file_table();
        let budget = fd_budget::budget(max_files, max_per_process);
        let fd_limit = sys::cap_fd_limit(budget);
        let limits = Limits::for_fd_limit(fd_limit);
        tracing::info!(
            fd_limit,
            max_files,
            handle_fds = limits.handle_fds,
            fd_cache = limits.fd_cache,
            "capped the open files of the shared folders"
        );
        Self::build(owner, limits, HiddenFolders::new(hidden))
    }

    #[cfg(test)]
    pub(crate) fn with_limits(owner: Owner, limits: Limits) -> Arc<Self> {
        Self::build(owner, limits, HiddenFolders::new(Vec::new()))
    }

    fn build(owner: Owner, limits: Limits, hidden: HiddenFolders) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            owner,
            limits,
            state: Mutex::new(State::new(&limits)),
            snapshot_bytes: Arc::new(AtomicUsize::new(0)),
            hidden,
        })
    }

    /// Forgets all nodes and handles, for a new FUSE session. The share list stays.
    pub(crate) fn reset(&self) {
        self.with_state(State::reset);
    }

    /// Runs `body` under the lock, and closes whatever it let go of after releasing the lock:
    /// `close` can block on a network volume.
    fn with_state<R>(&self, body: impl FnOnce(&mut State) -> R) -> R {
        let mut state = self.state.lock();
        let result = body(&mut state);
        let garbage = state.take_garbage();
        let notes = state.take_notes();
        drop(state);
        drop(garbage);
        for note in notes {
            note.log();
        }
        result
    }
}

#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod view_tests;
