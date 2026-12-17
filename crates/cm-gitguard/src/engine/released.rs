//! Folders that some account could change while the guard ran and that are no longer guarded.
//! Linux may still be letting go of one (dropping a share takes a moment to apply, longer when
//! it goes wrong), so until the guard stops, neither such a folder nor one around or inside
//! it is ever taken as new to the guard. Once Linux may have been given a folder the guard
//! did not hear of first, no folder is.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::paths;

/// Folders kept; past this, no folder is taken as new any more.
const MAX_RELEASED: usize = 4096;

#[derive(Debug, Default)]
pub(crate) struct Released {
    paths: BTreeSet<PathBuf>,
    /// Every folder counts as one some account could change before.
    covers_all: bool,
}

impl Released {
    pub(crate) fn add(&mut self, path: PathBuf) {
        if self.covers_all {
            return;
        }
        if self.paths.len() >= MAX_RELEASED {
            self.cover_all();
            return;
        }
        self.paths.insert(path);
    }

    pub(crate) fn cover_all(&mut self) {
        self.covers_all = true;
        self.paths.clear();
    }

    /// Whether `path` is, holds, or lies in a folder some account could change before.
    pub(crate) fn touches(&self, path: &Path) -> bool {
        self.covers_all || self.paths.iter().any(|released| overlaps(released, path))
    }
}

/// Whether one folder is the other, or inside it.
pub(crate) fn overlaps(first: &Path, second: &Path) -> bool {
    paths::is_inside(first, second) || paths::is_inside(second, first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_released_folder_touches_itself_and_what_is_around_or_inside_it() {
        let mut released = Released::default();
        released.add(PathBuf::from("/Users/me/Dev/app"));
        assert!(released.touches(Path::new("/Users/me/Dev/app")));
        assert!(released.touches(Path::new("/Users/me/Dev")));
        assert!(released.touches(Path::new("/Users/me/Dev/app/lib")));
        assert!(!released.touches(Path::new("/Users/me/Dev/app2")));
        assert!(!released.touches(Path::new("/Users/me/Other")));
    }

    #[test]
    fn past_the_bound_every_folder_counts_as_touched() {
        let mut released = Released::default();
        for index in 0..=MAX_RELEASED {
            released.add(PathBuf::from(format!("/shared/{index}")));
        }
        assert!(released.touches(Path::new("/elsewhere")));
        released.add(PathBuf::from("/more"));
        assert!(released.touches(Path::new("/anything")));
    }
}
