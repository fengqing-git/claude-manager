//! Listing directories. Each open directory reads through its own fd into a bounded snapshot, and
//! the guest's offset is an index into that snapshot.

use std::collections::HashSet;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nix::dir::{Dir, Type};
use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag};
use nix::sys::stat::{Mode, fstat, fstatat};
use nix::unistd::fsync;
use parking_lot::Mutex;

use super::attr::{self, reported_ino};
use super::entry_ops::Entry;
use super::handles::HandleKind;
use super::hidden::{HiddenHere, fold};
use super::name::Name;
use super::share::ShareState;
use super::view_ops::ViewRoot;
use super::{FsResult, NodeId, ROOT_NODE, SharedTree};

/// `DT_DIR`, identical on Linux and macOS (as are the other `DT_*` values used here).
const DT_DIR: u32 = 4;
const VIRTUAL_ROOT_INO: u64 = 1;

/// One name in a listing, as the wire needs it.
pub(crate) struct DirItem<'a> {
    pub(crate) name: &'a [u8],
    pub(crate) ino: u64,
    pub(crate) kind: u32,
    /// The offset to ask for to continue after this item.
    pub(crate) next_offset: u64,
    /// READDIRPLUS only. `None` means the guest was given no lookup on this name.
    pub(crate) entry: Option<Entry>,
}

/// Collects a reply. `fits` comes before `push` so that a lookup is only counted for an item that
/// will actually reach the guest.
pub(crate) trait DirSink {
    fn fits(&self, name_len: usize) -> bool;
    fn push(&mut self, item: DirItem<'_>);
}

enum Source {
    VirtualRoot,
    Host {
        dir: Dir,
        dev: u64,
        ino: u64,
    },
    /// A conversation view's root: the account's own folder, joined with the library folders
    /// the view shows.
    Union {
        own: Dir,
        library: Dir,
        root: ViewRoot,
        dev: u64,
        ino: u64,
    },
}

impl Source {
    fn fds(&self) -> usize {
        match self {
            Self::VirtualRoot => 0,
            Self::Host { .. } => 1,
            Self::Union { .. } => 2,
        }
    }
}

struct SnapshotItem {
    name: Box<[u8]>,
    ino: u64,
    kind: u32,
}

struct Snapshot {
    items: Vec<SnapshotItem>,
    bytes: usize,
    budget: Arc<AtomicUsize>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        self.budget.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

pub(crate) struct DirCursor {
    source: Source,
    snapshot: Option<Snapshot>,
}

type OpenDirectory = (Arc<Mutex<DirCursor>>, Option<Arc<ShareState>>);

fn snapshot_cost(name: &[u8]) -> usize {
    size_of::<SnapshotItem>() + name.len()
}

fn dot_items(ino: u64) -> Vec<SnapshotItem> {
    let item = |name: &[u8]| SnapshotItem {
        name: name.into(),
        ino,
        kind: DT_DIR,
    };
    vec![item(b"."), item(b"..")]
}

fn entry_kind(kind: Option<Type>) -> u32 {
    match kind {
        Some(Type::Fifo) => 1,
        Some(Type::CharacterDevice) => 2,
        Some(Type::Directory) => DT_DIR,
        Some(Type::BlockDevice) => 6,
        Some(Type::File) => 8,
        Some(Type::Symlink) => 10,
        Some(Type::Socket) => 12,
        None => 0,
    }
}

impl SharedTree {
    pub(crate) fn open_directory(&self, node: NodeId) -> FsResult<u64> {
        if node == ROOT_NODE {
            return self.add_directory_handle(node, None, Source::VirtualRoot, None);
        }
        // A listing fd of its own, and perhaps the node's fd as its pin.
        self.require_handle_room(2)?;
        let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        if let Some(root) = self.view_root(node) {
            let base = root.share.root_fd.clone();
            let stat = fstat(&base)?;
            let own = self.open_at_with_room(&base, b".", flags, Mode::empty())?;
            let library = &root.library.root_fd;
            let library = self.open_at_with_room(library, b".", flags, Mode::empty())?;
            let dev = attr::device(&stat);
            let share = root.share.clone();
            let source = Source::Union {
                own: Dir::from_fd(own)?,
                library: Dir::from_fd(library)?,
                root,
                dev,
                ino: reported_ino(dev, stat.st_ino),
            };
            return self.add_directory_handle(node, Some(share), source, Some(base));
        }
        let (share, base) = self.directory(node)?;
        let stat = fstat(&base)?;
        let fd = self.open_at_with_room(&base, b".", flags, Mode::empty())?;
        let dev = attr::device(&stat);
        let source = Source::Host {
            dir: Dir::from_fd(fd)?,
            dev,
            ino: reported_ino(dev, stat.st_ino),
        };
        self.add_directory_handle(node, Some(share), source, Some(base))
    }

    fn add_directory_handle(
        &self,
        node: NodeId,
        share: Option<Arc<ShareState>>,
        source: Source,
        pin: Option<Arc<OwnedFd>>,
    ) -> FsResult<u64> {
        let fds = source.fds();
        let cursor = Arc::new(Mutex::new(DirCursor {
            source,
            snapshot: None,
        }));
        self.add_handle(node, share, HandleKind::Directory(cursor), fds, pin)
    }

    pub(crate) fn release_directory(&self, fh: u64) -> FsResult<()> {
        self.with_state(|state| state.release(fh, true))
    }

    pub(crate) fn sync_directory(&self, node: NodeId, fh: u64) -> FsResult<()> {
        let (cursor, _) = self.directory_handle(node, fh)?;
        match &cursor.lock().source {
            Source::VirtualRoot => Ok(()),
            Source::Host { dir, .. } | Source::Union { own: dir, .. } => fsync(dir.as_fd()),
        }
    }

    pub(crate) fn read_directory(
        &self,
        node: NodeId,
        fh: u64,
        offset: u64,
        has_entries: bool,
        sink: &mut dyn DirSink,
    ) -> FsResult<()> {
        let (cursor, share) = self.directory_handle(node, fh)?;
        let mut cursor = cursor.lock();
        // Offset 0 is a rewind, and a rewind must show what changed since the last pass.
        if offset == 0 || cursor.snapshot.is_none() {
            cursor.snapshot = None;
            let snapshot = self.take_snapshot(node, share.as_ref(), &mut cursor)?;
            cursor.snapshot = Some(snapshot);
        }
        let cursor = &*cursor;
        let Some(snapshot) = &cursor.snapshot else {
            return Ok(());
        };
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        for (index, item) in snapshot.items.iter().enumerate().skip(start) {
            if !sink.fits(item.name.len()) {
                break;
            }
            let entry = if has_entries {
                match self.entry_for_item(node, share.as_ref(), &cursor.source, item) {
                    Ok(entry) => entry,
                    // Gone since the snapshot was taken.
                    Err(Errno::ENOENT) => continue,
                    Err(_) => None,
                }
            } else {
                None
            };
            sink.push(DirItem {
                name: &item.name,
                ino: entry.map_or(item.ino, |entry| entry.attr.ino),
                kind: item.kind,
                next_offset: index as u64 + 1,
                entry,
            });
        }
        Ok(())
    }

    fn directory_handle(&self, node: NodeId, fh: u64) -> FsResult<OpenDirectory> {
        self.with_state(|state| {
            let handle = state.handles.get(fh).ok_or(Errno::ESTALE)?;
            if handle.node != node {
                return Err(Errno::EBADF);
            }
            match &handle.kind {
                HandleKind::Directory(cursor) => Ok((cursor.clone(), handle.share.clone())),
                HandleKind::File { .. } => Err(Errno::EBADF),
            }
        })
    }

    fn take_snapshot(
        &self,
        node: NodeId,
        share: Option<&Arc<ShareState>>,
        cursor: &mut DirCursor,
    ) -> FsResult<Snapshot> {
        let (items, bytes) = match &mut cursor.source {
            Source::VirtualRoot => {
                let shares: Vec<Arc<ShareState>> =
                    self.with_state(|state| state.shares.values().cloned().collect());
                let mut items = dot_items(VIRTUAL_ROOT_INO);
                let mut bytes = 0;
                for share in shares {
                    bytes += snapshot_cost(share.key.as_bytes());
                    items.push(SnapshotItem {
                        name: share.key.as_bytes().into(),
                        ino: reported_ino(share.root_dev, share.root_ino),
                        kind: DT_DIR,
                    });
                }
                (items, bytes)
            }
            Source::Host { dir, dev, ino } => {
                let (mut items, bytes) = scan(dir, *dev, *ino, self.limits.snapshot_bytes)?;
                let dropped = match share {
                    Some(share) => {
                        let here = self.with_state(|state| state.hidden_here(share, node));
                        drop_hidden(dir, *dev, &here, &mut items)
                    }
                    None => 0,
                };
                (items, bytes - dropped)
            }
            Source::Union {
                own,
                library,
                root,
                dev,
                ino,
            } => {
                let limit = self.limits.snapshot_bytes;
                let (mut items, own_bytes) = scan(own, *dev, *ino, limit)?;
                let (shown, library_bytes) = self.scan_library(library, root, limit - own_bytes)?;
                // The library wins a clash.
                let names: HashSet<&[u8]> = shown.iter().map(|item| &*item.name).collect();
                items.retain(|item| !names.contains(&*item.name));
                items.extend(shown);
                (items, own_bytes + library_bytes)
            }
        };
        let total = self.snapshot_bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
        if total > self.limits.total_snapshot_bytes {
            self.snapshot_bytes.fetch_sub(bytes, Ordering::Relaxed);
            return Err(Errno::ENOMEM);
        }
        Ok(Snapshot {
            items,
            bytes,
            budget: self.snapshot_bytes.clone(),
        })
    }

    /// The library folders a view shows, under the names it shows them by. A folder that cannot be
    /// judged is left out rather than failing the whole listing.
    fn scan_library(
        &self,
        dir: &mut Dir,
        root: &ViewRoot,
        byte_limit: usize,
    ) -> FsResult<(Vec<SnapshotItem>, usize)> {
        let mut items = Vec::new();
        let mut bytes = 0;
        for entry in dir.iter() {
            let entry = entry?;
            if !matches!(entry.file_type(), Some(Type::Directory) | None) {
                continue;
            }
            let Ok(host_name) = entry.file_name().to_str() else {
                continue;
            };
            if host_name == "." || host_name == ".." {
                continue;
            }
            let Some((name, folder)) = root.view.guest_name(host_name) else {
                continue;
            };
            if !self
                .shows(root, name.as_bytes(), host_name, folder)
                .unwrap_or(false)
            {
                continue;
            }
            bytes += snapshot_cost(name.as_bytes());
            if bytes > byte_limit {
                return Err(Errno::ENOMEM);
            }
            items.push(SnapshotItem {
                name: name.into_bytes().into(),
                ino: reported_ino(root.library.root_dev, entry.ino()),
                kind: DT_DIR,
            });
        }
        Ok((items, bytes))
    }

    /// Stats one listed name and counts a lookup on it. `.` and `..` get no node, which is what
    /// the FUSE protocol expects of them.
    fn entry_for_item(
        &self,
        parent: NodeId,
        share: Option<&Arc<ShareState>>,
        source: &Source,
        item: &SnapshotItem,
    ) -> FsResult<Option<Entry>> {
        if *item.name == *b"." || *item.name == *b".." {
            return Ok(None);
        }
        let Ok(name) = Name::new(&item.name) else {
            return Ok(None);
        };
        match (source, share) {
            (Source::VirtualRoot, _) => {
                let key = std::str::from_utf8(&item.name).map_err(|_| Errno::ENOENT)?;
                let share = self.with_state(|state| state.shares.get(key).cloned());
                let share = share.ok_or(Errno::ENOENT)?;
                self.register_share_root(&share).map(Some)
            }
            (Source::Host { dir, .. }, Some(share)) => {
                let stat = fstatat(dir.as_fd(), name.as_bytes(), AtFlags::AT_SYMLINK_NOFOLLOW)?;
                self.register(share, parent, name.as_bytes(), &stat)
                    .map(Some)
            }
            (Source::Host { .. }, None) => Ok(None),
            // Looked up again, so that the name leads where a LOOKUP would.
            (Source::Union { .. }, _) => self.lookup(parent, name).map(Some),
        }
    }
}

/// Leaves Claude Manager's hidden folders out of a listing, and says how many snapshot bytes
/// they took. A name whose inode number matches a hidden folder's is checked with a stat.
fn drop_hidden(dir: &Dir, device: u64, here: &HiddenHere, items: &mut Vec<SnapshotItem>) -> usize {
    if here.is_nothing() {
        return 0;
    }
    let candidates: HashSet<u64> = here
        .known
        .hidden
        .iter()
        .filter(|(hidden_device, _)| *hidden_device == device)
        .map(|(_, ino)| reported_ino(device, *ino))
        .collect();
    let is_hidden_folder = |name: &[u8]| {
        fstatat(dir.as_fd(), name, AtFlags::AT_SYMLINK_NOFOLLOW).is_ok_and(|found| {
            here.known
                .hidden
                .contains(&(attr::device(&found), found.st_ino))
        })
    };
    let mut dropped = 0;
    items.retain(|item| {
        if *item.name == *b"." || *item.name == *b".." {
            return true;
        }
        let is_hidden = here.is_all
            || here.names.contains(&fold(&item.name))
            || (candidates.contains(&item.ino) && is_hidden_folder(&item.name));
        if is_hidden {
            dropped += snapshot_cost(&item.name);
        }
        !is_hidden
    });
    dropped
}

/// Reads the directory from the start. `.` and `..` are made up rather than read, so that they
/// are always there and always first.
fn scan(
    dir: &mut Dir,
    device: u64,
    ino: u64,
    byte_limit: usize,
) -> FsResult<(Vec<SnapshotItem>, usize)> {
    let mut items = dot_items(ino);
    let mut bytes = 0;
    for entry in dir.iter() {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if name == b"." || name == b".." {
            continue;
        }
        bytes += snapshot_cost(name);
        if bytes > byte_limit {
            return Err(Errno::ENOMEM);
        }
        items.push(SnapshotItem {
            name: name.into(),
            ino: reported_ino(device, entry.ino()),
            kind: entry_kind(entry.file_type()),
        });
    }
    Ok((items, bytes))
}
