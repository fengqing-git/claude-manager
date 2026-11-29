//! Folders the guest never sees, even inside a shared folder: Claude Manager's own.
//!
//! A name is hidden when it is one of them or lies inside one. Two checks, so that neither a
//! different spelling nor a folder made later gets through: identity (device and inode,
//! compared for the entry and every node above it), and the path below the share root
//! compared without regard to case, which also covers a folder that does not exist yet.
//! Hidden names look absent to lookups and listings; making, removing or renaming them is
//! refused with `EACCES`. The folders on the way to them may be made but not renamed, and
//! no file or link may take their names, so the hidden folders can't be moved or redirected
//! through them.

use std::collections::HashSet;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use nix::errno::Errno;
use nix::fcntl::AtFlags;
use nix::sys::stat::{fstatat, stat};

use super::attr;
use super::name::Name;
use super::share::ShareState;
use super::state::State;
use super::{FsResult, NodeId, SharedTree};

/// (st_dev, st_ino) of a folder.
pub(super) type Identity = (u64, u64);

/// A hidden folder's path below a share root, one folded name per component.
pub(super) type RelativePath = Vec<Box<[u8]>>;

/// Identities kept at most, beyond which only what exists now is kept.
const KNOWN_LIMIT: usize = 256;

/// What the last `replace` found: the hidden folders' identities and those of the folders
/// on the way to them. Kept across `replace`s, so a hidden folder moved on the Mac stays
/// hidden.
#[derive(Debug, Default)]
pub(super) struct Known {
    pub(super) hidden: HashSet<Identity>,
    pub(super) above: HashSet<Identity>,
}

/// The folders to hide, as given: absolute paths, canonical where they exist.
#[derive(Debug, Default)]
pub(super) struct HiddenFolders(Vec<PathBuf>);

impl HiddenFolders {
    pub(super) fn new(paths: Vec<PathBuf>) -> Self {
        Self(
            paths
                .into_iter()
                .filter(|path| path.is_absolute())
                .collect(),
        )
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `known`, plus the identities of the hidden folders and the folders above them that
    /// exist now. Blocking; follows links, because what is protected is the folder Claude
    /// Manager uses.
    pub(super) fn survey(&self, known: &Known) -> Known {
        let identity = |path: &Path| {
            stat(path)
                .ok()
                .map(|found| (attr::device(&found), found.st_ino))
        };
        let hidden: HashSet<Identity> = self.0.iter().filter_map(|path| identity(path)).collect();
        let above: HashSet<Identity> = self
            .0
            .iter()
            .flat_map(|path| path.ancestors().skip(1))
            .filter_map(identity)
            .collect();
        let keep = |now: HashSet<Identity>, before: &HashSet<Identity>| {
            if now.len() + before.len() > KNOWN_LIMIT {
                now
            } else {
                now.union(before).copied().collect()
            }
        };
        Known {
            hidden: keep(hidden, &known.hidden),
            above: keep(above, &known.above),
        }
    }

    /// The hidden folders strictly inside `root`, relative to it.
    pub(super) fn inside(&self, root: &Path) -> Vec<RelativePath> {
        let root = folded_components(root);
        self.0
            .iter()
            .map(|path| folded_components(path))
            .filter(|path| path.len() > root.len() && path.starts_with(&root))
            .map(|path| path[root.len()..].to_vec())
            .collect()
    }
}

/// A name for comparison: lower case when it is UTF-8, as on the default macOS volume. On a
/// case-sensitive volume this hides a little more than needed, never less.
pub(super) fn fold(name: &[u8]) -> Box<[u8]> {
    match std::str::from_utf8(name) {
        Ok(text) => text.to_lowercase().into_bytes().into(),
        Err(_) => name.into(),
    }
}

fn folded_components(path: &Path) -> RelativePath {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(fold(name.as_bytes())),
            _ => None,
        })
        .collect()
}

/// What a listing must leave out of one directory.
pub(super) struct HiddenHere {
    /// Everything: the directory itself is hidden or inside a hidden folder.
    pub(super) is_all: bool,
    /// Folded names hidden by their path.
    pub(super) names: HashSet<Box<[u8]>>,
    pub(super) known: Arc<Known>,
}

impl HiddenHere {
    pub(super) fn is_nothing(&self) -> bool {
        !self.is_all && self.names.is_empty() && self.known.hidden.is_empty()
    }
}

/// What a change does to a name, for [`SharedTree::refuse_hidden`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// A file, link, node or hard link.
    Make,
    MakeDirectory,
    Remove,
    /// Either side of a rename.
    Rename,
}

impl State {
    /// Whether `name` in `parent` is hidden or lies inside a hidden folder; `found` is the
    /// entry's identity when it exists.
    pub(super) fn is_hidden(
        &self,
        share: &ShareState,
        parent: NodeId,
        name: &[u8],
        found: Option<Identity>,
    ) -> bool {
        if found.is_some_and(|identity| self.known.hidden.contains(&identity)) {
            return true;
        }
        match self.path_below_root(share, parent) {
            None => true,
            Some(mut path) => {
                path.push(fold(name));
                share.hidden.iter().any(|hidden| path.starts_with(hidden))
            }
        }
    }

    /// Whether `name` in `parent` is a folder on the way to a hidden one.
    fn is_above_hidden(
        &self,
        share: &ShareState,
        parent: NodeId,
        name: &[u8],
        found: Option<Identity>,
    ) -> bool {
        if found.is_some_and(|identity| self.known.above.contains(&identity)) {
            return true;
        }
        self.path_below_root(share, parent).is_some_and(|mut path| {
            path.push(fold(name));
            share
                .hidden
                .iter()
                .any(|hidden| hidden.len() > path.len() && hidden.starts_with(&path))
        })
    }

    /// What to leave out when listing `directory`.
    pub(super) fn hidden_here(&self, share: &ShareState, directory: NodeId) -> HiddenHere {
        let known = Arc::clone(&self.known);
        let Some(path) = self.path_below_root(share, directory) else {
            return HiddenHere {
                is_all: true,
                names: HashSet::new(),
                known,
            };
        };
        let is_all = share.hidden.iter().any(|hidden| path.starts_with(hidden));
        let names = share
            .hidden
            .iter()
            .filter(|hidden| hidden.len() == path.len() + 1 && hidden.starts_with(&path))
            .filter_map(|hidden| hidden.last().cloned())
            .collect();
        HiddenHere {
            is_all,
            names,
            known,
        }
    }

    /// The folded names from the share root down to `node`, or `None` when a node on the way
    /// is a hidden folder. Only nodes of `share` count: a conversation view's library folders
    /// hang below the view's root but belong to the library.
    fn path_below_root(&self, share: &ShareState, node: NodeId) -> Option<RelativePath> {
        let needs_path = !share.hidden.is_empty();
        let mut names = Vec::new();
        let mut current = node;
        while let Some(found) = self.nodes.get(current) {
            if found.is_share_root() || found.share.id != share.id {
                break;
            }
            if self.known.hidden.contains(&(found.dev, found.ino)) {
                return None;
            }
            if needs_path {
                names.push(fold(&found.name));
            }
            current = found.parent;
        }
        names.reverse();
        Some(names)
    }
}

impl SharedTree {
    /// Refuses `change` to `name` in `parent` when the name is hidden, or for a rename or a
    /// new file or link, when it is on the way to a hidden folder.
    pub(super) fn refuse_hidden(
        &self,
        share: &ShareState,
        directory: &OwnedFd,
        parent: NodeId,
        name: Name<'_>,
        change: Change,
    ) -> FsResult<()> {
        if self.hidden.is_empty() {
            return Ok(());
        }
        let found = fstatat(directory, name.as_bytes(), AtFlags::AT_SYMLINK_NOFOLLOW)
            .ok()
            .map(|found| (attr::device(&found), found.st_ino));
        let name = name.as_bytes();
        let is_refused = self.with_state(|state| {
            state.is_hidden(share, parent, name, found)
                || (matches!(change, Change::Make | Change::Rename)
                    && state.is_above_hidden(share, parent, name, found))
        });
        if is_refused {
            Err(Errno::EACCES)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_hidden_folders_inside_a_root_in_any_case() {
        let hidden = HiddenFolders::new(vec![
            PathBuf::from("/Users/a/Library/Application Support/App"),
            PathBuf::from("/Users/a/.local/bin"),
            PathBuf::from("relative/ignored"),
        ]);
        let inside = hidden.inside(Path::new("/USERS/a/library"));
        assert_eq!(
            inside,
            vec![vec![fold(b"application support"), fold(b"app"),]]
        );
        assert_eq!(hidden.inside(Path::new("/Users/a")).len(), 2);
        assert!(hidden.inside(Path::new("/Users/a/.local/bin")).is_empty());
        assert!(hidden.inside(Path::new("/Users/b")).is_empty());
    }

    #[test]
    fn folds_utf8_names_and_keeps_other_bytes() {
        assert_eq!(&*fold("Ä.Local".as_bytes()), "ä.local".as_bytes());
        assert_eq!(&*fold(&[0xff, b'A']), &[0xff, b'A']);
    }
}
