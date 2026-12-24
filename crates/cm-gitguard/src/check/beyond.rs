//! What a git folder in a shared folder names outside it: files its configuration includes and
//! folders its hooks run from. Checking the git folder only notes them; `engine::across` then
//! follows them, as other shared folders guard their part themselves.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::outside::Route;

/// A configuration file git reads for the git folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Include {
    /// As git names it, which is where a relative include in it starts.
    pub(crate) named: PathBuf,
    /// Where it is, when one of the user's own links in a shared folder leads there.
    pub(crate) leads_to: Option<PathBuf>,
    pub(crate) depth: usize,
}

impl Include {
    pub(crate) fn named(named: PathBuf, depth: usize) -> Self {
        Self {
            named,
            leads_to: None,
            depth,
        }
    }

    pub(crate) fn led_to(named: &Path, leads_to: PathBuf, depth: usize) -> Self {
        Self {
            named: named.to_owned(),
            leads_to: Some(leads_to),
            depth,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Beyond {
    pub(crate) gitdir: PathBuf,
    /// The working tree, for items and notices.
    pub(crate) repo: PathBuf,
    /// Where hooks run, which a relative `core.hooksPath` starts from.
    pub(crate) starts: BTreeSet<PathBuf>,
    pub(crate) includes: Vec<Include>,
    pub(crate) hooks_dirs: BTreeSet<PathBuf>,
    /// Paths named that start outside shared folders, and where they led.
    pub(crate) routes: Vec<Route>,
}

impl Beyond {
    pub(super) fn new(gitdir: &Path, repo: &Path) -> Self {
        Self {
            gitdir: gitdir.to_owned(),
            repo: repo.to_owned(),
            starts: BTreeSet::new(),
            includes: Vec::new(),
            hooks_dirs: BTreeSet::new(),
            routes: Vec::new(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.includes.is_empty() && self.hooks_dirs.is_empty() && self.routes.is_empty()
    }
}
