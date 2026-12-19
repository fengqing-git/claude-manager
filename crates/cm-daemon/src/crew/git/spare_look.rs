//! What a spare worktree holds, as this computer sees it, in one number: every name in it with
//! its kind, size and times, and git's index and HEAD for it. The same number as when git last
//! looked through it means nothing in it changed since, so git does not look again
//! (`spare.rs`). A program can set a file's times back; git goes by the same times.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::Metadata;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::scan::admin_on_disk;

/// Past this many names, git looks.
const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 128;

/// What git last found in each spare, by folder: whether it was clean, and what it held then.
#[derive(Default)]
pub(super) struct Seen {
    found: Mutex<HashMap<PathBuf, (u64, bool)>>,
}

impl Seen {
    /// Whether `spare` was clean when git last looked, if it holds what it held then.
    pub(super) fn was_clean(&self, spare: &Path, holds: Option<u64>) -> Option<bool> {
        let holds = holds?;
        let &(held, is_clean) = self.locked().get(spare)?;
        (held == holds).then_some(is_clean)
    }

    /// What git found in `spare`, which held `holds` just before; nothing is kept without it.
    pub(super) fn found(&self, spare: &Path, holds: Option<u64>, is_clean: bool) {
        let mut found = self.locked();
        match holds {
            Some(holds) => found.insert(spare.to_owned(), (holds, is_clean)),
            None => found.remove(spare),
        };
    }

    /// Forgets those in `worktrees` that are not among `spares` any more.
    pub(super) fn keep_only(&self, worktrees: &Path, spares: &[PathBuf]) {
        self.locked()
            .retain(|spare, _| !spare.starts_with(worktrees) || spares.contains(spare));
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (u64, bool)>> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What `spare` in `repository` holds; none when it cannot all be read, or is too big.
pub(super) async fn holds(repository: &Path, spare: &Path) -> Option<u64> {
    let (repository, spare) = (repository.to_owned(), spare.to_owned());
    tokio::task::spawn_blocking(move || holds_now(&repository, &spare))
        .await
        .ok()
        .flatten()
}

fn holds_now(repository: &Path, spare: &Path) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    let admin = admin_on_disk(repository, spare)?;
    for file in ["HEAD", "index"] {
        let about = std::fs::symlink_metadata(admin.join(file)).ok()?;
        stamp(&about, &mut hasher);
    }
    let mut left = MAX_ENTRIES;
    walk(spare, 0, &mut left, &mut hasher)?;
    Some(hasher.finish())
}

/// Every name in `folder` and in the folders in it, never through a link.
fn walk(folder: &Path, depth: usize, left: &mut usize, hasher: &mut DefaultHasher) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut names = std::fs::read_dir(folder)
        .ok()?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<Vec<OsString>, _>>()
        .ok()?;
    names.sort();
    names.len().hash(hasher);
    for name in names {
        *left = left.checked_sub(1)?;
        let path = folder.join(&name);
        let about = std::fs::symlink_metadata(&path).ok()?;
        name.hash(hasher);
        stamp(&about, hasher);
        if is_plain_folder(&about) {
            walk(&path, depth + 1, left, hasher)?;
        }
    }
    Some(())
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

fn stamp(about: &Metadata, hasher: &mut DefaultHasher) {
    about.len().hash(hasher);
    about.modified().ok().hash(hasher);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let changed = (about.ctime(), about.ctime_nsec());
        (about.dev(), about.ino(), about.mode(), changed).hash(hasher);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        (about.file_attributes(), about.creation_time()).hash(hasher);
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    /// A repository with a spare made by git, whose `.git` names its folder in `.git/worktrees`.
    fn spare() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        let spare = repository.join(".claude/worktrees/cm-spare-0123456789ab-a1b2");
        let admin = repository.join(".git/worktrees/cm-spare-0123456789ab-a1b2");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("HEAD"), "0123456789ab\n").unwrap();
        std::fs::write(admin.join("index"), "index").unwrap();
        std::fs::create_dir_all(spare.join("src")).unwrap();
        let link = "gitdir: ../../../.git/worktrees/cm-spare-0123456789ab-a1b2\n";
        std::fs::write(spare.join(".git"), link).unwrap();
        std::fs::write(spare.join("src/a.rs"), "a\n").unwrap();
        (dir, repository, spare)
    }

    #[test]
    fn any_change_in_a_spare_or_its_index_changes_what_it_holds() {
        let (_dir, repository, spare) = spare();
        let start = holds_now(&repository, &spare).unwrap();
        assert_eq!(
            holds_now(&repository, &spare),
            Some(start),
            "nothing changed"
        );

        let changes: [&dyn Fn(); 5] = [
            &|| std::fs::write(spare.join("src/a.rs"), "b\n").unwrap(),
            &|| std::fs::write(spare.join("src/new.rs"), "").unwrap(),
            &|| std::fs::create_dir(spare.join("empty")).unwrap(),
            &|| std::fs::remove_file(spare.join("src/new.rs")).unwrap(),
            &|| {
                let index = repository.join(".git/worktrees/cm-spare-0123456789ab-a1b2/index");
                std::fs::write(index, "staged").unwrap();
            },
        ];
        let mut last = start;
        for change in changes {
            change();
            let now = holds_now(&repository, &spare).unwrap();
            assert_ne!(now, last);
            last = now;
        }
    }

    #[test]
    fn a_link_is_named_and_never_followed() {
        let (dir, repository, spare) = spare();
        let elsewhere = dir.path().canonicalize().unwrap().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, spare.join("link")).unwrap();
        let start = holds_now(&repository, &spare).unwrap();
        std::fs::write(elsewhere.join("theirs.txt"), "x").unwrap();
        assert_eq!(holds_now(&repository, &spare), Some(start));

        std::fs::remove_file(spare.join(".git")).unwrap();
        assert_eq!(holds_now(&repository, &spare), None, "no worktree of git's");
    }

    #[test]
    fn what_git_found_holds_only_while_the_spare_holds_the_same() {
        let seen = Seen::default();
        let spare = Path::new("/r/.claude/worktrees/cm-spare-0123456789ab-a1b2");
        assert_eq!(seen.was_clean(spare, Some(1)), None, "git never looked");
        seen.found(spare, Some(1), true);
        assert_eq!(seen.was_clean(spare, Some(1)), Some(true));
        assert_eq!(seen.was_clean(spare, Some(2)), None);
        assert_eq!(seen.was_clean(spare, None), None);
        seen.found(spare, Some(2), false);
        assert_eq!(seen.was_clean(spare, Some(2)), Some(false));
        seen.found(spare, None, true);
        assert_eq!(
            seen.was_clean(spare, Some(2)),
            None,
            "not kept without what it held"
        );
        seen.found(spare, Some(3), true);
        seen.keep_only(Path::new("/r/.claude/worktrees"), &[]);
        assert_eq!(seen.was_clean(spare, Some(3)), None, "taken or removed");
    }
}
