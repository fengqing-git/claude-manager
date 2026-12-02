//! What differs in a conversation view (`docs/conversation-sync.md`). At its root, each
//! first-level name lives either in the account's own folder or in the library; below that,
//! everything is an ordinary subtree of whichever side the name led to, except that records in
//! the library cannot be removed or replaced.
//!
//! A library folder's node has the view's root as its parent, as the guest sees it, but belongs
//! to the library's own share generation. `NodeTable::foreign_root` notices the change of share
//! and starts any walk down from the library's root fd instead of the parent's.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use cm_conversations::{Verdict, is_protected, session_of};
use nix::errno::Errno;
use nix::fcntl::AtFlags;
use nix::sys::stat::{Mode, fstatat, mkdirat};

use super::attr::Kind;
use super::entry_ops::Entry;
use super::hidden::Change;
use super::name::Name;
use super::share::{Role, ShareState};
use super::state::State;
use super::view::View;
use super::{FsResult, NodeId, SharedTree};

/// A view's root node, with both its sides.
pub(super) struct ViewRoot {
    pub(super) share: Arc<ShareState>,
    pub(super) view: Arc<View>,
    pub(super) library: Arc<ShareState>,
}

impl ViewRoot {
    /// Whether the account has a folder of its own called `name`. One that cannot be looked at
    /// may be there.
    fn has_own(&self, name: &[u8]) -> bool {
        let own = &self.share.root_fd;
        !matches!(
            fstatat(own, name, AtFlags::AT_SYMLINK_NOFOLLOW),
            Err(Errno::ENOENT)
        )
    }
}

/// Where a first-level name of a view lives.
enum Place {
    /// The library's folder of this name, which belongs to the account.
    Library(String),
    /// The account's own folder. `new_in_library` is where a directory made under this name
    /// may go, and for which shared folder: the name is the library's, but the library has no
    /// such folder yet.
    Private {
        new_in_library: Option<(String, usize)>,
    },
}

/// A conversation being started in the library, to record once its file exists.
pub(super) struct PendingOrigin {
    view: Arc<View>,
    session: String,
    project: String,
}

impl PendingOrigin {
    pub(super) fn record(self) {
        self.view.record_origin(&self.session, &self.project);
    }
}

/// A conversation record, main or a subagent's. Judged on the bytes, so that a name that is not
/// UTF-8 cannot slip past.
pub(super) fn is_record(name: Name<'_>) -> bool {
    is_protected(&String::from_utf8_lossy(name.as_bytes()))
}

/// A library folder that a node is, or is inside.
struct LibraryTop {
    view: Arc<View>,
    library: Arc<ShareState>,
    host_name: String,
}

impl State {
    fn library_top(&self, id: NodeId) -> Option<LibraryTop> {
        let mut node = self.nodes.get(id)?;
        let view = node.share.library_view()?.clone();
        while self.nodes.foreign_root(node).is_none() {
            node = self.nodes.get(node.parent)?;
        }
        Some(LibraryTop {
            view,
            library: node.share.clone(),
            host_name: String::from_utf8_lossy(&node.name).into_owned(),
        })
    }

    fn view_root(&self, id: NodeId) -> Option<ViewRoot> {
        let node = self.nodes.get(id)?;
        if !node.is_share_root() {
            return None;
        }
        match &node.share.role {
            Role::View { view, library } => Some(ViewRoot {
                share: node.share.clone(),
                view: view.clone(),
                library: library.clone(),
            }),
            Role::Folder | Role::Library(_) => None,
        }
    }

    /// A library folder joins a view's root only while the view's rules map it and it is not
    /// known to be someone else's. Checked under the lock that a change of rules takes, so a
    /// lookup racing that change cannot bring back a folder it has just revoked.
    pub(super) fn may_register(&self, share: &ShareState, parent: NodeId, name: &[u8]) -> bool {
        let Some(view) = share.library_view() else {
            return true;
        };
        let is_top = self
            .nodes
            .get(parent)
            .is_some_and(|parent| parent.share.id != share.id);
        !is_top
            || std::str::from_utf8(name)
                .ok()
                .filter(|name| !view.is_known_hidden(name))
                .and_then(|name| view.guest_name(name))
                .is_some()
    }
}

impl SharedTree {
    /// `Some` when the node is a conversation view's root.
    pub(super) fn view_root(&self, id: NodeId) -> Option<ViewRoot> {
        self.with_state(|state| state.view_root(id))
    }

    /// Whether the library folder `host_name` is shown at the view's root, as `name`. One that is
    /// not is taken out of service: it may have been the account's until now.
    pub(super) fn shows(
        &self,
        root: &ViewRoot,
        name: &[u8],
        host_name: &str,
        folder: usize,
    ) -> FsResult<bool> {
        let verdict = root
            .view
            .verdict(&root.library.root_fd, host_name, folder)?;
        if matches!(verdict, Verdict::Hidden(_)) {
            self.revoke_project(&root.library, host_name);
        }
        Ok(verdict.is_shown(|| root.has_own(name)))
    }

    fn revoke_project(&self, library: &ShareState, host_name: &str) {
        let found = fstatat(&library.root_fd, host_name, AtFlags::AT_SYMLINK_NOFOLLOW);
        if let Ok(stat) = found {
            self.with_state(|state| state.revoke_inode(library, &stat));
        }
    }

    /// Refuses what is in a library folder that has turned out to be someone else's since the
    /// account reached it, as a folder it lost. Looks at the folder again at most every moment.
    pub(crate) fn require_shown(&self, node: NodeId) -> FsResult<()> {
        let Some(top) = self.with_state(|state| state.library_top(node)) else {
            return Ok(());
        };
        if top.view.was_just_shown(&top.host_name) {
            return Ok(());
        }
        let (_, folder) = top.view.guest_name(&top.host_name).ok_or(Errno::ESTALE)?;
        let root = &top.library.root_fd;
        match top.view.verdict(root, &top.host_name, folder) {
            Ok(Verdict::Hidden(_)) => {
                self.revoke_project(&top.library, &top.host_name);
                Err(Errno::ESTALE)
            }
            // A folder removed on this computer answers for itself.
            Ok(_) | Err(Errno::ENOENT) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn place(&self, root: &ViewRoot, name: Name<'_>) -> FsResult<Place> {
        let private = Place::Private {
            new_in_library: None,
        };
        let found = std::str::from_utf8(name.as_bytes())
            .ok()
            .and_then(|name| root.view.library_name(name));
        let Some((host_name, folder)) = found else {
            return Ok(private);
        };
        if Name::new(host_name.as_bytes()).is_err() {
            return Ok(private);
        }
        let library = &root.library.root_fd;
        match fstatat(library, host_name.as_str(), AtFlags::AT_SYMLINK_NOFOLLOW) {
            Ok(stat) if Kind::of(&stat) == Kind::Directory => {
                if self.shows(root, name.as_bytes(), &host_name, folder)? {
                    Ok(Place::Library(host_name))
                } else {
                    Ok(private)
                }
            }
            Ok(_) => Ok(private),
            Err(Errno::ENOENT) => Ok(Place::Private {
                new_in_library: Some((host_name, folder)),
            }),
            Err(error) => Err(error),
        }
    }

    pub(super) fn lookup_in_view(
        &self,
        root: &ViewRoot,
        parent: NodeId,
        name: Name<'_>,
    ) -> FsResult<Entry> {
        match self.place(root, name)? {
            Place::Library(host_name) => {
                let library = &root.library.root_fd;
                let stat = fstatat(library, host_name.as_str(), AtFlags::AT_SYMLINK_NOFOLLOW)?;
                if Kind::of(&stat) != Kind::Directory {
                    return Err(Errno::ENOENT);
                }
                self.register(&root.library, parent, host_name.as_bytes(), &stat)
            }
            Place::Private { .. } => {
                let own = &root.share.root_fd;
                let stat = fstatat(own, name.as_bytes(), AtFlags::AT_SYMLINK_NOFOLLOW)?;
                self.register(&root.share, parent, name.as_bytes(), &stat)
            }
        }
    }

    pub(super) fn make_directory_in_view(
        &self,
        root: &ViewRoot,
        parent: NodeId,
        name: Name<'_>,
        mode: Mode,
    ) -> FsResult<Entry> {
        let own = &root.share.root_fd;
        match self.place(root, name)? {
            Place::Library(_) => Err(Errno::EEXIST),
            Place::Private {
                new_in_library: Some((host_name, folder)),
            } => {
                // The account's own folder of this name stays the one shown.
                if root.has_own(name.as_bytes()) {
                    return Err(Errno::EEXIST);
                }
                if !root.view.may_make(&host_name, folder) {
                    mkdirat(own, name.as_bytes(), mode)?;
                    return self.register_new(&root.share, parent, name, own);
                }
                let host = Name::new(host_name.as_bytes())?;
                let library = &root.library.root_fd;
                mkdirat(library, host.as_bytes(), mode)?;
                self.register_new(&root.library, parent, host, library)
            }
            Place::Private {
                new_in_library: None,
            } => {
                mkdirat(own, name.as_bytes(), mode)?;
                self.register_new(&root.share, parent, name, own)
            }
        }
    }

    /// Where a new entry other than a directory goes. At a view's root that is the account's own
    /// folder, unless a library folder already holds the name.
    pub(super) fn directory_for_new(
        &self,
        parent: NodeId,
        name: Name<'_>,
    ) -> FsResult<(Arc<ShareState>, Arc<OwnedFd>)> {
        let found = self.writable_directory(parent)?;
        self.refuse_hidden(&found.0, &found.1, parent, name, Change::Make)?;
        if let Some(root) = self.view_root(parent)
            && matches!(self.place(&root, name)?, Place::Library(_))
        {
            return Err(Errno::EEXIST);
        }
        Ok(found)
    }

    /// The library's project folders are never removed through a view.
    pub(super) fn directory_for_removal(
        &self,
        parent: NodeId,
        name: Name<'_>,
    ) -> FsResult<(Arc<ShareState>, Arc<OwnedFd>)> {
        let found = self.writable_directory(parent)?;
        self.refuse_hidden(&found.0, &found.1, parent, name, Change::Remove)?;
        if let Some(root) = self.view_root(parent)
            && matches!(self.place(&root, name)?, Place::Library(_))
        {
            return Err(Errno::EPERM);
        }
        Ok(found)
    }

    /// No first-level name the library could hold is renamed, on either side: that would move a
    /// project between the library and the account's own folder.
    pub(super) fn directory_for_rename(
        &self,
        parent: NodeId,
        name: Name<'_>,
    ) -> FsResult<(Arc<ShareState>, Arc<OwnedFd>)> {
        let found = self.writable_directory(parent)?;
        self.refuse_hidden(&found.0, &found.1, parent, name, Change::Rename)?;
        if let Some(root) = self.view_root(parent)
            && root.view.routes_to_library(name.as_bytes())
        {
            return Err(Errno::EPERM);
        }
        Ok(found)
    }

    /// Set when creating `name` in `parent` would start a conversation directly in a library
    /// project folder.
    pub(super) fn pending_origin(&self, parent: NodeId, name: Name<'_>) -> Option<PendingOrigin> {
        let session = session_of(std::str::from_utf8(name.as_bytes()).ok()?)?.to_owned();
        self.with_state(|state| {
            let node = state.nodes.get(parent)?;
            let view = node.share.library_view()?;
            state.nodes.foreign_root(node)?;
            let project = std::str::from_utf8(&node.name).ok()?.to_owned();
            Some(PendingOrigin {
                view: view.clone(),
                session,
                project,
            })
        })
    }
}
