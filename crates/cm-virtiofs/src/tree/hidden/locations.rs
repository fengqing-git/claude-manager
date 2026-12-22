//! Disk locations: the folders accounts' Linux disks are in, which may be on a disk that is
//! asleep, broken or gone. No account waits for one, whether its own disk is there or not.
//!
//! One is hidden by its name wherever the guest meets it, and a share of one or of a folder in it
//! is empty. That reads nothing, so it holds while the disk does not answer, when the disk is
//! mounted elsewhere than Claude Manager knows, and for a location made after the account
//! started. Its identity, which keeps it hidden when it is renamed on the Mac, is read on a
//! thread of its own and only from a disk the shares reach: a read that hangs could keep this
//! process from ending. It is waited for a moment; a later answer is taken in when it comes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use std::{slice, thread};

use super::{HiddenFolders, Known, folded_components};
use crate::tree::SharedTree;

/// What `cm-platform` calls the folder, for either profile.
const NAMES: [&str; 2] = ["Claude Manager Linux", "Claude Manager Linux (dev)"];

/// How long `replace` waits for the locations it looks at.
const LOOK_LIMIT: Duration = Duration::from_secs(1);

/// Whether an entry called `name` is a disk location, in any letter case. No other spelling
/// leads to one: they are on APFS, which finds these letters by nothing else.
pub(in crate::tree) fn is_location(name: &[u8]) -> bool {
    NAMES
        .iter()
        .any(|location| name.eq_ignore_ascii_case(location.as_bytes()))
}

impl HiddenFolders {
    /// The locations on a disk that a share at one of `roots` is on, or that is mounted inside
    /// one, as their paths tell.
    fn within_reach(&self, roots: &[PathBuf]) -> HashSet<PathBuf> {
        let roots: Vec<_> = roots.iter().map(|root| folded_components(root)).collect();
        let is_within_reach = |location: &Path| {
            let location = folded_components(location);
            let disk = match location.first() {
                Some(first) if **first == *b"volumes" => &location[..location.len().min(2)],
                _ => &[],
            };
            roots
                .iter()
                .any(|root| root.starts_with(disk) || disk.starts_with(root))
        };
        self.locations
            .iter()
            .filter(|location| is_within_reach(location))
            .cloned()
            .collect()
    }
}

impl SharedTree {
    /// Takes in what the hidden folders are now, for shares at `roots`. Waits for Claude
    /// Manager's own folders, and no longer than [`LOOK_LIMIT`] for disk locations.
    pub(in crate::tree) fn survey_hidden(&self, roots: &[PathBuf]) {
        let own = Known::at(&self.hidden.own, &self.hidden.look);
        self.with_state(|state| Arc::make_mut(&mut state.known).add(own));
        let (looking, looked) = channel();
        for location in self.hidden.within_reach(roots) {
            self.look_at_location(location, looking.clone());
        }
        drop(looking);
        // Nothing is ever sent: this ends with the last look, or at the limit.
        let _ = looked.recv_timeout(LOOK_LIMIT);
    }

    /// Reads one location's identity on a thread of its own, unless the last look at it is still
    /// waiting for the disk. `looking` is dropped once the answer is in.
    fn look_at_location(&self, location: PathBuf, looking: Sender<()>) {
        if !self.hidden.pending.lock().insert(location.clone()) {
            return;
        }
        let tree = self.me.clone();
        let look = Arc::clone(&self.hidden.look);
        let path = location.clone();
        let thread = thread::Builder::new().name("disk-location".to_owned());
        let started = thread.spawn(move || {
            let _looking = looking;
            let known = Known::at(slice::from_ref(&path), &look);
            if let Some(tree) = tree.upgrade() {
                tree.with_state(|state| Arc::make_mut(&mut state.known).add(known));
                tree.hidden.pending.lock().remove(&path);
            }
        });
        if let Err(error) = started {
            tracing::warn!(%error, "could not look at a disk location; it is hidden by its name");
            self.hidden.pending.lock().remove(&location);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_location_in_any_letter_case_and_nothing_else() {
        for name in [
            "Claude Manager Linux",
            "claude manager LINUX",
            "CLAUDE MANAGER LINUX (DEV)",
        ] {
            assert!(is_location(name.as_bytes()), "{name}");
        }
        for name in ["Claude Manager", "Claude Manager Linux 2", "Linux", ""] {
            assert!(!is_location(name.as_bytes()), "{name}");
        }
    }

    #[test]
    fn only_locations_on_a_disk_the_shares_reach_are_looked_at() {
        let here = PathBuf::from("/Users/a/Disks/Claude Manager Linux");
        let away = PathBuf::from("/Volumes/Away/Claude Manager Linux");
        let work = PathBuf::from("/Volumes/Work/vms/Claude Manager Linux");
        let hidden = HiddenFolders::new(vec![here.clone(), away.clone(), work.clone()]);
        let within_reach = |roots: &[&str]| {
            let roots: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
            hidden.within_reach(&roots)
        };
        assert_eq!(within_reach(&["/Users/a/project"]), [here.clone()].into());
        assert_eq!(
            within_reach(&["/volumes/WORK/project"]),
            [here.clone(), work.clone()].into()
        );
        for all in ["/", "/Volumes"] {
            assert_eq!(
                within_reach(&[all]),
                [here.clone(), away.clone(), work.clone()].into(),
                "{all}"
            );
        }
        assert_eq!(within_reach(&["/Volumes/Working"]), [here.clone()].into());
        assert!(within_reach(&[]).is_empty());
    }
}
