//! How many project folders an account's conversation view shows, worked out on this computer
//! the way its file server lists them (`docs/conversation-sync.md`): the library's folders that
//! have a name in the view and whose conversations say they belong, and the account's own, the
//! library winning a name both have. Remembered for a few seconds so the settings page stays
//! quick, and never counted twice at once for one account.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_conversations::{Judge, Rules, Verdict, is_protected, transcript_cwd};
use cm_instance::ConversationLayout;
use cm_model::InstanceId;

use super::directory::Directory;

/// Conversations read to decide whether a library folder belongs, as the file servers do.
const RECORDS_CHECKED: usize = 3;
/// Entries tried for those, so odd entries named `*.jsonl` cannot make it unbounded.
const ATTEMPTS: usize = 16;
/// Entries of a library folder listed to find those, which Linux may fill without end.
const MAX_LISTED: usize = 4096;
const RECORD_BYTES_READ: u64 = 64 * 1024;
/// Entries read from each side of the view.
const MAX_FOLDERS: usize = 10_000;
/// Library folders whose conversations are read in one count; past it, the count gives up
/// rather than read without end what an account may have written there.
const MAX_JUDGED: usize = 1_000;
const FRESH_FOR: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct ProjectCounts {
    counts: Mutex<HashMap<InstanceId, Counted>>,
}

struct Counted {
    layout: ConversationLayout,
    /// When the last count for `layout` finished, and what it found.
    found: Option<(Instant, Option<u32>)>,
    is_counting: bool,
}

impl Counted {
    fn new(layout: ConversationLayout) -> Self {
        Self {
            layout,
            found: None,
            is_counting: false,
        }
    }

    fn last(&self) -> Option<u32> {
        self.found.and_then(|(_, found)| found)
    }
}

impl ProjectCounts {
    /// The account's count for `layout`, waiting at most `limit` for a fresh one; a slower
    /// count finishes in the background for the next ask. `None` while it cannot be counted.
    pub(crate) async fn get(
        self: &Arc<Self>,
        id: InstanceId,
        layout: ConversationLayout,
        limit: Duration,
    ) -> Option<u32> {
        let earlier = {
            let mut counts = self.lock();
            let entry = counts
                .entry(id)
                .or_insert_with(|| Counted::new(layout.clone()));
            if entry.layout != layout {
                *entry = Counted::new(layout.clone());
            }
            if let Some((at, found)) = entry.found
                && at.elapsed() < FRESH_FOR
            {
                return found;
            }
            if entry.is_counting {
                return entry.last();
            }
            entry.is_counting = true;
            entry.last()
        };
        let finish = Finish {
            counts: Arc::clone(self),
            id,
            layout,
            found: None,
        };
        let counting = tokio::task::spawn_blocking(move || {
            let mut finish = finish;
            finish.found = count(&finish.layout).ok();
            finish.found
        });
        match tokio::time::timeout(limit, counting).await {
            Ok(Ok(found)) => found,
            Ok(Err(_)) => None,
            Err(_) => earlier,
        }
    }

    /// Forgets accounts that are not in `ids`.
    pub(crate) fn keep_only(&self, ids: &[InstanceId]) {
        self.lock().retain(|id, _| ids.contains(id));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<InstanceId, Counted>> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Records a count when it ends, even by a panic.
struct Finish {
    counts: Arc<ProjectCounts>,
    id: InstanceId,
    layout: ConversationLayout,
    found: Option<u32>,
}

impl Drop for Finish {
    fn drop(&mut self) {
        let mut counts = self.counts.lock();
        // A count for layout the account no longer has is of no use.
        if let Some(entry) = counts.get_mut(&self.id)
            && entry.layout == self.layout
        {
            entry.is_counting = false;
            entry.found = Some((Instant::now(), self.found));
        }
    }
}

/// The project folders the view shows. Blocking.
pub(crate) fn count(layout: &ConversationLayout) -> io::Result<u32> {
    let mut names = library_names(&layout.library, &layout.rules)?;
    names.extend(own_names(&layout.private)?);
    Ok(u32::try_from(names.len()).unwrap_or(u32::MAX))
}

fn library_names(library: &Path, rules: &Rules) -> io::Result<HashSet<String>> {
    let mut shown = HashSet::new();
    let mut judged = 0;
    let judge = Judge::new(rules);
    let library = Directory::open(library)?;
    for host_name in library.names(MAX_FOLDERS)? {
        let Some((name, folder)) = rules.shown_name(&host_name) else {
            continue;
        };
        // A link to a folder is not one of the library's.
        let Ok(Some(project)) = library.directory(&host_name) else {
            continue;
        };
        judged += 1;
        if judged > MAX_JUDGED {
            return Err(io::Error::other("too many project folders to count"));
        }
        // An account's own folder that stays instead of it counts by the same name.
        if verdict(&project, &judge, folder).is_some_and(|verdict| verdict.is_shown(|| false)) {
            shown.insert(name);
        }
    }
    Ok(shown)
}

/// Whether every sampled conversation of the library folder started inside shared folder
/// `folder`; one without any belongs. `None` for one that cannot be read, which does not.
pub(super) fn verdict(project: &Directory, judge: &Judge<'_>, folder: usize) -> Option<Verdict> {
    let records = records(project)?;
    let mut cwds = Vec::new();
    let mut sampled = 0;
    for name in records.iter().take(ATTEMPTS) {
        let Some(record) = project.file(name) else {
            continue;
        };
        cwds.extend(transcript_cwd(record, RECORD_BYTES_READ));
        sampled += 1;
        if sampled == RECORDS_CHECKED {
            break;
        }
    }
    Some(judge.verdict(folder, cwds.iter().map(String::as_str)))
}

/// The names of the folder's conversation records, sorted, among its first [`MAX_LISTED`]
/// entries.
fn records(project: &Directory) -> Option<Vec<String>> {
    let mut records: Vec<String> = project
        .names(MAX_LISTED)
        .ok()?
        .into_iter()
        .filter(|name| is_protected(name))
        .collect();
    records.sort_unstable();
    Some(records)
}

fn own_names(private: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(private) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(entries
        .take(MAX_FOLDERS)
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect())
}

#[cfg(test)]
mod tests;
