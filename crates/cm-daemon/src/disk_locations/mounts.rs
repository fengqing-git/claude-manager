//! Which disk each location was on when it was last looked at. The system's own list of what is
//! connected tells when that is no longer so, and reading it wakes no disk.

use std::collections::HashMap;
use std::mem;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::DiskLocationId;

use super::look::Key;

/// Asks the system which disk a path is on, as `cm_platform::mounted_disk` does.
type DiskOf = dyn Fn(&Path) -> Option<String> + Send + Sync;

pub(super) struct Mounts {
    disk_of: Box<DiskOf>,
    seen: Mutex<HashMap<Key, Seen>>,
}

/// The disk a location was on.
struct Seen {
    disk: String,
    /// It was on another one when the system was last asked.
    is_doubted: bool,
}

impl Seen {
    fn new(disk: String) -> Self {
        Self {
            disk,
            is_doubted: false,
        }
    }
}

impl Mounts {
    pub(super) fn new(disk_of: impl Fn(&Path) -> Option<String> + Send + Sync + 'static) -> Self {
        Self {
            disk_of: Box::new(disk_of),
            seen: Mutex::default(),
        }
    }

    /// Called before every look at `key`, whoever asked for it: what changes from then on is
    /// worth another one.
    pub(super) fn note(&self, key: &Key) {
        if let Some(disk) = (self.disk_of)(&key.1) {
            self.seen().insert(key.clone(), Seen::new(disk));
        }
    }

    /// Those of `known` that are on another disk than when they were last looked at, once the
    /// system said so twice in a row: a computer that wakes up loses its disks for a moment.
    /// One that nobody looked at yet is compared with what it is on now.
    pub(super) fn changed(&self, known: &[Key]) -> Vec<DiskLocationId> {
        let disks: Vec<_> = known.iter().map(|key| (self.disk_of)(&key.1)).collect();
        let mut seen = self.seen();
        seen.retain(|key, _| known.contains(key));
        let mut changed = Vec::new();
        for (key, disk) in known.iter().zip(disks) {
            let Some(disk) = disk else {
                continue;
            };
            let before = seen
                .entry(key.clone())
                .or_insert_with(|| Seen::new(disk.clone()));
            if before.disk == disk {
                before.is_doubted = false;
            } else if mem::replace(&mut before.is_doubted, true) {
                changed.push(key.0);
            }
        }
        changed
    }

    fn seen(&self) -> MutexGuard<'_, HashMap<Key, Seen>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::slice;
    use std::sync::Arc;

    use super::*;

    #[test]
    fn what_the_system_does_not_say_is_no_change() {
        let says = Arc::new(Mutex::new(None::<&'static str>));
        let system = Arc::clone(&says);
        let mounts = Mounts::new(move |_| system.lock().unwrap().map(str::to_owned));
        let say = |disk| *says.lock().unwrap() = disk;
        let key: Key = (DiskLocationId::generate(), "/Volumes/Disk/Linux".into());
        let changed = || !mounts.changed(slice::from_ref(&key)).is_empty();

        mounts.note(&key);
        assert!(!changed() && !changed());
        say(Some("first"));
        assert!(!changed() && !changed(), "nothing to compare it with");
        say(None);
        assert!(!changed() && !changed());
        say(Some("first"));
        assert!(!changed() && !changed());

        say(Some("second"));
        assert!(!changed());
        say(None);
        assert!(!changed());
        say(Some("second"));
        assert!(changed(), "that makes it the second time");
        assert!(changed(), "until somebody looks");
        mounts.note(&key);
        assert!(!changed() && !changed());
    }
}
