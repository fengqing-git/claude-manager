//! Guards git repositories in shared folders. A VM can write into a shared folder; git on the
//! Mac would then run whatever configuration or hooks it planted there. While an account that
//! can change a folder runs, the guard watches the folder's git files: dangerous configuration
//! that appears is taken back out, and new hooks are moved away, each kept so the user can put
//! it back. Changes while no such account runs are the user's own and become the baseline.
//!
//! The list of dangerous configuration and the reasons are in docs/git-guard.md.

mod baseline;
mod blobs;
mod bytes;
mod check;
mod config;
mod engine;
mod fsops;
mod global;
mod item;
mod path_text;
mod paths;
mod quarantine;
mod repo;
mod restore;
mod rules;
mod scan;
mod store;
mod watch;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use item::{Item, ItemKind, ItemState, Report, RestoreError};

use crate::blobs::Blobs;
use crate::check::outside::Registry;
use crate::engine::{Core, Desired, Released, Shared};
use crate::global::{GlobalPaths, RememberedHooks};
use crate::quarantine::Quarantine;
use crate::store::Store;

/// How long `settle` wants nothing to happen before calling the guard settled.
const QUIET: Duration = Duration::from_millis(300);
/// The longest [`Guard::sharing_ready_at`] can be away.
pub const SHARING_DELAY: Duration = engine::SLACK;

#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    #[error("could not open the guard's files")]
    Open(#[from] io::Error),
}

pub struct GuardOptions {
    /// Where the guard keeps baselines and what it took out; private to the user.
    pub data_dir: PathBuf,
    pub home: PathBuf,
    /// The user's global git configuration files; see [`global_config_files`].
    pub global_config: Vec<PathBuf>,
}

/// The global configuration files git reads for a user with this home folder.
pub fn global_config_files(home: &std::path::Path) -> Vec<PathBuf> {
    global::global_files(home)
}

/// A shared folder to guard, with the running accounts that can change it (their commands,
/// such as `claude2`). An empty list means no account can change it right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardedFolder {
    pub path: PathBuf,
    pub writers: Vec<String>,
}

pub struct Guard {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    has_folders: AtomicBool,
}

impl Guard {
    /// Starts the guard's threads. `report` hears about everything taken out and every
    /// change that could not be undone; it is called on the guard's threads.
    pub fn start(
        options: GuardOptions,
        report: impl Fn(Report) + Send + Sync + 'static,
    ) -> Result<Self, GuardError> {
        let store = Store::open(options.data_dir.clone())?;
        let blobs = Blobs::open(options.data_dir.join("blobs"))?;
        let quarantine = Quarantine::open(options.data_dir.join("quarantine"))?;
        let core = Core {
            store,
            blobs,
            quarantine,
            global_files: options.global_config,
            home: options.home,
            folders: BTreeMap::new(),
            global: GlobalPaths::default(),
            remembered_hooks: RememberedHooks::default(),
            released: Released::default(),
            outside: Registry::default(),
        };
        let shared = Arc::new(Shared::new(core, Box::new(report)));
        let mut threads = Vec::new();
        for (name, run) in [
            ("cm-gitguard-events", engine::run_events as fn(&Shared)),
            ("cm-gitguard-scans", engine::run_scans as fn(&Shared)),
            ("cm-gitguard-outside", engine::poll::run as fn(&Shared)),
        ] {
            let worker = Arc::clone(&shared);
            let thread = std::thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || run(&worker));
            match thread {
                Ok(thread) => threads.push(thread),
                Err(error) => {
                    shared.shut_down();
                    for thread in threads {
                        let _ = thread.join();
                    }
                    return Err(GuardError::Open(error));
                }
            }
        }
        Ok(Self {
            shared,
            threads: Mutex::new(threads),
            has_folders: AtomicBool::new(false),
        })
    }

    /// Sets which folders are guarded and which accounts that can change them are running.
    /// Blocking: it starts watching new folders.
    pub fn set_folders(&self, folders: Vec<GuardedFolder>) {
        let is_first = !self.has_folders.swap(true, Ordering::AcqRel);
        let desired = folders
            .into_iter()
            .map(|folder| Desired {
                path: folder.path,
                writers: folder.writers,
            })
            .collect();
        engine::apply(&self.shared, desired, is_first);
    }

    /// When Linux may be given the folders guarded so far, if not yet. A folder that gains
    /// writers when it is new to the guard (no account could change it before) takes what is
    /// in it up to that moment as the user's, so the caller must tell the guard before Linux
    /// can write the folder, and let Linux have it only from this time on: a write in the
    /// second before could still carry a time from before the guard took the folder.
    pub fn sharing_ready_at(&self) -> Option<Instant> {
        let now = Instant::now();
        let core = self.shared.core();
        core.folders
            .values()
            .filter_map(|folder| folder.ready_at)
            .filter(|at| *at > now)
            .max()
    }

    /// From now until the guard stops, no folder counts as new: for when Linux may have been
    /// given a folder before the guard heard of it.
    pub fn take_no_folder_as_new(&self) {
        self.shared.core().released.cover_all();
    }

    /// Everything taken out, newest first.
    pub fn items(&self) -> Vec<Item> {
        let core = self.shared.core();
        core.quarantine
            .items()
            .iter()
            .rev()
            .map(Item::from)
            .collect()
    }

    /// Puts an item back, only if what the guard left in its place is still there unchanged.
    /// Blocking.
    pub fn restore(&self, id: &str) -> Result<Item, RestoreError> {
        restore::restore(&self.shared, id)
    }

    /// Waits until every change made so far has been handled; `false` on timeout. For tests.
    pub fn settle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut quiet_since: Option<Instant> = None;
        loop {
            {
                let core = self.shared.core();
                for folder in core.folders.values() {
                    if let Some(watcher) = &folder.watcher {
                        watcher.flush();
                    }
                }
            }
            if self.shared.is_idle() {
                let since = *quiet_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= QUIET {
                    return true;
                }
            } else {
                quiet_since = None;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The most changes that ever waited at once in one folder. For tests.
    pub fn peak_pending(&self) -> usize {
        let core = self.shared.core();
        core.folders
            .values()
            .map(|folder| folder.inbox.peak())
            .max()
            .unwrap_or(0)
    }

    /// Stops the guard: waits for its threads, saves its state, and stops watching. Changes
    /// after this go unnoticed until the next start, which checks folders an account could
    /// change while it was stopped. Blocking.
    pub fn stop(&self) {
        self.shared.shut_down();
        let threads =
            std::mem::take(&mut *self.threads.lock().unwrap_or_else(PoisonError::into_inner));
        for thread in threads {
            let _ = thread.join();
        }
        engine::close(&self.shared);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
    }
}
