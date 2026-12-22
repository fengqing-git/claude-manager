//! Copying what an account's own project folders hold into the library, and putting them away.
//! Blocking.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cm_conversations::{Origin, is_uuid};
use parking_lot::{Mutex, MutexGuard};

use super::bring::{Outcome, bring};
use super::folder::{Folder, insist};
use super::record::Use;
use super::survey::{Files, Found, Project, files, is_in_sight, take_in};
use super::{Clock, Places, RECORD};
use crate::conversation_status::ConversationMove;

/// After this long nobody still writes through a file opened before its folder was put away,
/// nor, where the view showed that folder, by a name Linux remembers for a second.
const LAST_WORD: Duration = Duration::from_millis(if cfg!(test) { 1500 } else { 300 });
const LAST_NAME: Duration = Duration::from_millis(1500);
/// How long putting folders away waits for other accounts: the shared folders of this one cannot
/// change meanwhile. A folder that is away already waits longer before it goes back.
const PATIENCE: Duration = Duration::from_secs(5);
const LAST_PATIENCE: Duration = Duration::from_secs(20);
/// Folders put away together; each is held open until it is done.
const AT_ONCE: usize = 16;
const MAX_NAMES: usize = 10_000;

/// One at a time on this computer: the library is every account's.
static WRITING: Mutex<()> = Mutex::new(());

fn writing(until: Instant) -> io::Result<MutexGuard<'static, ()>> {
    let writing = WRITING.try_lock_until(until);
    writing.ok_or_else(|| io::ErrorKind::TimedOut.into())
}

/// What became of the files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) copied: u64,
    pub(super) joined: u64,
    pub(super) present: u64,
    pub(super) diverged: u64,
    pub(super) failed: u64,
    /// Conversations that are not in the library yet.
    pub(super) waiting: u64,
    /// Project folders put away.
    pub(super) retired: u64,
}

impl Counts {
    /// Only the records count: a conversation can go on without its side files.
    pub(super) fn outcome(&self) -> ConversationMove {
        if self.waiting == 0 {
            ConversationMove::Done
        } else {
            ConversationMove::Unfinished
        }
    }

    fn count(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::New | Outcome::Completed => self.copied += 1,
            Outcome::Joined => self.joined += 1,
            Outcome::Present => self.present += 1,
            Outcome::Diverged => self.diverged += 1,
            Outcome::Skipped => {}
        }
    }
}

/// How each file was when all of it was brought over, by its path.
type Seen = HashMap<Vec<String>, (u64, i128)>;

/// A project folder of which the library has everything.
#[derive(Debug)]
pub(super) struct Settled {
    project: Project,
    seen: Seen,
}

/// Who may be writing to the account's own folders meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Writers {
    /// Linux does not have the view yet.
    None,
    /// The view leads to the library's folders now, but for those it still shows the account's
    /// own of.
    Shown,
    /// The view still leads to the account's own.
    All,
}

/// One go at an account's conversations.
pub(super) struct Merge<'a> {
    places: &'a Places,
    writers: Writers,
    /// The conversations open in Linux, in lower case.
    in_use: &'a HashSet<String>,
    clock: &'a Clock,
    pub(super) counts: Counts,
}

impl<'a> Merge<'a> {
    pub(super) fn new(
        places: &'a Places,
        writers: Writers,
        in_use: &'a HashSet<String>,
        clock: &'a Clock,
    ) -> Self {
        Self {
            places,
            writers,
            in_use,
            clock,
            counts: Counts::default(),
        }
    }

    /// Copies what the projects hold into the library, what is in use first, and answers those
    /// that can be put away; none while the view still leads to the account's own.
    pub(super) fn copy(&mut self, mut projects: Vec<Project>) -> Vec<Settled> {
        projects.sort_by_key(|project| !self.is_used(project));
        let mut settled = Vec::new();
        for project in &projects {
            match self.copy_one(project) {
                Ok(seen) => settled.extend(seen.map(|seen| Settled {
                    project: project.clone(),
                    seen,
                })),
                Err(error) => {
                    tracing::debug!(%error, "cannot bring a project folder of an account's own over");
                    self.counts.failed += 1;
                    self.counts.waiting += 1;
                }
            }
        }
        if self.writers != Writers::All {
            return settled;
        }
        // What was said in them while the rest was copied.
        for project in projects.iter().filter(|project| self.is_used(project)) {
            if let Err(error) = self.copy_used_again(project) {
                tracing::debug!(%error, "cannot bring a conversation in use up to date");
            }
        }
        Vec::new()
    }

    /// How its files were, if the library has all of them now.
    fn copy_one(&mut self, project: &Project) -> io::Result<Option<Seen>> {
        let _writing = writing(self.clock.until)?;
        let mut work = Work::open(self.places, project.clone())?;
        let is_written = self.is_written(project);
        let mut files = std::mem::take(&mut work.files);
        // The next go takes it in.
        self.counts.waiting += u64::from(files.has_new);
        let mut is_whole = !files.is_cut && !files.has_new;
        files.found.retain(|file| is_certain(file, is_written));
        files
            .found
            .sort_by_key(|file| (!self.is_open(file), Reverse(file.stamp.modified)));
        for file in &files.found {
            let brought = if self.clock.is_over() {
                Err(io::ErrorKind::TimedOut.into())
            } else {
                self.bring(&work, file, is_written)
            };
            match brought {
                Ok(outcome) => {
                    self.counts.count(outcome);
                    if !is_written {
                        work.seen.insert(file.path.clone(), file.state());
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "cannot bring a conversation's file into the library");
                    is_whole = false;
                    self.counts.failed += 1;
                    // Nor could Claude Code read what cannot be read here.
                    let is_waiting = file.is_conversation() && work.is_readable(file);
                    self.counts.waiting += u64::from(is_waiting);
                }
            }
        }
        Ok(is_whole.then_some(work.seen))
    }

    fn copy_used_again(&self, project: &Project) -> io::Result<()> {
        let _writing = writing(self.clock.until)?;
        let work = Work::open(self.places, project.clone())?;
        for file in &work.files.found {
            if self.is_open(file) && is_certain(file, true) {
                self.bring(&work, file, true)?;
            }
        }
        Ok(())
    }

    fn is_written(&self, project: &Project) -> bool {
        match self.writers {
            Writers::None => false,
            Writers::Shown => project.is_shown,
            Writers::All => true,
        }
    }

    fn is_open(&self, file: &Found) -> bool {
        self.in_use
            .contains(&file.conversation().to_ascii_lowercase())
    }

    fn is_used(&self, project: &Project) -> bool {
        let mut conversations = project.conversations.iter();
        conversations.any(|name| self.in_use.contains(&name.to_ascii_lowercase()))
    }

    fn bring(&self, work: &Work, file: &Found, is_written: bool) -> io::Result<Outcome> {
        let Some((name, parts)) = file.path.split_last() else {
            return Ok(Outcome::Skipped);
        };
        let Some(own) = work.own.below(parts, false)? else {
            return Ok(Outcome::Skipped);
        };
        let by = Use {
            is_open: self.is_open(file),
            is_written,
        };
        let library = || -> io::Result<Folder> {
            let folder = work.library.below(parts, true)?;
            folder.ok_or_else(|| io::ErrorKind::NotFound.into())
        };
        let outcome = bring(&own, name, by, library)?;
        if outcome == Outcome::New && file.is_conversation() {
            self.record_origin(file.conversation(), &work.project.host_name);
        }
        Ok(outcome)
    }

    /// Notes in the account's log that it started the conversation, as the view does for those
    /// started in the library.
    fn record_origin(&self, session: &str, project: &str) {
        if !is_uuid(session) {
            return;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let origin = Origin {
            session: session.to_owned(),
            project: project.to_owned(),
            account: self.places.account.clone(),
            at: now.map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            }),
        };
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600).custom_flags(nix::libc::O_NOFOLLOW);
        }
        let written = options
            .open(&self.places.origin_log)
            .and_then(|mut log| log.write_all(origin.line().as_bytes()));
        if let Err(error) = written {
            tracing::warn!(%error, "could not record which account started a conversation");
        }
    }

    /// Puts the settled project folders away. What was written to them since they were copied
    /// comes along, up to the last moment; a folder of which it does not goes back.
    pub(super) fn put_away(&mut self, settled: Vec<Settled>) {
        let until = self.clock.until.min(Instant::now() + PATIENCE);
        let mut settled = settled.into_iter();
        loop {
            let some: Vec<Settled> = settled.by_ref().take(AT_ONCE).collect();
            if some.is_empty() {
                return;
            }
            self.put_some_away(some, until);
        }
    }

    fn put_some_away(&mut self, settled: Vec<Settled>, until: Instant) {
        let mut away = Vec::new();
        for settled in settled {
            // Once the time is over Linux goes on without it, and may write there.
            let put = if self.clock.is_over() {
                Err(io::ErrorKind::TimedOut.into())
            } else {
                self.put_away_one(settled, until)
            };
            match put {
                Ok(one) => away.push(one),
                // The next go puts it away.
                Err(error) => {
                    tracing::debug!(%error, "cannot put a project folder of an account's own away");
                    self.counts.failed += 1;
                }
            }
        }
        if !away.is_empty() && self.writers != Writers::None {
            let is_shown = away.iter().any(|away| away.work.project.is_shown);
            std::thread::sleep(if is_shown { LAST_NAME } else { LAST_WORD });
        }
        for mut away in away {
            match self.finish(&mut away.work) {
                Ok(()) => self.counts.retired += 1,
                Err(error) => {
                    tracing::debug!(%error, "a project folder of an account's own goes back");
                    self.counts.failed += 1;
                    self.counts.waiting += 1;
                    away.put_back();
                }
            }
        }
    }

    fn put_away_one(&mut self, settled: Settled, until: Instant) -> io::Result<Away> {
        let _writing = writing(until)?;
        let mut work = Work::open(self.places, settled.project)?;
        work.seen = settled.seen;
        self.counts.waiting += u64::from(work.files.has_new);
        if work.files.is_cut || work.files.has_new {
            return Err(io::Error::other("there is more in it than was copied"));
        }
        let is_written = self.is_written(&work.project);
        let caught_up = self.catch_up(&mut work, is_written);
        self.counts.waiting += u64::from(caught_up.is_err());
        caught_up?;
        // Without the library's the view goes back to the account's own.
        if !is_in_sight(&work.library, &self.places.layout.rules, &work.project)? {
            return Err(io::Error::other("the library's folder is hidden by now"));
        }
        Away::put(self.places, work)
    }

    /// Brings over what was written to a folder until it was put away.
    fn finish(&self, work: &mut Work) -> io::Result<()> {
        let _writing = writing(Instant::now() + LAST_PATIENCE)?;
        if work.project.is_whole
            && self.writers != Writers::None
            && !take_in(&work.own, &self.places.layout.rules, &mut work.project)?
        {
            return Err(io::Error::other(
                "a conversation from elsewhere began there",
            ));
        }
        work.list()?;
        self.catch_up(work, false)
    }

    /// Brings over what is not as it was when it was copied.
    fn catch_up(&self, work: &mut Work, is_written: bool) -> io::Result<()> {
        for file in std::mem::take(&mut work.files).found {
            let is_as_before = work.seen.get(&file.path) == Some(&file.state());
            if is_as_before || !is_certain(&file, is_written) {
                continue;
            }
            self.bring(work, &file, is_written)?;
            if !is_written {
                work.seen.insert(file.path.clone(), file.state());
            }
        }
        Ok(())
    }
}

/// Whether a copy made now is one of the file or of its beginning. What gets written anew waits
/// until nobody writes there: the library would keep the older version.
fn is_certain(file: &Found, is_written: bool) -> bool {
    !is_written || file.is_only_added_to()
}

/// A project folder that is being brought over.
struct Work {
    project: Project,
    own: Folder,
    library: Folder,
    files: Files,
    seen: Seen,
}

impl Work {
    fn open(places: &Places, project: Project) -> io::Result<Self> {
        let private = Folder::open(&places.layout.private)?.ok_or(io::ErrorKind::NotFound)?;
        let library = Folder::open(&places.layout.library)?.ok_or(io::ErrorKind::NotFound)?;
        let own = private
            .child(&project.name)?
            .ok_or(io::ErrorKind::NotFound)?;
        let library = library.make(&project.host_name)?;
        library.tidy();
        let mut work = Self {
            own,
            library,
            project,
            files: Files::default(),
            seen: Seen::new(),
        };
        work.list()?;
        Ok(work)
    }

    fn list(&mut self) -> io::Result<()> {
        self.files = files(&self.own, &self.project)?;
        Ok(())
    }

    fn is_readable(&self, file: &Found) -> bool {
        let Some((name, parts)) = file.path.split_last() else {
            return false;
        };
        let read = self.own.below(parts, false).and_then(|folder| {
            let folder = folder.ok_or(io::ErrorKind::NotFound)?;
            folder.file(name)
        });
        !matches!(read, Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
    }
}

/// A project folder, or what of it goes to the library, in the backup.
struct Away {
    /// Its own folder is the one in the backup.
    work: Work,
    from: Folder,
    to: Folder,
    /// The entries that went there, by their names before and since.
    moved: Vec<(String, String)>,
}

impl Away {
    fn put(places: &Places, mut work: Work) -> io::Result<Self> {
        cm_platform::create_private_dir(&places.merged).map_err(io::Error::other)?;
        let merged = Folder::open(&places.merged)?.ok_or(io::ErrorKind::NotFound)?;
        let name = work.project.name.clone();
        let (from, to, moving) = if work.project.is_whole {
            let private = Folder::open(&places.layout.private)?;
            let private = private.ok_or(io::ErrorKind::NotFound)?;
            let new_name = free_name(&name, |new_name| Ok(merged.entry(new_name)?.is_none()))?;
            (private, merged, vec![(name, new_name)])
        } else {
            let conversations = work.project.conversations.iter();
            let entries: Vec<String> = conversations
                .flat_map(|name| [name.clone(), format!("{name}{RECORD}")])
                .collect();
            let new_name = free_name(&name, |new_name| {
                let Some(kept) = merged.child(new_name)? else {
                    return Ok(true);
                };
                for name in &entries {
                    if kept.entry(name)?.is_some() {
                        return Ok(false);
                    }
                }
                Ok(true)
            })?;
            let kept = merged.make(&new_name)?;
            let mut moving = Vec::new();
            for name in entries {
                if work.own.entry(&name)?.is_some() {
                    moving.push((name.clone(), name));
                }
            }
            let own = std::mem::replace(&mut work.own, kept.again()?);
            (own, kept, moving)
        };
        let mut away = Self {
            work,
            from,
            to,
            moved: Vec::new(),
        };
        match away.move_all(moving) {
            Ok(()) => Ok(away),
            Err(error) => {
                away.put_back();
                Err(error)
            }
        }
    }

    fn move_all(&mut self, moving: Vec<(String, String)>) -> io::Result<()> {
        for (name, new_name) in moving {
            insist(|| self.from.hand_over(&name, &self.to, &new_name))?;
            if self.work.project.is_whole {
                let own = self.to.child(&new_name);
                self.moved.push((name, new_name));
                self.work.own = own?.ok_or(io::ErrorKind::NotFound)?;
            } else {
                self.moved.push((name, new_name));
            }
        }
        Ok(())
    }

    /// Everything to where it was, for the next go.
    fn put_back(&self) {
        for (name, new_name) in &self.moved {
            if let Err(error) = insist(|| self.to.hand_over(new_name, &self.from, name)) {
                tracing::warn!(%error, "what was said last in a conversation is only in the backup");
            }
        }
    }
}

/// `name`, or the first of `name~2`, `name~3`, … that `is_free` accepts.
fn free_name(name: &str, is_free: impl Fn(&str) -> io::Result<bool>) -> io::Result<String> {
    for number in 1..MAX_NAMES {
        let name = match number {
            1 => name.to_owned(),
            _ => format!("{name}~{number}"),
        };
        if is_free(&name)? {
            return Ok(name);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
