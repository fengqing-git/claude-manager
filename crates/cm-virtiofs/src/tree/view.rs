//! What a conversation view knows beyond an ordinary share: the rules that say which first-level
//! names come from the library, which library folders belong to the account, and where the
//! conversations it starts there are recorded. The tree operations that use this are in
//! `view_ops.rs`.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cm_conversations::{Origin, Route, Rules, is_protected, transcript_cwd};
use nix::dir::{Dir, Type};
use nix::errno::Errno;
use nix::fcntl::{OFlag, openat};
use nix::sys::stat::{Mode, fstat};
use parking_lot::Mutex;

use super::attr::Kind;
use super::{Conversations, FsResult};

/// How many records of a library folder are read to decide whether it belongs.
const RECORDS_CHECKED: usize = 3;
const RECORD_BYTES_READ: u64 = 64 << 10;
/// Past this many folders, verdicts are worked out again each time instead of remembered.
const MAX_VERDICTS: usize = 1 << 16;

pub(super) struct View {
    pub(super) library: PathBuf,
    settings: Mutex<Settings>,
}

struct Settings {
    rules: Arc<Rules>,
    origin_log: PathBuf,
    account: String,
    /// Bumped by each change of rules, so that a verdict reached under the old ones is not kept.
    generation: u64,
    verdicts: HashMap<String, bool>,
}

impl View {
    pub(super) fn new(conversations: &Conversations) -> Self {
        Self {
            library: conversations.library.clone(),
            settings: Mutex::new(Settings {
                rules: Arc::new(conversations.rules.clone()),
                origin_log: conversations.origin_log.clone(),
                account: conversations.account.clone(),
                generation: 0,
                verdicts: HashMap::new(),
            }),
        }
    }

    /// Takes on everything but the library. Says whether the rules changed.
    pub(super) fn update(&self, conversations: &Conversations) -> bool {
        let mut settings = self.settings.lock();
        settings.origin_log = conversations.origin_log.clone();
        settings.account = conversations.account.clone();
        if *settings.rules == conversations.rules {
            return false;
        }
        settings.rules = Arc::new(conversations.rules.clone());
        settings.generation += 1;
        settings.verdicts.clear();
        true
    }

    fn rules(&self) -> Arc<Rules> {
        self.settings.lock().rules.clone()
    }

    /// The library folder for the first-level name `name`, with the shared folder it would
    /// belong to. Only a name the library folder maps back to counts, so that every library
    /// folder has exactly one name in the view.
    pub(super) fn library_name(&self, name: &str) -> Option<(String, usize)> {
        let rules = self.rules();
        let Route::Library { host_name, folder } = rules.route(name) else {
            return None;
        };
        let is_mutual = rules
            .guest_name(&host_name)
            .is_some_and(|back| back.0 == name && back.1 == folder);
        is_mutual.then_some((host_name, folder))
    }

    /// The first-level name the library folder `host_name` has in the view, if any.
    pub(super) fn guest_name(&self, host_name: &str) -> Option<(String, usize)> {
        let (name, folder) = self.rules().guest_name(host_name)?;
        let found = self.library_name(&name)?;
        (found.0 == host_name && found.1 == folder).then_some((name, folder))
    }

    /// Whether the first-level name `name` is the library's, whether or not the folder exists.
    pub(super) fn routes_to_library(&self, name: &[u8]) -> bool {
        std::str::from_utf8(name).is_ok_and(|name| self.rules().route(name) != Route::Private)
    }

    /// Whether the library folder `host_name`, in `library_root`, holds the conversations of
    /// shared folder `folder`. A folder without any record yet counts as belonging. Remembered
    /// until the rules change.
    pub(super) fn belongs(
        &self,
        library_root: &impl AsFd,
        host_name: &str,
        folder: usize,
    ) -> FsResult<bool> {
        let (rules, generation) = {
            let settings = self.settings.lock();
            if let Some(&verdict) = settings.verdicts.get(host_name) {
                return Ok(verdict);
            }
            (settings.rules.clone(), settings.generation)
        };
        // Every record read must agree: one that says elsewhere means the folder is shared
        // with a sibling whose project code is the same.
        let verdict = record_cwds(library_root, host_name)?
            .iter()
            .all(|cwd| rules.belongs(folder, cwd));
        self.remember(host_name, verdict, generation);
        Ok(verdict)
    }

    /// For a folder the guest has just made in the library.
    pub(super) fn note_created(&self, host_name: &str) {
        let generation = self.settings.lock().generation;
        self.remember(host_name, true, generation);
    }

    fn remember(&self, host_name: &str, verdict: bool, generation: u64) {
        let mut settings = self.settings.lock();
        if settings.generation == generation && settings.verdicts.len() < MAX_VERDICTS {
            settings.verdicts.insert(host_name.to_owned(), verdict);
        }
    }

    /// Appends one line to the origin log. Failing to record must not fail the guest's create.
    pub(super) fn record_origin(&self, session: &str, project: &str) {
        let (path, account) = {
            let settings = self.settings.lock();
            (settings.origin_log.clone(), settings.account.clone())
        };
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        let line = Origin {
            session: session.to_owned(),
            project: project.to_owned(),
            account,
            at,
        }
        .line();
        let written = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
            .and_then(|mut log| log.write_all(line.as_bytes()));
        if let Err(error) = written {
            tracing::warn!(%error, "could not record where a conversation started");
        }
    }
}

/// The working directories named by up to [`RECORDS_CHECKED`] of the folder's records.
fn record_cwds(library_root: &impl AsFd, host_name: &str) -> FsResult<Vec<String>> {
    let flags = OFlag::O_RDONLY
        | OFlag::O_DIRECTORY
        | OFlag::O_NOFOLLOW
        | OFlag::O_CLOEXEC
        | OFlag::O_NONBLOCK;
    let folder = openat(library_root.as_fd(), host_name, flags, Mode::empty())?;
    let mut folder = Dir::from_fd(folder)?;
    let mut records = Vec::new();
    for entry in folder.iter() {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if !is_protected(name) || !matches!(entry.file_type(), Some(Type::File) | None) {
            continue;
        }
        records.push(name.to_owned());
        if records.len() == RECORDS_CHECKED {
            break;
        }
    }
    let mut cwds = Vec::new();
    for name in records {
        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        let record = match openat(folder.as_fd(), name.as_str(), flags, Mode::empty()) {
            Ok(record) => record,
            // Gone, or swapped for something that is not a file, since the listing.
            Err(Errno::ENOENT | Errno::ELOOP) => continue,
            Err(error) => return Err(error),
        };
        if Kind::of(&fstat(&record)?) != Kind::Regular {
            continue;
        }
        if let Some(cwd) = transcript_cwd(File::from(record), RECORD_BYTES_READ) {
            cwds.push(cwd);
        }
    }
    Ok(cwds)
}
