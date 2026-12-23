//! What a worktree holds, as this computer sees it, in one number: every name in it with its
//! kind, size and times, git's index and HEAD for it, and the repository's own settings that say
//! what git finds in it. The same number as when git last looked through it means nothing in it
//! changed since, so git does not look again (`looks.rs`, `spare_look.rs`). A program can set a
//! file's times back; git goes by the same times.
//!
//! Going through a worktree that is too big for that would only take its time again before git
//! looks: such a one is left to git for a while without trying.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::Metadata;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::Site;
use super::plain::{self, is_plain};
use super::scan::admin_on_disk;

/// Past this many names, git looks.
const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 128;
/// How long going through the names may take; past it, git looks.
const LIMIT: Duration = Duration::from_secs(3);
/// How long a worktree this cannot be done for is left to git without trying.
const LEFT_FOR: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) mark: u64,
    /// When something in it changed last.
    pub(super) changed: SystemTime,
    /// Which files its settings were in, those written anew the same being others.
    pub(super) settings: u64,
}

/// Why what a worktree holds is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unseen {
    /// Not all of it could be read this time, or a link took its place.
    Unread,
    /// It took too long, which it may not the next time: this computer then remembers more of it.
    Slow,
    /// It is too big, or has a repository of its own in it, whose commits and index are not seen
    /// here.
    ForGit,
}

impl From<std::io::Error> for Unseen {
    fn from(_: std::io::Error) -> Self {
        Self::Unread
    }
}

/// The last time going through a worktree came to nothing.
struct Tried {
    ended: Instant,
    is_left: bool,
}

/// The worktrees gone through in vain lately, by folder.
#[derive(Default)]
pub(super) struct InVain {
    tried: Mutex<HashMap<PathBuf, Tried>>,
}

impl InVain {
    /// Whether `worktree` is left to git at `now`.
    fn is_left(&self, worktree: &Path, now: Instant) -> bool {
        self.locked()
            .get(worktree)
            .is_some_and(|tried| tried.is_left && now.duration_since(tried.ended) < LEFT_FOR)
    }

    /// What came of going through `worktree` from `began` until `ended`.
    fn note(&self, worktree: &Path, began: Instant, ended: Instant, unseen: Option<Unseen>) {
        let mut tried = self.locked();
        tried.retain(|_, last| ended.duration_since(last.ended) < LEFT_FOR);
        let is_left = match unseen {
            None | Some(Unseen::Unread) => {
                tried.remove(worktree);
                return;
            }
            // Twice in a row, several at once being one.
            Some(Unseen::Slow) => tried
                .get(worktree)
                .is_some_and(|last| last.is_left || last.ended <= began),
            Some(Unseen::ForGit) => true,
        };
        tried.insert(worktree.to_owned(), Tried { ended, is_left });
    }

    fn locked(&self) -> MutexGuard<'_, HashMap<PathBuf, Tried>> {
        self.tried.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Site<'_> {
    /// What `worktree` holds; none when that is not known, and git has to look.
    pub(super) async fn held(&self, worktree: &Path) -> Option<Held> {
        let began = Instant::now();
        let in_vain = &self.repos.in_vain;
        if in_vain.is_left(worktree, began) {
            return None;
        }
        let (repository, folder) = (self.repository.clone(), worktree.to_owned());
        let found = tokio::task::spawn_blocking(move || held_now(&repository, &folder))
            .await
            .unwrap_or(Err(Unseen::Unread));
        in_vain.note(worktree, began, Instant::now(), found.err());
        found.ok()
    }
}

/// Whether the settings of `worktree` stayed in the files they were `held` in: what others said
/// for a while in between does not show in what it holds.
pub(super) async fn has_kept_settings(repository: &Path, worktree: &Path, held: Held) -> bool {
    let (repository, worktree) = (repository.to_owned(), worktree.to_owned());
    tokio::task::spawn_blocking(move || {
        admin_on_disk(&repository, &worktree)
            .is_some_and(|admin| settings_in(&repository, &admin) == held.settings)
    })
    .await
    .unwrap_or(false)
}

fn settings_files(repository: &Path, admin: &Path) -> [PathBuf; 4] {
    let git = repository.join(".git");
    [
        git.join("config"),
        git.join("info").join("exclude"),
        git.join("info").join("attributes"),
        admin.join("config.worktree"),
    ]
}

/// The files the settings are in, a missing one by its folder.
fn settings_in(repository: &Path, admin: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    for file in settings_files(repository, admin) {
        let about = std::fs::symlink_metadata(&file)
            .ok()
            .or_else(|| std::fs::symlink_metadata(file.parent()?).ok());
        if let Some(about) = about {
            stamp(&about, &mut hasher);
        }
    }
    hasher.finish()
}

fn held_now(repository: &Path, worktree: &Path) -> Result<Held, Unseen> {
    if !is_plain(worktree) {
        return Err(Unseen::Unread);
    }
    let mut look = Look {
        hasher: DefaultHasher::new(),
        changed: SystemTime::UNIX_EPOCH,
        left: MAX_ENTRIES,
        until: Instant::now() + LIMIT,
    };
    let admin = admin_on_disk(repository, worktree).ok_or(Unseen::Unread)?;
    for file in ["HEAD", "index"] {
        look.stamp(&std::fs::symlink_metadata(admin.join(file))?);
    }
    let settings = settings_in(repository, &admin);
    for file in settings_files(repository, &admin) {
        look.settings(&file).ok_or(Unseen::Unread)?;
    }
    look.stamp(&std::fs::symlink_metadata(worktree)?);
    look.walk(worktree, 0)?;
    Ok(Held {
        mark: look.hasher.finish(),
        changed: look.changed,
        settings,
    })
}

struct Look {
    hasher: DefaultHasher,
    changed: SystemTime,
    left: usize,
    until: Instant,
}

impl Look {
    /// Every name in `folder` and in the folders in it, never through a link.
    fn walk(&mut self, folder: &Path, depth: usize) -> Result<(), Unseen> {
        if depth > MAX_DEPTH {
            return Err(Unseen::ForGit);
        }
        if Instant::now() > self.until {
            return Err(Unseen::Slow);
        }
        let mut names = std::fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<Vec<OsString>, _>>()?;
        names.sort();
        names.len().hash(&mut self.hasher);
        for name in names {
            self.left = self.left.checked_sub(1).ok_or(Unseen::ForGit)?;
            if depth > 0 && name == ".git" {
                return Err(Unseen::ForGit);
            }
            let path = folder.join(&name);
            let about = std::fs::symlink_metadata(&path)?;
            name.hash(&mut self.hasher);
            self.stamp(&about);
            if is_plain_folder(&about) {
                self.walk(&path, depth + 1)?;
            }
        }
        Ok(())
    }

    /// A file of settings by what it says: git writes `config` anew, the same, with each branch
    /// it deletes.
    fn settings(&mut self, file: &Path) -> Option<()> {
        // Read before its time is: what changes in between is then too new to count for later.
        let text = plain::read(file);
        let (text, about) = match std::fs::symlink_metadata(file) {
            Ok(about) => (
                Some(text.filter(|text| (text.len() as u64) < plain::MAX_READ)?),
                Some(about),
            ),
            // Its folder says when it went.
            Err(error) if error.kind() == ErrorKind::NotFound => {
                (None, std::fs::symlink_metadata(file.parent()?).ok())
            }
            Err(_) => return None,
        };
        text.hash(&mut self.hasher);
        let changed = about.as_ref().map(changed_at);
        self.changed = self.changed.max(changed.unwrap_or(self.changed));
        Some(())
    }

    fn stamp(&mut self, about: &Metadata) {
        stamp(about, &mut self.hasher);
        self.changed = self.changed.max(changed_at(about));
    }
}

fn stamp(about: &Metadata, hasher: &mut DefaultHasher) {
    (about.len(), about.modified().ok(), changed_at(about)).hash(hasher);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (about.dev(), about.ino(), about.mode()).hash(hasher);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        (about.file_attributes(), about.creation_time()).hash(hasher);
    }
}

fn changed_at(about: &Metadata) -> SystemTime {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let seconds = u64::try_from(about.ctime()).unwrap_or(0);
        let nanos = u32::try_from(about.ctime_nsec()).unwrap_or(0);
        SystemTime::UNIX_EPOCH + Duration::new(seconds, nanos)
    }
    #[cfg(windows)]
    {
        // Whichever is later: a copy keeps the times of what it is a copy of.
        let latest = about.modified().ok().max(about.created().ok());
        latest.unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

fn is_plain_folder(about: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if about.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    about.is_dir() && !about.file_type().is_symlink()
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    const NAME: &str = "cm-a-t0001";
    /// Two changes this far apart have different times on every file system.
    const TICK: Duration = Duration::from_millis(20);

    /// A repository with a worktree made by git, whose `.git` names its folder in
    /// `.git/worktrees`.
    fn worktree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        let worktree = repository.join(".claude/worktrees").join(NAME);
        let admin = repository.join(".git/worktrees").join(NAME);
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(repository.join(".git/info")).unwrap();
        std::fs::write(admin.join("HEAD"), "0123456789ab\n").unwrap();
        std::fs::write(admin.join("index"), "index").unwrap();
        std::fs::create_dir_all(worktree.join("src")).unwrap();
        let link = format!("gitdir: ../../../.git/worktrees/{NAME}\n");
        std::fs::write(worktree.join(".git"), link).unwrap();
        std::fs::write(worktree.join("src/a.rs"), "a\n").unwrap();
        (dir, repository, worktree)
    }

    #[test]
    fn any_change_in_a_worktree_its_index_or_settings_changes_what_it_holds() {
        let (_dir, repository, worktree) = worktree();
        let start = held_now(&repository, &worktree).unwrap();
        assert_eq!(
            held_now(&repository, &worktree),
            Ok(start),
            "nothing changed"
        );

        let write = |path: PathBuf, text: &str| std::fs::write(path, text).unwrap();
        let git = repository.join(".git");
        let changes: [(&str, &dyn Fn()); 10] = [
            ("a file", &|| write(worktree.join("src/a.rs"), "b\n")),
            ("its times set back", &|| {
                let file = std::fs::File::options()
                    .append(true)
                    .open(worktree.join("src/a.rs"))
                    .unwrap();
                file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
            }),
            ("a new file", &|| write(worktree.join("src/new.rs"), "")),
            ("a new folder", &|| {
                std::fs::create_dir(worktree.join("empty")).unwrap();
            }),
            ("a file gone", &|| {
                std::fs::remove_file(worktree.join("src/new.rs")).unwrap();
            }),
            ("the index", &|| {
                write(git.join("worktrees").join(NAME).join("index"), "staged");
            }),
            ("the repository's settings", &|| {
                write(git.join("config"), "[core]\n");
            }),
            ("what it leaves out", &|| {
                write(git.join("info/exclude"), "/out\n");
            }),
            ("its attributes", &|| {
                write(git.join("info/attributes"), "* text\n");
            }),
            ("what it leaves out, gone", &|| {
                std::fs::remove_file(git.join("info/exclude")).unwrap();
            }),
        ];
        let mut last = start;
        for (what, change) in changes {
            std::thread::sleep(TICK);
            change();
            let now = held_now(&repository, &worktree).unwrap();
            assert_ne!(now.mark, last.mark, "{what}");
            assert!(now.changed > last.changed, "{what}");
            last = now;
        }
    }

    #[test]
    fn the_settings_written_anew_the_same_change_nothing() {
        let (_dir, repository, worktree) = worktree();
        let (config, anew) = (repository.join(".git/config"), repository.join(".git/new"));
        std::fs::write(&config, "[core]\n").unwrap();
        let start = held_now(&repository, &worktree).unwrap();
        std::thread::sleep(TICK);
        std::fs::write(&anew, "[core]\n").unwrap();
        std::fs::rename(&anew, &config).unwrap();
        let now = held_now(&repository, &worktree).unwrap();
        assert_eq!(now.mark, start.mark);
        assert!(
            now.changed > start.changed,
            "a sandbox may still see what was there between"
        );

        std::os::unix::fs::symlink(&config, repository.join(".git/info/exclude")).unwrap();
        let now = held_now(&repository, &worktree);
        assert_eq!(now, Err(Unseen::Unread), "a link is git's");
    }

    #[test]
    fn a_link_is_named_and_never_followed() {
        let (dir, repository, worktree) = worktree();
        let elsewhere = dir.path().canonicalize().unwrap().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, worktree.join("link")).unwrap();
        let start = held_now(&repository, &worktree).unwrap();
        std::fs::write(elsewhere.join("theirs.txt"), "x").unwrap();
        assert_eq!(held_now(&repository, &worktree), Ok(start));

        let moved = repository.join("moved");
        std::fs::rename(&worktree, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &worktree).unwrap();
        let now = held_now(&repository, &worktree);
        assert_eq!(now, Err(Unseen::Unread), "nor in its place");
        std::fs::remove_file(&worktree).unwrap();
        std::fs::rename(&moved, &worktree).unwrap();
        assert!(held_now(&repository, &worktree).is_ok());

        std::fs::remove_file(worktree.join(".git")).unwrap();
        let now = held_now(&repository, &worktree);
        assert_eq!(now, Err(Unseen::Unread), "no worktree of git's");
    }

    #[test]
    fn a_repository_in_it_is_left_to_git() {
        let (_dir, repository, worktree) = worktree();
        std::fs::create_dir_all(worktree.join("vendor/lib")).unwrap();
        assert!(held_now(&repository, &worktree).is_ok());
        std::fs::write(worktree.join("vendor/lib/.git"), "gitdir: x\n").unwrap();
        assert_eq!(held_now(&repository, &worktree), Err(Unseen::ForGit));
    }

    #[test]
    fn what_is_too_big_is_left_to_git_for_a_while_and_what_took_too_long_once_it_did_twice() {
        let in_vain = InVain::default();
        let (big, slow) = (Path::new("/r/big"), Path::new("/r/slow"));
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let note = |worktree: &Path, from: u64, unseen| {
            in_vain.note(worktree, at(from), at(from + 3), unseen);
        };
        note(big, 0, Some(Unseen::ForGit));
        assert!(in_vain.is_left(big, at(4)) && !in_vain.is_left(slow, at(4)));
        assert!(!in_vain.is_left(big, at(3) + LEFT_FOR), "tried again then");

        note(slow, 0, Some(Unseen::Slow));
        note(slow, 1, Some(Unseen::Slow));
        assert!(!in_vain.is_left(slow, at(5)), "both at once: once");
        note(slow, 5, Some(Unseen::Slow));
        note(slow, 6, Some(Unseen::Slow));
        assert!(in_vain.is_left(slow, at(10)));

        for since in [None, Some(Unseen::Unread)] {
            let other = Path::new("/r/other");
            note(other, 20, Some(Unseen::Slow));
            note(other, 30, since);
            note(other, 40, Some(Unseen::Slow));
            assert!(!in_vain.is_left(other, at(45)), "not in a row");
            note(other, 50, None);
        }
    }
}
