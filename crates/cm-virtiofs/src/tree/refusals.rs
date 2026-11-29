//! What the log hears of macOS refusing the helper inside a shared folder (`EPERM`, `EACCES`):
//! the first refusal of each operation and error in a share, then at most one line every
//! `NOTE_EVERY` with how many came since. Linux gets the same error either way. Only the share
//! and the operation are named, never the name or contents of what was opened or read.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nix::errno::Errno;

use super::{NodeId, SharedTree};

/// A long spell of refusals is still heard of this often.
const NOTE_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Operation {
    Lookup,
    /// Opening a file or a directory.
    Open,
    /// Reading a file or listing a directory.
    Read,
}

impl Operation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Lookup => "lookup",
            Self::Open => "open",
            Self::Read => "read",
        }
    }
}

/// One share's refusals heard so far, by operation and error.
#[derive(Debug, Default)]
pub(super) struct Refusals {
    heard: BTreeMap<(Operation, i32), Heard>,
}

#[derive(Debug)]
struct Heard {
    noted_at: Instant,
    /// Refused since `noted_at`, not counting the refusal noted then.
    since: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefusalNote {
    pub(crate) share: String,
    pub(crate) folder: PathBuf,
    pub(crate) operation: Operation,
    pub(crate) error: Errno,
    /// Refusals this note stands for: the first one, or all since the last note.
    pub(crate) refused: u64,
    pub(crate) is_first: bool,
}

/// `(refused, is_first)` when the refusal should be noted.
type Due = Option<(u64, bool)>;

impl Refusals {
    fn refuse(&mut self, operation: Operation, error: Errno, now: Instant) -> Due {
        let key = (operation, error as i32);
        let Some(heard) = self.heard.get_mut(&key) else {
            self.heard.insert(
                key,
                Heard {
                    noted_at: now,
                    since: 0,
                },
            );
            return Some((1, true));
        };
        heard.since += 1;
        if now.saturating_duration_since(heard.noted_at) < NOTE_EVERY {
            return None;
        }
        heard.noted_at = now;
        Some((std::mem::take(&mut heard.since), false))
    }
}

/// Whether the log hears of `error` at all.
pub(crate) fn is_refusal(error: Errno) -> bool {
    matches!(error, Errno::EPERM | Errno::EACCES)
}

impl SharedTree {
    /// Counts a refusal of `operation` on `node` (for a lookup, the directory looked in), and
    /// says what the log should hear of it, if anything.
    pub(crate) fn note_refusal(
        &self,
        node: NodeId,
        operation: Operation,
        error: Errno,
    ) -> Option<RefusalNote> {
        if !is_refusal(error) {
            return None;
        }
        let share =
            self.with_state(|state| state.nodes.get(node).map(|node| Arc::clone(&node.share)))?;
        let (refused, is_first) = share
            .refusals
            .lock()
            .refuse(operation, error, Instant::now())?;
        Some(RefusalNote {
            share: share.key.clone(),
            folder: share.path.clone(),
            operation,
            error,
            refused,
            is_first,
        })
    }
}

impl RefusalNote {
    pub(crate) fn log(&self) {
        let (share, folder) = (self.share.as_str(), self.folder.display());
        let (operation, errno) = (self.operation.as_str(), self.error);
        if self.is_first {
            tracing::warn!(share, %folder, operation, ?errno, "macOS refused the helper in a shared folder; Linux gets the same error");
        } else {
            tracing::warn!(share, %folder, operation, ?errno, refused = self.refused, "macOS still refuses the helper in a shared folder");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_refusal_of_each_kind_is_heard_at_once() {
        let mut refusals = Refusals::default();
        let start = Instant::now();
        assert_eq!(
            refusals.refuse(Operation::Open, Errno::EPERM, start),
            Some((1, true))
        );
        assert_eq!(refusals.refuse(Operation::Open, Errno::EPERM, start), None);
        assert_eq!(
            refusals.refuse(Operation::Lookup, Errno::EPERM, start),
            Some((1, true)),
            "another operation"
        );
        assert_eq!(
            refusals.refuse(Operation::Open, Errno::EACCES, start),
            Some((1, true)),
            "another error"
        );
    }

    #[test]
    fn a_long_spell_is_heard_every_ten_minutes_with_its_count() {
        let mut refusals = Refusals::default();
        let start = Instant::now();
        refusals.refuse(Operation::Read, Errno::EPERM, start);
        for second in 1..600 {
            assert_eq!(
                refusals.refuse(
                    Operation::Read,
                    Errno::EPERM,
                    start + Duration::from_secs(second)
                ),
                None
            );
        }
        assert_eq!(
            refusals.refuse(Operation::Read, Errno::EPERM, start + NOTE_EVERY),
            Some((600, false)),
            "599 quiet ones and this one"
        );
        assert_eq!(
            refusals.refuse(
                Operation::Read,
                Errno::EPERM,
                start + NOTE_EVERY + Duration::from_secs(1)
            ),
            None
        );
    }

    #[test]
    fn a_refusal_after_a_quiet_while_is_heard_at_once() {
        let mut refusals = Refusals::default();
        let start = Instant::now();
        refusals.refuse(Operation::Open, Errno::EPERM, start);
        assert_eq!(
            refusals.refuse(Operation::Open, Errno::EPERM, start + 2 * NOTE_EVERY),
            Some((1, false))
        );
    }

    #[test]
    fn a_refused_lookup_is_noted_once_for_its_share() {
        use std::os::unix::fs::PermissionsExt;

        use super::super::{Limits, Name, Owner, ROOT_NODE, Share};

        let guard = tempfile::tempdir().expect("temporary folder");
        let path = std::fs::canonicalize(guard.path()).expect("canonical path");
        let locked = path.join("locked");
        std::fs::create_dir(&locked).expect("folder");
        let tree = SharedTree::with_limits(Owner { uid: 1, gid: 2 }, Limits::for_fd_limit(1024));
        tree.replace(vec![Share {
            key: "s".to_owned(),
            path: path.clone(),
            read_only: false,
            conversations: None,
        }])
        .expect("replace");
        let name = |text: &'static str| Name::new(text.as_bytes()).expect("valid name");
        let root = tree.lookup(ROOT_NODE, name("s")).expect("share root").node;
        let node = tree
            .lookup(root, name("locked"))
            .expect("locked folder")
            .node;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let refused = tree.lookup(node, name("inside")).err();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod");

        assert_eq!(refused, Some(Errno::EACCES));
        let note = tree.note_refusal(node, Operation::Lookup, Errno::EACCES);
        assert_eq!(
            note,
            Some(RefusalNote {
                share: "s".into(),
                folder: path,
                operation: Operation::Lookup,
                error: Errno::EACCES,
                refused: 1,
                is_first: true,
            })
        );
        assert_eq!(
            tree.note_refusal(node, Operation::Lookup, Errno::EACCES),
            None,
            "heard already"
        );
        assert_eq!(
            tree.note_refusal(node, Operation::Lookup, Errno::ENOENT),
            None
        );
        assert_eq!(
            tree.note_refusal(ROOT_NODE, Operation::Lookup, Errno::EPERM),
            None,
            "the virtual root is no share"
        );
    }

    #[test]
    fn only_refusals_are_heard() {
        assert!(is_refusal(Errno::EPERM));
        assert!(is_refusal(Errno::EACCES));
        assert!(!is_refusal(Errno::ENOENT));
        assert!(!is_refusal(Errno::EMFILE));
    }
}
