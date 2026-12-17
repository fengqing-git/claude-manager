//! Watching shared folders. Events are filtered as they arrive, so changes outside git's
//! files (a `node_modules` install) cost a few comparisons each, and what is left waits in a
//! bounded set: past the bound, paths collapse into the folders holding them, and finally
//! into one full scan.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use crate::paths::{below, same_name};
use cm_platform::folder_events::{self as fsevents, RawEvent, Stream};

/// How long FSEvents gathers events before delivering them.
const LATENCY: Duration = Duration::from_millis(200);
const MAX_PATHS: usize = 2048;
const MAX_SUBTREES: usize = 128;

/// Names inside a git folder that the guard reads.
const GITDIR_FILES: &[&str] = &["config", "config.worktree", "commondir", "hooks"];
/// Names that may make a folder a git folder or change one.
const METADATA_NAMES: &[&str] = &[
    "config",
    "config.worktree",
    "commondir",
    "gitdir",
    "hooks",
    "HEAD",
    "objects",
    "refs",
];

/// Wakes the worker when there is something to do.
#[derive(Default)]
pub(crate) struct Wake {
    generation: Mutex<u64>,
    condvar: Condvar,
}

impl Wake {
    pub(crate) fn notify(&self) {
        *self
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += 1;
        self.condvar.notify_all();
    }

    /// Waits for a notification, or until `deadline`.
    pub(crate) fn wait(&self, seen: &mut u64, deadline: Instant) {
        let mut generation = self
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while *generation == *seen {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            generation = self
                .condvar
                .wait_timeout(generation, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *seen = *generation;
    }
}

/// Work waiting for one folder.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    pub(crate) paths: BTreeSet<PathBuf>,
    /// Folders to search for repositories, such as one just moved in.
    pub(crate) subtrees: BTreeSet<PathBuf>,
    pub(crate) rescan: bool,
}

impl Pending {
    pub(crate) fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.subtrees.is_empty() && !self.rescan
    }

    fn len(&self) -> usize {
        self.paths.len() + self.subtrees.len()
    }

    fn add_path(&mut self, root: &Path, path: PathBuf) {
        if self.rescan || self.is_covered(&path) {
            return;
        }
        self.paths.insert(path);
        if self.paths.len() > MAX_PATHS {
            for path in mem::take(&mut self.paths) {
                let folder = path.parent().unwrap_or(root).to_owned();
                self.add_subtree(root, folder);
            }
        }
    }

    /// Whether a folder waiting to be searched already includes `path`.
    fn is_covered(&self, path: &Path) -> bool {
        self.subtrees.iter().any(|folder| path.starts_with(folder))
    }

    pub(crate) fn add_subtree(&mut self, root: &Path, path: PathBuf) {
        if self.rescan || self.is_covered(&path) {
            return;
        }
        self.subtrees.retain(|folder| !folder.starts_with(&path));
        self.paths.retain(|changed| !changed.starts_with(&path));
        self.subtrees.insert(path);
        let depth = |path: &Path| path.components().count();
        while self.subtrees.len() > MAX_SUBTREES {
            // The deepest folders give way to their parents.
            let deepest = self
                .subtrees
                .iter()
                .map(|path| depth(path))
                .max()
                .unwrap_or(0);
            let mut merged = BTreeSet::new();
            for path in mem::take(&mut self.subtrees) {
                if depth(&path) < deepest {
                    merged.insert(path);
                    continue;
                }
                match path.parent() {
                    Some(parent) if parent != root && parent.starts_with(root) => {
                        merged.insert(parent.to_owned());
                    }
                    _ => {
                        self.rescan();
                        return;
                    }
                }
            }
            let all: Vec<PathBuf> = merged.into_iter().collect();
            self.subtrees = all
                .iter()
                .filter(|path| {
                    !all.iter()
                        .any(|other| other != *path && path.starts_with(other))
                })
                .cloned()
                .collect();
        }
    }

    fn rescan(&mut self) {
        self.paths.clear();
        self.subtrees.clear();
        self.rescan = true;
    }
}

/// Paths outside git folders that matter (included files and custom hooks folders), and the
/// folders above them in the shared folder: a link in place of one sends git elsewhere.
#[derive(Debug, Default)]
pub(crate) struct Extras {
    paths: HashSet<PathBuf>,
    above: HashSet<PathBuf>,
}

impl Extras {
    pub(crate) fn new(root: &Path, paths: HashSet<PathBuf>) -> Self {
        let mut above = HashSet::new();
        for path in &paths {
            let mut current = path.parent();
            while let Some(dir) =
                current.filter(|dir| below(dir, root).is_some_and(|parts| !parts.is_empty()))
            {
                if !above.insert(dir.to_owned()) {
                    break;
                }
                current = dir.parent();
            }
        }
        Self { paths, above }
    }

    fn contains(&self, path: &Path) -> bool {
        self.paths.contains(path)
            || path
                .parent()
                .is_some_and(|parent| self.paths.contains(parent))
            || self.above.contains(path)
    }
}

/// Where one folder's events land.
pub(crate) struct Inbox {
    root: PathBuf,
    extras: RwLock<Extras>,
    pending: Mutex<Pending>,
    wake: Arc<Wake>,
    /// The most entries waiting at once.
    peak: AtomicUsize,
}

impl Inbox {
    pub(crate) fn new(root: PathBuf, wake: Arc<Wake>) -> Self {
        Self {
            root,
            extras: RwLock::default(),
            pending: Mutex::default(),
            wake,
            peak: AtomicUsize::new(0),
        }
    }

    pub(crate) fn take(&self) -> Pending {
        mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    pub(crate) fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }

    pub(crate) fn set_extras(&self, extras: HashSet<PathBuf>) {
        let extras = Extras::new(&self.root, extras);
        *self.extras.write().unwrap_or_else(PoisonError::into_inner) = extras;
    }

    fn receive(&self, events: &[RawEvent<'_>]) {
        let mut found = Vec::new();
        {
            let extras = self.extras.read().unwrap_or_else(PoisonError::into_inner);
            for event in events {
                if let Some(work) = classify(&self.root, event, &extras) {
                    found.push(work);
                }
            }
        }
        if found.is_empty() {
            return;
        }
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        for work in found {
            match work {
                Work::Path(path) => pending.add_path(&self.root, path),
                Work::Subtree(path) => pending.add_subtree(&self.root, path),
                Work::Rescan => pending.rescan(),
            }
        }
        self.peak.fetch_max(pending.len(), Ordering::Relaxed);
        drop(pending);
        self.wake.notify();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Work {
    Path(PathBuf),
    Subtree(PathBuf),
    Rescan,
}

fn is_one_of(name: &OsStr, names: &[&str]) -> bool {
    names
        .iter()
        .any(|candidate| same_name(name, OsStr::new(candidate)))
}

/// Whether the last parts of a path name something git reads in a git folder.
fn is_metadata(parts: &[&OsStr]) -> bool {
    match parts {
        [.., parent, name] => {
            is_one_of(name, METADATA_NAMES) || same_name(parent, OsStr::new("hooks"))
        }
        [name] => is_one_of(name, METADATA_NAMES),
        [] => false,
    }
}

fn classify(root: &Path, event: &RawEvent<'_>, extras: &Extras) -> Option<Work> {
    use fsevents::{
        ITEM_CLONED, ITEM_IS_DIR, ITEM_RENAMED, KERNEL_DROPPED, MUST_SCAN_SUBDIRS, ROOT_CHANGED,
        USER_DROPPED,
    };
    if event.flags & (USER_DROPPED | KERNEL_DROPPED | ROOT_CHANGED) != 0 {
        return Some(Work::Rescan);
    }
    let Ok(text) = crate::path_text::decode(event.path) else {
        return Some(Work::Rescan);
    };
    let path = Path::new(text);
    if event.flags & MUST_SCAN_SUBDIRS != 0 {
        return Some(Work::Subtree(path.to_owned()));
    }
    let parts = below(path, root)?;
    if parts.is_empty() {
        return None;
    }
    if event.flags & ITEM_IS_DIR != 0 && event.flags & (ITEM_RENAMED | ITEM_CLONED) != 0 {
        return Some(Work::Subtree(path.to_owned()));
    }
    if let Some(index) = parts
        .iter()
        .position(|part| same_name(part, OsStr::new(".git")))
    {
        let rest = &parts[index + 1..];
        let is_relevant = match rest.first() {
            None => true,
            Some(first) if is_one_of(first, GITDIR_FILES) => true,
            Some(first) if is_one_of(first, &["modules", "worktrees"]) => is_metadata(rest),
            Some(_) => false,
        };
        // A hooks folder may lie in a git folder too: for a push git receives.
        return (is_relevant || extras.contains(path)).then(|| Work::Path(path.to_owned()));
    }
    (is_metadata(&parts) || extras.contains(path)).then(|| Work::Path(path.to_owned()))
}

/// FSEvents for one folder, landing in its inbox.
pub(crate) struct Watcher {
    stream: Stream,
}

impl Watcher {
    pub(crate) fn start(inbox: Arc<Inbox>) -> io::Result<Self> {
        let root = inbox.root.clone();
        let stream = Stream::start(
            &root,
            LATENCY,
            Box::new(move |events: &[RawEvent<'_>]| inbox.receive(events)),
        )?;
        Ok(Self { stream })
    }

    pub(crate) fn flush(&self) {
        self.stream.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::fsevents::{ITEM_IS_DIR, ITEM_RENAMED};

    const ITEM_CREATED: u32 = 0x0000_0100;

    fn work(path: &str, flags: u32) -> Option<Work> {
        let root = Path::new("/Users/me/Dev");
        let extras = Extras::new(
            root,
            HashSet::from([
                PathBuf::from("/Users/me/Dev/app/tools/hooks"),
                PathBuf::from("/Users/me/Dev/app/.git/.githooks"),
            ]),
        );
        let event = RawEvent {
            path: path.as_bytes(),
            flags,
        };
        classify(root, &event, &extras)
    }

    fn is_path(path: &str) -> bool {
        work(path, ITEM_CREATED) == Some(Work::Path(PathBuf::from(path)))
    }

    #[test]
    fn keeps_git_files_and_drops_everything_else() {
        assert!(is_path("/Users/me/Dev/app/.git"));
        assert!(is_path("/Users/me/Dev/app/.git/config"));
        assert!(is_path("/Users/me/Dev/app/.GIT/Config"));
        assert!(is_path("/Users/me/Dev/app/.git/hooks/pre-commit"));
        assert!(is_path("/Users/me/Dev/app/.git/modules/lib/config"));
        assert!(is_path("/Users/me/Dev/app/.git/worktrees/wt/commondir"));
        assert!(is_path("/Users/me/Dev/bare.git/hooks/post-update"));
        assert!(is_path("/Users/me/Dev/bare.git/HEAD"));
        assert!(is_path("/Users/me/Dev/app/tools/hooks/pre-push"));
        assert!(is_path("/Users/me/Dev/app/tools/hooks"));
        assert!(is_path("/Users/me/Dev/app/.git/.githooks/pre-receive"));
        // Folders above one: a link in place of either sends git elsewhere.
        assert!(is_path("/Users/me/Dev/app/tools"));
        assert!(is_path("/Users/me/Dev/app"));
        assert!(is_path("/Users/me/Dev/node_modules/x/config"));
        for ignored in [
            "/Users/me/Dev/app/.git/objects/ab/cdef",
            "/Users/me/Dev/app/.git/index.lock",
            "/Users/me/Dev/app/.git/.githooks2/pre-receive",
            "/Users/me/Dev/app/.git/refs/heads/config",
            "/Users/me/Dev/app/.git/modules/lib/objects/ab/cd",
            "/Users/me/Dev/node_modules/x/index.js",
            "/Users/me/Dev/app/tools/hooks/sub/x",
            "/Users/me/Dev/app/tools2",
            "/Users/me/Dev",
            "/Users/me/Other/.git/config",
        ] {
            assert_eq!(work(ignored, ITEM_CREATED), None, "{ignored}");
        }
    }

    #[test]
    fn folders_moved_in_are_searched_and_drops_mean_a_rescan() {
        assert_eq!(
            work("/Users/me/Dev/x", ITEM_IS_DIR | ITEM_RENAMED),
            Some(Work::Subtree(PathBuf::from("/Users/me/Dev/x")))
        );
        assert_eq!(
            work("/Users/me/Dev/x", fsevents::KERNEL_DROPPED),
            Some(Work::Rescan)
        );
    }

    #[test]
    fn bursts_collapse_into_folders_then_one_rescan() {
        let root = Path::new("/r");
        let mut pending = Pending::default();
        for index in 0..=MAX_PATHS {
            pending.add_path(
                root,
                PathBuf::from(format!("/r/d{}/x{index}/config", index % 10)),
            );
        }
        assert!(pending.paths.is_empty());
        assert_eq!(pending.subtrees.len(), 10);
        let mut pending = Pending::default();
        for index in 0..=MAX_SUBTREES {
            pending.add_subtree(root, PathBuf::from(format!("/r/a/b{index}")));
        }
        assert_eq!(pending.subtrees, BTreeSet::from([PathBuf::from("/r/a")]));
        let mut pending = Pending::default();
        for index in 0..=MAX_SUBTREES {
            pending.add_subtree(root, PathBuf::from(format!("/r/top{index}")));
        }
        assert!(pending.rescan && pending.subtrees.is_empty());
    }
}
