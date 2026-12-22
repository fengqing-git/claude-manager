//! The set of shared roots, and how it is replaced.

use std::collections::HashSet;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nix::fcntl::{OFlag, open};
use nix::sys::stat::{Mode, fstat};
use parking_lot::Mutex;

use super::attr::{self, Kind};
use super::hidden::{HiddenFolders, RelativePath};
use super::name::Name;
use super::refusals::Refusals;
use super::resolve::open_directory_at;
use super::state::State;
use super::view::View;
use super::{Share, SharedTree};

pub(crate) struct ShareState {
    /// The generation: unique for each time a key is added, so a key that comes back with
    /// another path or read-only flag cannot revive old nodes or handles.
    pub(super) id: u64,
    pub(super) key: String,
    pub(super) path: PathBuf,
    pub(super) read_only: bool,
    pub(super) root_fd: Arc<OwnedFd>,
    pub(super) root_dev: u64,
    pub(super) root_ino: u64,
    pub(super) role: Role,
    /// The hidden folders inside this share, relative to its root.
    pub(super) hidden: Vec<RelativePath>,
    /// What the log has heard of macOS refusing the helper here.
    pub(super) refusals: Mutex<Refusals>,
}

pub(super) enum Role {
    Folder,
    /// The account's own side of a conversation view. Its root joins `path` with `library`.
    View {
        view: Arc<View>,
        library: Arc<ShareState>,
    },
    /// The library behind a view: a generation of its own, so that library nodes and handles
    /// never mix with the account's and a rename between the two is cross-device.
    Library(Arc<View>),
}

impl ShareState {
    pub(super) fn library_view(&self) -> Option<&Arc<View>> {
        match &self.role {
            Role::Library(view) => Some(view),
            Role::Folder | Role::View { .. } => None,
        }
    }

    fn library_path(&self) -> Option<&Path> {
        match &self.role {
            Role::View { view, .. } => Some(&view.library),
            Role::Folder | Role::Library(_) => None,
        }
    }

    /// Every generation that goes away with this share.
    fn generations(&self) -> Vec<u64> {
        match &self.role {
            Role::View { library, .. } => vec![self.id, library.id],
            Role::Folder | Role::Library(_) => vec![self.id],
        }
    }
}

struct OpenedRoot {
    share: Share,
    root: Root,
    library: Option<Root>,
}

struct Root {
    fd: OwnedFd,
    dev: u64,
    ino: u64,
}

impl SharedTree {
    /// Replaces the whole set. A key whose path, read-only flag and conversation library are
    /// unchanged keeps its nodes and open handles; anything else counts as removed plus added.
    /// A kept conversation view takes on new rules in place, and only the library folders the
    /// new rules no longer map are revoked.
    ///
    /// Removal takes effect before this returns, touches no disk, and also revokes open handles.
    /// A host call already in progress on another thread is not waited for, because it could be
    /// stuck on an unresponsive disk. Adding blocks while opening the new roots, and for no more
    /// than a moment on a disk location that does not answer. On error nothing new is added, but
    /// removals stay applied.
    pub fn replace(&self, shares: Vec<Share>) -> io::Result<()> {
        let (additions, epoch) = self.with_state(|state| remove_unlisted(state, shares));
        let additions = additions?;

        let mut opened = Vec::with_capacity(additions.len());
        for share in additions {
            opened.push(open_share(share)?);
        }
        let mut roots: Vec<PathBuf> = self.with_state(|state| {
            let shares = state.shares.values();
            shares
                .flat_map(|share| [Some(share.path.as_path()), share.library_path()])
                .flatten()
                .map(Path::to_owned)
                .collect()
        });
        for OpenedRoot { share, .. } in &opened {
            roots.push(share.path.clone());
            roots.extend(share.conversations.iter().map(|view| view.library.clone()));
        }
        self.survey_hidden(&roots);

        self.with_state(|state| {
            if state.epoch != epoch {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "a newer replace took over while opening shared folders",
                ));
            }
            for opened in opened {
                let share = add_share(state, opened, &self.hidden);
                state.shares.insert(share.key.clone(), share);
            }
            Ok(())
        })
    }
}

fn add_share(state: &mut State, opened: OpenedRoot, hidden: &HiddenFolders) -> Arc<ShareState> {
    let mut next_id = || {
        let id = state.next_share_id;
        state.next_share_id += 1;
        id
    };
    let OpenedRoot {
        share,
        root,
        library,
    } = opened;
    let role = match (share.conversations, library) {
        (Some(conversations), Some(library)) => {
            let view = Arc::new(View::new(&conversations));
            let library = Arc::new(ShareState {
                id: next_id(),
                key: share.key.clone(),
                hidden: hidden.inside(&conversations.library),
                path: conversations.library,
                read_only: share.read_only,
                root_fd: Arc::new(library.fd),
                root_dev: library.dev,
                root_ino: library.ino,
                role: Role::Library(view.clone()),
                refusals: Mutex::default(),
            });
            Role::View { view, library }
        }
        _ => Role::Folder,
    };
    Arc::new(ShareState {
        id: next_id(),
        key: share.key,
        hidden: hidden.inside(&share.path),
        path: share.path,
        read_only: share.read_only,
        root_fd: Arc::new(root.fd),
        root_dev: root.dev,
        root_ino: root.ino,
        role,
        refusals: Mutex::default(),
    })
}

/// Drops every share not listed unchanged, updates kept views, and says which listed shares are
/// new.
fn remove_unlisted(state: &mut State, shares: Vec<Share>) -> (io::Result<Vec<Share>>, u64) {
    state.epoch += 1;
    let epoch = state.epoch;

    let is_kept = |share: &Share, state: &State| {
        state.shares.get(&share.key).is_some_and(|current| {
            current.path == share.path
                && current.read_only == share.read_only
                && current.library_path()
                    == share
                        .conversations
                        .as_ref()
                        .map(|view| view.library.as_path())
        })
    };
    let kept_keys: HashSet<&str> = shares
        .iter()
        .filter(|share| is_kept(share, state))
        .map(|share| share.key.as_str())
        .collect();
    let removed: Vec<String> = state
        .shares
        .keys()
        .filter(|key| !kept_keys.contains(key.as_str()))
        .cloned()
        .collect();
    let mut generations = Vec::with_capacity(removed.len());
    for key in removed {
        if let Some(share) = state.shares.remove(&key) {
            generations.extend(share.generations());
            state.discard(share);
        }
    }
    state.revoke(&generations);

    let mut seen = HashSet::new();
    if let Some(duplicate) = shares.iter().find(|share| !seen.insert(share.key.as_str())) {
        let message = format!("shared folder key {:?} appears twice", duplicate.key);
        return (
            Err(io::Error::new(io::ErrorKind::InvalidInput, message)),
            epoch,
        );
    }
    for share in &shares {
        update_view(state, share);
    }
    let additions = shares
        .into_iter()
        .filter(|share| !is_kept(share, state))
        .collect();
    (Ok(additions), epoch)
}

/// Gives a kept view its new rules. Under the tree's lock, so no lookup can register a library
/// folder by the old rules once the new ones are in.
fn update_view(state: &mut State, share: &Share) {
    let Some(conversations) = &share.conversations else {
        return;
    };
    let Some(current) = state.shares.get(&share.key).cloned() else {
        return;
    };
    if let Role::View { view, library } = &current.role
        && current.library_path() == Some(conversations.library.as_path())
        && view.update(conversations)
    {
        state.revoke_unmapped(library, view);
    }
}

fn open_share(share: Share) -> io::Result<OpenedRoot> {
    Name::new(share.key.as_bytes()).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid share key: {error}"),
        )
    })?;
    let root = open_root(&share.path)?;
    let library = match &share.conversations {
        Some(conversations) => {
            let library = &conversations.library;
            // Either inside the other would make one side reachable without the view's rules.
            if library.starts_with(&share.path) || share.path.starts_with(library) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the conversation library and the account's folder must be apart",
                ));
            }
            let opened = open_root(library)?;
            if (opened.dev, opened.ino) == (root.dev, root.ino) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the conversation library is the account's own folder",
                ));
            }
            Some(opened)
        }
        None => None,
    };
    Ok(OpenedRoot {
        share,
        root,
        library,
    })
}

fn open_root(path: &Path) -> io::Result<Root> {
    let fd = open_canonical_directory(path)?;
    let stat = fstat(&fd)?;
    if Kind::of(&stat) != Kind::Directory {
        return Err(io::Error::from(nix::errno::Errno::ENOTDIR));
    }
    Ok(Root {
        dev: attr::device(&stat),
        ino: stat.st_ino,
        fd,
    })
}

/// Opens an absolute path one component at a time from `/`, refusing any symlink along the way.
fn open_canonical_directory(path: &Path) -> io::Result<OwnedFd> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "a shared folder needs a canonical absolute path below /",
        )
    };
    let bytes = path.as_os_str().as_bytes();
    let relative = bytes.strip_prefix(b"/").ok_or_else(invalid)?;
    let root_flags =
        OFlag::O_DIRECTORY | OFlag::O_CLOEXEC | OFlag::from_bits_retain(libc::O_EVTONLY);
    let mut current = open(c"/", root_flags, Mode::empty())?;
    for component in relative.split(|byte| *byte == b'/') {
        Name::new(component).map_err(|_| invalid())?;
        current = open_directory_at(&current, component)?;
    }
    Ok(current)
}
