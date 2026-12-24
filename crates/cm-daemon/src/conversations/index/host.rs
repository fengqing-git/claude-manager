//! The conversations an account sees through its conversation view, read on this computer
//! (`docs/conversation-sync.md` 〈對話檢視〉): the library's project folders its view shows, by the
//! same rules as its file server, and its own folder, where a name the library shows is hidden.
//! Each transcript is remembered by its length, time and inode, so a list built again only
//! lists and stats folders, and reads what was added to a transcript since; while nothing in
//! the folders changed (`changes`), it reuses the last read and does not even do that. Project
//! folders and transcripts are opened without following a link (`directory`). Blocking.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use cm_conversations::{Judge, Rules, Standing, TranscriptScan, Verdict, session_of};
use cm_proto::MAX_INDEXED_CONVERSATIONS;
use jiff::Timestamp;

use super::super::directory::{Directory, Identity, Kind, Stat};
use super::super::projects::verdict;
use super::changes::{FolderChanges, Mark};
use super::found::{Found, fill_unknown_folders};

/// Entries read from each side of the view, and from each project folder.
const MAX_FOLDERS: usize = 10_000;
const MAX_FILES: usize = 10_000;
/// Transcripts looked at in all; past it the list is partial.
const MAX_TRANSCRIPTS: usize = 50_000;
/// How long a list may reuse the last read before it reads the folders again whatever their
/// watch says, in case a change was never told.
const REREAD_EVERY: Duration = Duration::from_secs(60);

/// Where one account's conversations are on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HostLayout {
    /// This computer's Claude Code `projects` folder.
    pub(super) library: PathBuf,
    /// The account's own project folders.
    pub(super) private: PathBuf,
    pub(super) rules: Rules,
}

/// What a file was when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileKey {
    len: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

impl FileKey {
    fn of(stat: &Stat) -> Self {
        Self {
            len: stat.len,
            modified: stat.modified,
            inode: stat.inode,
        }
    }

    /// The same file with more at its end, as Claude Code writes a transcript.
    fn has_grown_from(&self, earlier: &Self) -> bool {
        self.inode == earlier.inode && self.len > earlier.len
    }
}

/// What one account's earlier lists read.
#[derive(Debug, Default)]
pub(super) struct HostMemo {
    transcripts: HashMap<PathBuf, Memoized>,
    /// Whether each library folder belongs to its shared folder, for the rules in `rules`,
    /// where that lasts as long as the folder is the same.
    folders: HashMap<PathBuf, (FileKey, bool)>,
    rules: Option<Rules>,
    /// The last read, while it may be reused.
    last: Option<LastRead>,
    /// How many lists read the folders.
    #[cfg(test)]
    reads: usize,
}

/// A read that nothing in the folders has changed since it began.
#[derive(Debug)]
struct LastRead {
    layout: HostLayout,
    /// Where the folders stood when it began.
    mark: Mark,
    found: Vec<Found>,
    is_partial: bool,
    read_at: Instant,
}

#[derive(Debug)]
struct Memoized {
    key: FileKey,
    scan: TranscriptScan,
}

#[derive(Debug, Default)]
pub(super) struct HostScan {
    /// Newest first.
    pub(super) found: Vec<Found>,
    /// A folder could not be read, a limit was reached or time ran out.
    pub(super) is_partial: bool,
    /// Something could not be looked at or read, or time ran out, so reading again may find
    /// more with nothing changed: such a read is not reused.
    has_misses: bool,
}

/// What a list left out.
#[derive(Debug, Default, Clone, Copy)]
struct Gaps {
    is_partial: bool,
    has_misses: bool,
}

impl Gaps {
    /// What could not be listed or read in time: the list says it is partial.
    fn unread(&mut self) {
        self.is_partial = true;
        self.has_misses = true;
    }

    /// What could not be looked at or read, and is left out without saying so.
    fn missed(&mut self) {
        self.has_misses = true;
    }
}

/// The two sides of the view, open while a list is built.
struct Sides {
    library: Option<Directory>,
    private: Option<Directory>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Library,
    Private,
}

/// A project folder as it was listed, to open it again by when its transcripts are read: a
/// handle held for every folder until then could run out of them.
struct Project {
    side: Side,
    name: String,
    identity: Identity,
}

/// A transcript file that may be one of the account's conversations.
struct Candidate {
    /// Where it is, as the memo knows it.
    path: PathBuf,
    project: Rc<Project>,
    /// Its name in its project folder.
    name: String,
    session: String,
    /// Its project folder, with the side of the view it is on.
    folder: String,
    key: FileKey,
    /// The shared folder a library transcript is under.
    shared: Option<usize>,
}

/// What was listed for a list, before any transcript is read.
struct Listed {
    sides: Sides,
    /// One per session, newest first.
    candidates: Vec<Candidate>,
    gaps: Gaps,
}

/// The account's conversations: the last read when nothing in the folders changed since it
/// began and it is under a minute old, else read anew (`scan`). A change made while a read
/// goes on makes the next list read again. `now` is when the build began; the system can take
/// long to say what changed, which is not counted in `budget`.
pub(super) fn scan_if_changed(
    layout: &HostLayout,
    memo: &mut HostMemo,
    changes: &FolderChanges,
    budget: Duration,
    now: Instant,
) -> HostScan {
    let mark = changes.mark(&[&layout.library, &layout.private], now);
    if let (Some(mark), Some(last)) = (&mark, &memo.last)
        && last.mark == *mark
        && last.layout == *layout
        && now.saturating_duration_since(last.read_at) < REREAD_EVERY
    {
        return HostScan {
            found: last.found.clone(),
            is_partial: last.is_partial,
            has_misses: false,
        };
    }
    memo.last = None;
    let scan = scan(layout, memo, budget);
    #[cfg(test)]
    {
        memo.reads += 1;
    }
    #[cfg(all(feature = "fake", unix))]
    crate::testing::note_read(crate::testing::ListRead::Folders);
    if let Some(mark) = mark
        && !scan.has_misses
    {
        memo.last = Some(LastRead {
            layout: layout.clone(),
            mark,
            found: scan.found.clone(),
            is_partial: scan.is_partial,
            read_at: now,
        });
    }
    scan
}

/// The account's conversations. Transcripts not read within `budget`, counted from when reading
/// them begins, are left as they were last read, or out, and the list says it is partial.
pub(super) fn scan(layout: &HostLayout, memo: &mut HostMemo, budget: Duration) -> HostScan {
    let listed = list(layout, memo);
    read(layout, memo, listed, budget)
}

fn list(layout: &HostLayout, memo: &mut HostMemo) -> Listed {
    if memo.rules.as_ref() != Some(&layout.rules) {
        memo.folders.clear();
        memo.rules = Some(layout.rules.clone());
    }
    let mut gaps = Gaps::default();
    let sides = Sides {
        library: open_side(&layout.library, &mut gaps),
        private: open_side(&layout.private, &mut gaps),
    };
    let mut candidates = Vec::new();
    let shown = library(layout, &sides, memo, &mut candidates, &mut gaps);
    private(&sides, &shown, &mut candidates, &mut gaps);
    Listed {
        sides,
        candidates: newest_first(candidates),
        gaps,
    }
}

fn read(layout: &HostLayout, memo: &mut HostMemo, listed: Listed, budget: Duration) -> HostScan {
    let deadline = Instant::now() + budget;
    let Listed {
        sides,
        candidates,
        mut gaps,
    } = listed;
    let mut found = Vec::new();
    let mut kept = HashMap::new();
    let mut opened = None;
    let judge = Judge::new(&layout.rules);
    for candidate in candidates {
        if found.len() >= MAX_INDEXED_CONVERSATIONS {
            gaps.is_partial = true;
            break;
        }
        let earlier = memo.transcripts.remove(&candidate.path);
        let open = || transcript(&sides, &mut opened, &candidate);
        let (read, is_stale) = up_to_date(&candidate, earlier, Instant::now() < deadline, open);
        if is_stale {
            gaps.unread();
        }
        let Some(read) = read else {
            if !is_stale {
                gaps.missed();
            }
            continue;
        };
        let updated_at = candidate
            .key
            .modified
            .and_then(|modified| Timestamp::try_from(modified).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH);
        let conversation = Found::of(
            &candidate.session,
            &read.scan.transcript,
            updated_at,
            candidate.shared.is_some(),
        );
        kept.insert(candidate.path, read);
        let Some(mut conversation) = conversation else {
            continue;
        };
        // A library folder is shown by a sample of its conversations; one that started
        // elsewhere (a sibling folder with the same code) is not this account's.
        if let Some(shared) = candidate.shared
            && !conversation.cwd.is_empty()
        {
            match judge.standing(shared, &conversation.cwd) {
                Standing::Inside => {}
                // Linux knows the folder by where it is, not by a link on this computer.
                Standing::Linked(folder) => conversation.cwd = folder,
                Standing::Outside | Standing::Unresolved => continue,
            }
        }
        found.push((candidate.folder, conversation));
    }
    memo.transcripts = kept;
    HostScan {
        found: fill_unknown_folders(found),
        is_partial: gaps.is_partial,
        has_misses: gaps.has_misses,
    }
}

/// `None` for a side that does not exist; one that cannot be opened makes the list partial.
fn open_side(path: &Path, gaps: &mut Gaps) -> Option<Directory> {
    match Directory::open(path) {
        Ok(side) => Some(side),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                gaps.unread();
            }
            None
        }
    }
}

/// The library's project folders the view shows, as candidates; returns the names they are
/// shown under.
fn library(
    layout: &HostLayout,
    sides: &Sides,
    memo: &mut HostMemo,
    candidates: &mut Vec<Candidate>,
    gaps: &mut Gaps,
) -> HashSet<String> {
    let mut shown = HashSet::new();
    let Some(library) = &sides.library else {
        return shown;
    };
    let Ok(names) = library.names(MAX_FOLDERS) else {
        gaps.unread();
        return shown;
    };
    let judge = Judge::new(&layout.rules);
    let has_own = |name: &str| {
        sides.private.as_ref().is_some_and(|private| {
            let found = private.stat_of(name);
            !matches!(found, Err(error) if error.kind() == io::ErrorKind::NotFound)
        })
    };
    for name in names {
        let Some((guest_name, shared)) = layout.rules.shown_name(&name) else {
            continue;
        };
        // A link to a folder is not one of the library's; one that cannot be opened is not
        // shown, as by the file server.
        let project = match library.directory(&name) {
            Ok(Some(project)) => project,
            Ok(None) => continue,
            Err(_) => {
                gaps.missed();
                continue;
            }
        };
        let Ok(stat) = project.stat() else {
            gaps.missed();
            continue;
        };
        let key = FileKey::of(&stat);
        let is_shown = match memo.folders.get(project.path()) {
            Some((known, is_shown)) if *known == key => *is_shown,
            _ => {
                let verdict = verdict(&project, &judge, shared);
                let is_shown =
                    verdict.is_some_and(|verdict| verdict.is_shown(|| has_own(&guest_name)));
                if verdict.is_none_or(Verdict::is_lasting) {
                    memo.folders
                        .insert(project.path().to_owned(), (key, is_shown));
                }
                is_shown
            }
        };
        if is_shown {
            shown.insert(guest_name);
            let folder = format!("library/{name}");
            files(
                &project,
                Side::Library,
                name,
                folder,
                Some(shared),
                candidates,
                gaps,
            );
        }
    }
    shown
}

/// The account's own project folders, but for names the library shows.
fn private(
    sides: &Sides,
    shown: &HashSet<String>,
    candidates: &mut Vec<Candidate>,
    gaps: &mut Gaps,
) {
    let Some(private) = &sides.private else {
        return;
    };
    let Ok(names) = private.names(MAX_FOLDERS) else {
        gaps.unread();
        return;
    };
    for name in names {
        if shown.contains(&name) {
            continue;
        }
        match private.directory(&name) {
            Ok(Some(project)) => {
                let folder = format!("own/{name}");
                files(
                    &project,
                    Side::Private,
                    name,
                    folder,
                    None,
                    candidates,
                    gaps,
                );
            }
            Ok(None) => {}
            Err(_) => gaps.unread(),
        }
    }
}

/// The `<id>.jsonl` files right in a project folder; never through a link.
fn files(
    project: &Directory,
    side: Side,
    name: String,
    folder: String,
    shared: Option<usize>,
    candidates: &mut Vec<Candidate>,
    gaps: &mut Gaps,
) {
    let Ok(names) = project.names(MAX_FILES) else {
        gaps.unread();
        return;
    };
    let listed = Rc::new(Project {
        side,
        name,
        identity: project.identity(),
    });
    for name in names {
        if candidates.len() >= MAX_TRANSCRIPTS {
            gaps.is_partial = true;
            return;
        }
        let Some(session) = session_of(&name).map(str::to_ascii_lowercase) else {
            continue;
        };
        let stat = match project.stat_of(&name) {
            Ok(stat) => stat,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    gaps.missed();
                }
                continue;
            }
        };
        if stat.kind != Kind::File {
            continue;
        }
        candidates.push(Candidate {
            path: project.path().join(&name),
            project: Rc::clone(&listed),
            name,
            session,
            folder: folder.clone(),
            key: FileKey::of(&stat),
            shared,
        });
    }
}

/// Opens a candidate's transcript in its project folder, opened again without following a
/// link and only if it is still the folder that was listed. The last folder opened is kept
/// for the next candidate.
fn transcript(
    sides: &Sides,
    opened: &mut Option<(Rc<Project>, Directory)>,
    candidate: &Candidate,
) -> Option<File> {
    let is_open = opened
        .as_ref()
        .is_some_and(|(project, _)| Rc::ptr_eq(project, &candidate.project));
    if !is_open {
        *opened = None;
        let side = match candidate.project.side {
            Side::Library => sides.library.as_ref()?,
            Side::Private => sides.private.as_ref()?,
        };
        let project = side.directory(&candidate.project.name).ok()??;
        if project.identity() != candidate.project.identity {
            return None;
        }
        *opened = Some((Rc::clone(&candidate.project), project));
    }
    let file = opened.as_ref()?.1.file(&candidate.name);
    #[cfg(all(feature = "fake", unix))]
    if file.is_some() {
        crate::testing::note_read(crate::testing::ListRead::Record);
    }
    file
}

/// One candidate per session, the newest copy, newest first.
fn newest_first(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut newest: HashMap<String, Candidate> = HashMap::new();
    for candidate in candidates {
        match newest.get(&candidate.session) {
            Some(known) if known.key.modified >= candidate.key.modified => {}
            _ => {
                newest.insert(candidate.session.clone(), candidate);
            }
        }
    }
    let mut candidates: Vec<Candidate> = newest.into_values().collect();
    candidates.sort_unstable_by(|first, second| {
        second
            .key
            .modified
            .cmp(&first.key.modified)
            .then_with(|| first.session.cmp(&second.session))
    });
    candidates
}

/// The transcript as it is now: remembered when unchanged, continued when it only grew, else
/// read again. Out of time, what was remembered stays, and the second value says it is stale.
fn up_to_date(
    candidate: &Candidate,
    earlier: Option<Memoized>,
    is_in_time: bool,
    open: impl FnOnce() -> Option<File>,
) -> (Option<Memoized>, bool) {
    match earlier {
        Some(earlier) if earlier.key == candidate.key => (Some(earlier), false),
        Some(earlier) if !is_in_time => (Some(earlier), true),
        None if !is_in_time => (None, true),
        Some(mut earlier) if candidate.key.has_grown_from(&earlier.key) => {
            let grown =
                open().and_then(|mut file| earlier.scan.grow(&mut file, candidate.key.len).ok());
            if grown.is_none() {
                return (None, false);
            }
            earlier.key = candidate.key;
            (Some(earlier), false)
        }
        _ => {
            let read =
                open().and_then(|mut file| TranscriptScan::read(&mut file, candidate.key.len).ok());
            let read = read.map(|scan| Memoized {
                key: candidate.key,
                scan,
            });
            (read, false)
        }
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
