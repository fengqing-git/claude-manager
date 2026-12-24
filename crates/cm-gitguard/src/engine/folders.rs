//! Which folders are guarded and whether an account that can change each one is running.
//! From the moment one starts until the closing check after the last one stops, changes
//! count as the accounts' (the folder's epoch); the epoch is written to disk at once, so a
//! guard that stops in between checks the folder before trusting anything again.
//!
//! An epoch reaches back a second, for file times that round down. A folder new to the guard
//! is the exception: when it comes with writers, nothing could have changed it before, so its
//! epoch starts at that moment and what is in it already is the user's (a worktree's `.git`
//! file written just before the folder was shared stays); the caller gives it to Linux only a
//! second later (`Guard::sharing_ready_at`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use jiff::{SignedDuration, Timestamp};

use super::released::overlaps;
use super::saving::{self, Notice};
use super::{CLOSING_DELAY, Core, Folder, SLACK, ScanRequest, Shared};
use crate::item::Report;
use crate::store::{Epoch, FolderRecord};
use crate::watch::{Inbox, Watcher};

/// A folder to guard and the running accounts that can change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Desired {
    pub(crate) path: PathBuf,
    pub(crate) writers: Vec<String>,
}

pub(crate) fn apply(shared: &Shared, desired: Vec<Desired>, is_first: bool) {
    let mut reports = Vec::new();
    let mut scans = Vec::new();
    {
        let mut guard = shared.core();
        // Stopped: what is left of its state was saved, and nothing would handle new folders.
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        let core = &mut *guard;
        let wanted: BTreeMap<PathBuf, Vec<String>> = desired
            .into_iter()
            .map(|folder| (folder.path, folder.writers))
            .collect();
        if is_first {
            for record in core.store.folder_records() {
                if !wanted.contains_key(&record.path) {
                    if record.epoch.is_some() {
                        core.released.add(record.path.clone());
                    }
                    core.store.remove_folder(&record.path);
                }
            }
        }
        let mut gone = Vec::new();
        for (path, folder) in &mut core.folders {
            if !wanted.contains_key(path) && !folder.is_leaving {
                folder.is_leaving = true;
                set_writers(folder, Vec::new(), &mut scans, false);
            }
            if folder.is_leaving && folder.record.epoch.is_none() && folder.closing_at.is_none() {
                gone.push(path.clone());
            }
        }
        for path in gone {
            if core
                .folders
                .remove(&path)
                .is_some_and(|folder| folder.was_writable)
            {
                core.released.add(path.clone());
            }
            core.outside.retain(|(owner, _), _| *owner != path);
            core.store.remove_folder(&path);
        }
        for (path, writers) in wanted {
            match core.folders.get_mut(&path) {
                Some(folder) => {
                    folder.is_leaving = false;
                    set_writers(folder, writers, &mut scans, false);
                    save_if_dirty(&core.store, folder, Attempt::Now);
                }
                None => add(core, path, writers, shared, &mut scans, &mut reports),
            }
        }
    }
    for request in scans {
        shared.queue_scan(request);
    }
    shared.send(reports);
    shared.wake.notify();
}

fn add(
    core: &mut Core,
    path: PathBuf,
    writers: Vec<String>,
    shared: &Shared,
    scans: &mut Vec<ScanRequest>,
    reports: &mut Vec<Report>,
) {
    let is_new = is_new(core, &path);
    let record = core
        .store
        .load_folder(&path)
        .unwrap_or_else(|| FolderRecord {
            path: path.clone(),
            ..FolderRecord::default()
        });
    let inbox = Arc::new(Inbox::new(path.clone(), Arc::clone(&shared.wake)));
    let watcher = match Watcher::start(Arc::clone(&inbox)) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            tracing::error!(folder = %path.display(), %error, "could not watch a shared folder");
            reports.push(Report::Failed {
                folder: path.clone(),
                repo: path.clone(),
                path: path.clone(),
                detail: format!("could not watch the folder: {error}"),
                accounts: writers.clone(),
            });
            None
        }
    };
    let had_epoch = record.epoch.is_some();
    if had_epoch {
        tracing::warn!(folder = %path.display(), "the guard stopped while an account could change this folder; checking it");
    }
    let mut folder = Folder {
        record,
        writers: Vec::new(),
        was_writable: had_epoch,
        ready_at: None,
        inbox,
        watcher,
        extras: BTreeMap::new(),
        hook_bases: BTreeMap::new(),
        is_walked: false,
        closing_at: None,
        is_closed: false,
        is_leaving: false,
        is_dirty: false,
        save_failure: None,
    };
    let is_writing = !writers.is_empty();
    set_writers(&mut folder, writers, scans, is_new);
    if !is_writing {
        // The first look at the folder; with an epoch left over it closes that epoch.
        scans.push(ScanRequest {
            folder: path.clone(),
            start: path.clone(),
            is_closing: had_epoch,
            is_from_events: false,
        });
    }
    save_if_dirty(&core.store, &mut folder, Attempt::Now);
    core.folders.insert(path, folder);
}

/// Whether no account could have changed the folder before it came to the guard: there is
/// no record of it from an earlier run, and nothing in it, around it, or inside it was
/// writable earlier in this one.
fn is_new(core: &Core, path: &Path) -> bool {
    !core.store.may_have_folder(path)
        && !core.released.touches(path)
        && !core
            .folders
            .values()
            .any(|folder| folder.was_writable && overlaps(&folder.record.path, path))
}

/// `is_new`: no account could change the folder before; its first epoch then starts now
/// rather than a second earlier, and Linux gets the folder only once `ready_at` has passed.
fn set_writers(
    folder: &mut Folder,
    writers: Vec<String>,
    scans: &mut Vec<ScanRequest>,
    is_new: bool,
) {
    let was_writing = !folder.writers.is_empty();
    let is_writing = !writers.is_empty();
    if is_writing {
        folder.closing_at = None;
        folder.is_closed = false;
        folder.was_writable = true;
        match &mut folder.record.epoch {
            Some(epoch) => {
                for writer in &writers {
                    if !epoch.accounts.contains(writer) {
                        epoch.accounts.push(writer.clone());
                        folder.is_dirty = true;
                    }
                }
            }
            None => {
                let now = Timestamp::now();
                let since = if is_new {
                    folder.ready_at = Some(Instant::now() + SLACK);
                    now
                } else {
                    SignedDuration::try_from(SLACK)
                        .ok()
                        .and_then(|slack| now.checked_sub(slack).ok())
                        .unwrap_or(now)
                };
                folder.record.epoch = Some(Epoch {
                    since,
                    accounts: writers.clone(),
                });
                folder.is_dirty = true;
            }
        }
        if !was_writing {
            let root = folder.record.path.clone();
            scans.push(ScanRequest {
                folder: root.clone(),
                start: root,
                is_closing: false,
                is_from_events: false,
            });
        }
    } else if was_writing {
        folder.closing_at = Some(Instant::now() + CLOSING_DELAY);
    }
    folder.writers = writers;
}

/// When a record that failed to save is written again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attempt {
    /// Periodic saving, which waits out the pause after a failure.
    WhenDue,
    /// An account started or stopped, an epoch ended, or the guard is stopping.
    Now,
}

fn save_if_dirty(store: &crate::store::Store, folder: &mut Folder, attempt: Attempt) {
    if !folder.is_dirty {
        return;
    }
    let now = Instant::now();
    if attempt == Attempt::WhenDue
        && folder
            .save_failure
            .as_ref()
            .is_some_and(|failure| !failure.is_due(now))
    {
        return;
    }
    let path = folder.record.path.display();
    match store.save_folder(&folder.record) {
        Ok(()) => {
            folder.is_dirty = false;
            if let Some(failure) = folder.save_failure.take() {
                tracing::info!(
                    folder = %path,
                    attempts = failure.attempts(),
                    "saved a guarded folder's record again"
                );
            }
        }
        Err(error) => {
            let (failure, notice) =
                saving::failed(folder.save_failure.as_ref(), error.to_string(), now);
            match notice {
                Notice::Warn => tracing::warn!(
                    folder = %path,
                    %error,
                    "could not save a guarded folder's record; retrying less often until it works"
                ),
                Notice::Quiet => tracing::debug!(
                    folder = %path,
                    %error,
                    attempts = failure.attempts(),
                    "still could not save a guarded folder's record"
                ),
            }
            folder.save_failure = Some(failure);
        }
    }
}

/// Writes out changed records whose retry is due; for the periodic save.
pub(crate) fn save_due(core: &mut Core) {
    let Core { store, folders, .. } = core;
    for folder in folders.values_mut() {
        save_if_dirty(store, folder, Attempt::WhenDue);
    }
}

/// Writes out every changed record now; for stopping.
pub(crate) fn save_dirty(core: &mut Core) {
    let Core { store, folders, .. } = core;
    for folder in folders.values_mut() {
        save_if_dirty(store, folder, Attempt::Now);
    }
}

pub(crate) fn start_due_closings(shared: &Shared) {
    let now = Instant::now();
    let mut due = Vec::new();
    {
        let mut core = shared.core();
        for (path, folder) in &mut core.folders {
            if folder.closing_at.is_some_and(|at| at <= now) {
                folder.closing_at = None;
                due.push(ScanRequest {
                    folder: path.clone(),
                    start: path.clone(),
                    is_closing: true,
                    is_from_events: false,
                });
            }
        }
    }
    for request in due {
        shared.queue_scan(request);
    }
}

/// After the closing check: the epoch ends, unless an account started again meanwhile.
pub(crate) fn finish_closing(core: &mut Core, path: &Path) {
    let Some(folder) = core.folders.get_mut(path) else {
        return;
    };
    folder.is_closed = false;
    if !folder.writers.is_empty() || folder.closing_at.is_some() {
        return;
    }
    folder.record.epoch = None;
    folder.is_dirty = true;
    if folder.is_leaving {
        core.folders.remove(path);
        core.outside.retain(|(owner, _), _| owner != path);
        core.store.remove_folder(path);
        core.released.add(path.to_owned());
    } else {
        save_if_dirty(&core.store, folder, Attempt::Now);
    }
    if core
        .folders
        .values()
        .all(|folder| folder.record.epoch.is_none())
    {
        core.remembered_hooks.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::watch::Wake;

    fn folder(path: PathBuf) -> Folder {
        Folder {
            record: FolderRecord {
                path: path.clone(),
                ..FolderRecord::default()
            },
            writers: Vec::new(),
            was_writable: false,
            ready_at: None,
            inbox: Arc::new(Inbox::new(path, Arc::new(Wake::default()))),
            watcher: None,
            extras: BTreeMap::new(),
            hook_bases: BTreeMap::new(),
            is_walked: false,
            closing_at: None,
            is_closed: false,
            is_leaving: false,
            is_dirty: true,
            save_failure: None,
        }
    }

    fn attempts(folder: &Folder) -> u32 {
        folder
            .save_failure
            .as_ref()
            .map_or(0, saving::SaveFailure::attempts)
    }

    #[test]
    fn a_record_that_cannot_be_saved_is_retried_less_often_until_it_can() {
        let temp = tempfile::tempdir().expect("temp dir");
        let data = temp.path().join("guard");
        let store = Store::open(data.clone()).expect("store");
        let records = data.join("folders");
        std::fs::remove_dir(&records).expect("remove records folder");
        std::fs::write(&records, b"").expect("file in its place");
        let mut folder = folder(temp.path().join("shared"));

        save_if_dirty(&store, &mut folder, Attempt::WhenDue);
        assert_eq!(attempts(&folder), 1);
        for _ in 0..20 {
            save_if_dirty(&store, &mut folder, Attempt::WhenDue);
        }
        assert_eq!(
            attempts(&folder),
            1,
            "the periodic save waits after a failure"
        );
        save_if_dirty(&store, &mut folder, Attempt::Now);
        assert_eq!(
            attempts(&folder),
            2,
            "an account starting or stopping tries at once"
        );
        assert!(folder.is_dirty);

        std::fs::remove_file(&records).expect("remove file");
        crate::store::create_private_dir(&records).expect("records folder");
        save_if_dirty(&store, &mut folder, Attempt::WhenDue);
        assert!(folder.is_dirty, "still waiting out the pause");
        save_if_dirty(&store, &mut folder, Attempt::Now);
        assert!(!folder.is_dirty);
        assert!(folder.save_failure.is_none());
        assert!(store.load_folder(&folder.record.path).is_some());
    }
}
