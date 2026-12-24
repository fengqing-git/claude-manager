//! The guard's state and its threads: one handles watched changes as they come, one walks
//! folders (when an account starts or stops, and when events were lost), and one looks once a
//! second at what sends git out of the folders.

mod across;
mod aside;
mod folders;
mod own;
pub(crate) mod poll;
mod released;
mod saving;
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod testing;
mod work;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::blobs::Blobs;
use crate::check::Owner;
use crate::check::outside::Registry;
use crate::global::{GlobalPaths, RememberedHooks};
use crate::item::Report;
use crate::quarantine::Quarantine;
use crate::store::{FolderRecord, Store};
use crate::watch::{Inbox, Wake, Watcher};

use self::aside::Aside;
pub(crate) use self::folders::{Desired, apply};
pub(crate) use self::released::Released;
pub(crate) use self::work::with_env;

/// How long after the last account stops its changes still count as the account's: a VM's
/// last writes can land just after it is reported stopped.
const CLOSING_DELAY: Duration = Duration::from_secs(3);
/// How far a file's change time may fall behind the moment of the change, for times that
/// round down. An epoch reaches back this far; a folder new to the guard, whose epoch does
/// not, is given to Linux only this long after its epoch starts.
pub(crate) const SLACK: Duration = Duration::from_secs(1);
/// How often changed baselines are written out (less often while writing them fails).
const SAVE_INTERVAL: Duration = Duration::from_secs(1);
/// How often configuration and links outside shared folders (read through pointers leading
/// out of folders, by repositories' own configuration, and by the global one) are looked at
/// again, while an account can change some folder: no folder's events cover them.
pub(crate) const OUTSIDE_POLL: Duration = Duration::from_secs(1);
/// Walks waiting for one folder before they merge into one of the whole folder.
const MAX_QUEUED_SCANS: usize = 256;
/// The least time between the end of one walk and the start of the same walk again, when
/// watched changes ask for it.
const RESCAN_GAP: Duration = Duration::from_secs(5);

pub(crate) type ReportFn = Box<dyn Fn(Report) + Send + Sync>;

pub(crate) struct Core {
    pub(crate) store: Store,
    pub(crate) blobs: Blobs,
    pub(crate) quarantine: Quarantine,
    pub(crate) home: PathBuf,
    pub(crate) folders: BTreeMap<PathBuf, Folder>,
    pub(crate) global: GlobalPaths,
    pub(crate) remembered_hooks: RememberedHooks,
    pub(crate) global_files: Vec<PathBuf>,
    pub(crate) released: Released,
    pub(crate) outside: Registry,
}

pub(crate) struct Folder {
    pub(crate) record: FolderRecord,
    /// Accounts able to change the folder that are running now.
    pub(crate) writers: Vec<String>,
    /// Some account could change the folder at some point while the guard ran.
    pub(crate) was_writable: bool,
    /// Linux must not be given the folder before then: it is new to the guard, which takes
    /// what was in it until its epoch started as the user's.
    pub(crate) ready_at: Option<Instant>,
    pub(crate) inbox: Arc<Inbox>,
    pub(crate) watcher: Option<Watcher>,
    pub(crate) extras: BTreeMap<PathBuf, BTreeSet<Owner>>,
    /// Where each git folder's hooks may run from, as seen while the folder is guarded.
    pub(crate) hook_bases: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Walked whole since the guard started: where its repositories send git is known.
    pub(crate) is_walked: bool,
    /// When the closing check is due, after the last account stopped.
    pub(crate) closing_at: Option<Instant>,
    /// The closing check is done; the epoch ends once every folder was walked.
    pub(crate) is_closed: bool,
    /// No longer guarded once its closing check is done.
    pub(crate) is_leaving: bool,
    pub(crate) is_dirty: bool,
    /// Set while the record cannot be written; retries then wait longer each time.
    pub(crate) save_failure: Option<saving::SaveFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScanRequest {
    pub(crate) folder: PathBuf,
    pub(crate) start: PathBuf,
    /// The closing check after the last account stopped; ends the epoch when done.
    pub(crate) is_closing: bool,
    /// Asked for by watched changes rather than by an account starting or stopping; these
    /// wait a while after the same walk, so a VM cannot keep the Mac walking without pause.
    pub(crate) is_from_events: bool,
}

pub(crate) struct Shared {
    core: Mutex<Core>,
    pub(crate) wake: Arc<Wake>,
    scans: Mutex<VecDeque<ScanRequest>>,
    /// When each walk (folder, start) last finished.
    finished: Mutex<HashMap<(PathBuf, PathBuf), Instant>>,
    scan_ready: Condvar,
    pub(crate) stop: AtomicBool,
    /// Jobs taken but not finished, so `settle` knows when everything is handled.
    busy: AtomicUsize,
    aside: Aside<poll::Subject>,
    report: ReportFn,
}

impl Shared {
    pub(crate) fn new(core: Core, report: ReportFn) -> Self {
        Self {
            core: Mutex::new(core),
            wake: Arc::new(Wake::default()),
            scans: Mutex::default(),
            finished: Mutex::default(),
            scan_ready: Condvar::new(),
            stop: AtomicBool::new(false),
            busy: AtomicUsize::new(0),
            aside: Aside::default(),
            report,
        }
    }

    pub(crate) fn core(&self) -> MutexGuard<'_, Core> {
        // A panic while holding the lock leaves the state usable: every change is whole.
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn send(&self, reports: Vec<Report>) {
        for report in reports {
            (self.report)(report);
        }
    }

    /// Queues a walk. Past a bound, a folder's waiting walks merge into one of the whole
    /// folder, so a VM moving folders around faster than they can be walked cannot grow the
    /// queue without end.
    pub(crate) fn queue_scan(&self, request: ScanRequest) {
        let mut scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        let covers = |queued: &ScanRequest| {
            queued.folder == request.folder
                && queued.start == queued.folder
                && queued.is_closing == request.is_closing
        };
        if !scans.contains(&request) && !scans.iter().any(covers) {
            scans.push_back(request.clone());
        }
        let waiting = scans
            .iter()
            .filter(|queued| queued.folder == request.folder)
            .count();
        if waiting > MAX_QUEUED_SCANS {
            let is_closing = scans
                .iter()
                .any(|queued| queued.folder == request.folder && queued.is_closing);
            scans.retain(|queued| queued.folder != request.folder);
            scans.push_back(ScanRequest {
                start: request.folder.clone(),
                folder: request.folder,
                is_closing,
                is_from_events: !is_closing,
            });
        }
        drop(scans);
        self.scan_ready.notify_all();
    }

    /// The first walk that may start now, waiting for one if needed.
    fn next_scan(&self) -> Option<ScanRequest> {
        let mut scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            let now = Instant::now();
            let mut wait = Duration::from_secs(1);
            let due = {
                let finished = self.finished.lock().unwrap_or_else(PoisonError::into_inner);
                scans.iter().position(|request| {
                    let ready_at = request
                        .is_from_events
                        .then(|| finished.get(&(request.folder.clone(), request.start.clone())))
                        .flatten()
                        .map(|at| *at + RESCAN_GAP);
                    match ready_at {
                        Some(at) if at > now => {
                            wait = wait.min(at - now);
                            false
                        }
                        _ => true,
                    }
                })
            };
            if let Some(request) = due.and_then(|index| scans.remove(index)) {
                self.busy.fetch_add(1, Ordering::SeqCst);
                return Some(request);
            }
            scans = self
                .scan_ready
                .wait_timeout(scans, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn finished(&self, request: &ScanRequest) {
        self.finished
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                (request.folder.clone(), request.start.clone()),
                Instant::now(),
            );
    }

    pub(crate) fn shut_down(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.scan_ready.notify_all();
        self.wake.notify();
    }

    /// Whether nothing is waiting or running.
    pub(crate) fn is_idle(&self) -> bool {
        let is_scanning = !self
            .scans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if is_scanning || self.busy.load(Ordering::SeqCst) > 0 {
            return false;
        }
        let core = self.core();
        core.folders
            .values()
            .all(|folder| folder.inbox.is_idle() && folder.closing_at.is_none())
    }
}

/// Handles watched changes and timed work until the guard stops.
pub(crate) fn run_events(shared: &Shared) {
    let mut seen = 0;
    let mut last_save = Instant::now();
    while !shared.stop.load(Ordering::Relaxed) {
        shared.busy.fetch_add(1, Ordering::SeqCst);
        work::handle_events(shared);
        folders::start_due_closings(shared);
        if last_save.elapsed() >= SAVE_INTERVAL {
            folders::save_due(&mut shared.core());
            last_save = Instant::now();
        }
        shared.busy.fetch_sub(1, Ordering::SeqCst);
        shared.wake.wait(&mut seen, Instant::now() + SAVE_INTERVAL);
    }
    folders::save_dirty(&mut shared.core());
}

/// Walks folders as requested until the guard stops.
pub(crate) fn run_scans(shared: &Shared) {
    while let Some(request) = shared.next_scan() {
        work::scan(shared, &request);
        shared.finished(&request);
        shared.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Writes out every changed record and stops watching; for shutting down.
pub(crate) fn close(shared: &Shared) {
    let mut core = shared.core();
    folders::save_dirty(&mut core);
    core.folders.clear();
}
