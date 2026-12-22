//! Disk locations: the folders accounts' Linux disks are in, which may be on a disk that is
//! asleep, broken or gone. No account waits for one, whether its own disk is there or not.
//!
//! One is hidden by its name wherever the guest meets it, in every share. That reads nothing, so
//! it holds while the disk does not answer, when the disk has another letter than Claude Manager
//! knows, and for a location made after the account started. Its identity, which keeps it hidden
//! when it is renamed on the computer, is read on a thread of its own, and only on a drive with a
//! share. It is waited for a moment; a later answer is taken in when it comes.
//!
//! Nor does a share show anything when it is a location or lies inside one: Claude Manager cannot
//! refuse to share the folder of a location whose disk has another letter than it knows.
use super::survey::{Folder, Found, Hidden, Key};
use super::{Identity, upper};
use crate::sftp::platform::{self, Directory};
use crate::sftp::roots::not_found;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

/// What `cm-platform` calls the folder, for either profile.
const NAMES: [&str; 2] = ["Claude Manager Linux", "Claude Manager Linux (dev)"];

/// How long `replace` waits for the locations it looks at.
const LOOK_LIMIT: Duration = Duration::from_secs(1);

/// Whether an entry called `name` is a disk location, in any letter case.
pub(in crate::sftp) fn is_name(name: &str) -> bool {
    NAMES
        .iter()
        .any(|location| name.chars().map(upper).eq(location.chars().map(upper)))
}

/// Whether `path` is a disk location or lies inside one.
pub(in crate::sftp) fn holds(path: &Path) -> bool {
    path.iter().filter_map(OsStr::to_str).any(is_name)
}

/// Whether `name` in `parent` is a disk location.
pub(in crate::sftp) fn is_at(parent: &Directory, name: &str) -> io::Result<bool> {
    Ok(is_name(name) || is_short_name(parent, name, || parent.probe(OsStr::new(name)))?)
}

/// Opens the folder `name` in `parent` on the way to something in it, unless it is a disk
/// location: nothing is found there.
pub(in crate::sftp) fn enter(parent: &Directory, name: &str) -> io::Result<Directory> {
    if is_name(name) {
        return Err(not_found());
    }
    let child = parent.child(OsStr::new(name))?;
    if is_short_name(parent, name, || platform::identity(child.file()).map(Some))? {
        return Err(not_found());
    }
    Ok(child)
}

/// Whether `name`, which leads to the folder `identity` tells, is an 8.3 short name of a disk
/// location in `parent`. Every short name Windows makes has a `~`; no other name costs anything.
fn is_short_name(
    parent: &Directory,
    name: &str,
    identity: impl FnOnce() -> io::Result<Option<Identity>>,
) -> io::Result<bool> {
    if !name.contains('~') {
        return Ok(false);
    }
    let Some(identity) = identity()? else {
        return Ok(false);
    };
    for location in NAMES {
        if parent.probe(OsStr::new(location))? == Some(identity) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Hidden {
    /// Looks at the disk locations on the drives of the shares at `roots`, and gives what came
    /// back within [`LOOK_LIMIT`], each with its index.
    pub(super) fn look_at_locations(&self, roots: &[Key]) -> Vec<(usize, Found)> {
        let (looking, looked) = channel();
        for (index, folder) in self.folders.iter().enumerate() {
            if folder.is_location && roots.iter().any(|root| root.is_on_drive_of(&folder.key)) {
                self.look_at_location(index, folder, looking.clone());
            }
        }
        drop(looking);
        let until = Instant::now() + LOOK_LIMIT;
        let mut found = Vec::new();
        // Ends with the last look, or at the limit.
        while let Ok(answer) = looked.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            found.push(answer);
        }
        found
    }

    /// On a thread of its own, unless the last look at it is still waiting for the disk.
    fn look_at_location(
        &self,
        index: usize,
        folder: &Arc<Folder>,
        looking: Sender<(usize, Found)>,
    ) {
        if folder.is_looked_at.swap(true, Ordering::AcqRel) {
            return;
        }
        let look = Arc::clone(&self.look);
        let remembered = Arc::clone(&self.remembered);
        let location = Arc::clone(folder);
        let thread = thread::Builder::new().name("disk-location".to_owned());
        let started = thread.spawn(move || {
            let found = look(&location);
            location.is_looked_at.store(false, Ordering::Release);
            remembered.add(&found);
            // Nobody takes a late answer; what matters of it is remembered.
            let _ = looking.send((index, found));
        });
        if let Err(error) = started {
            tracing::warn!(%error, "could not look at a disk location; it is hidden by its name");
            folder.is_looked_at.store(false, Ordering::Release);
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
            assert!(is_name(name), "{name}");
        }
        for name in ["Claude Manager", "Claude Manager Linux 2", "Linux", ""] {
            assert!(!is_name(name), "{name}");
        }
        for path in [
            "/d/claude manager linux",
            "/d/Claude Manager Linux/account/x",
        ] {
            assert!(holds(Path::new(path)), "{path}");
        }
        assert!(!holds(Path::new("/d/Claude Manager/Linux")));
    }

    #[test]
    fn a_short_name_is_told_by_the_folder_it_leads_to() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for name in [NAMES[1], "project"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let parent = Directory::root(&root).unwrap();
        // Only Windows has such names: this says what one of them leads to.
        let is_location = |name: &str, leads_to: &str| {
            is_short_name(&parent, name, || parent.probe(OsStr::new(leads_to))).unwrap()
        };
        assert!(is_location("CLAUDE~1", NAMES[1]));
        assert!(!is_location("CLAUDE~2", NAMES[0]), "there is none");
        assert!(!is_location("PROJEC~1", "project"));
        let without = is_short_name(&parent, "project", || panic!("the disk was asked"));
        assert!(!without.unwrap());
    }
}
