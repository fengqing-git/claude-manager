//! Deleting on this computer, with real folders: nothing followed, nothing outside touched,
//! the mark last, what cannot go yet left for the next time; and the whole of it as a clean-up
//! asks for it, with Linux only marking.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::remove::{self, Entry, Outcome};
use super::*;
use crate::team::integration::tests::local::LocalLinux;

const GONE: &str = ".cm-task-gone.cm-lucky-t0001.0a1b2c";
const ASIDE: &str = ".cm-task-aside.cm-lucky-t0001.0d0e0f";
const MARK: &str = ".cm-task-gone.0d0e0f";

fn mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A repository's worktrees' folder, and a folder of someone's beside the repository.
fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let worktrees = root.join("repo/.claude/worktrees");
    std::fs::create_dir_all(&worktrees).unwrap();
    let theirs = root.join("theirs");
    write(&theirs.join("keep.txt"), "theirs\n");
    (dir, worktrees, theirs)
}

/// Deep folders, hidden files, and links out of it to a folder and to a file.
fn fill(folder: &Path, theirs: &Path) {
    write(&folder.join("src/deep/er/a.rs"), "a\n");
    write(&folder.join(".hidden"), "h\n");
    write(&folder.join("..dots"), "d\n");
    let read_only = folder.join("src/read-only.txt");
    write(&read_only, "r\n");
    mode(&read_only, 0o444);
    symlink(theirs, folder.join("folder-link")).unwrap();
    symlink(theirs.join("keep.txt"), folder.join("src/file-link")).unwrap();
}

/// A disk is mounted in a folder that holds this file.
const MOUNTED: &str = ".another-disk";
/// One is mounted there right after the folder was looked at.
const SOON: &str = ".another-disk-soon";

/// The real folders, but for the disk they are on: mounting one takes an administrator.
struct WithDisks {
    folder: Folder,
    path: PathBuf,
    is_mounted: bool,
}

impl remove::Folder for WithDisks {
    type Other = <Folder as remove::Folder>::Other;
    type Disk = bool;

    fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            folder: Folder::open(path)?,
            path: path.to_owned(),
            is_mounted: false,
        })
    }

    fn disk(&self) -> bool {
        self.is_mounted
    }

    fn names(&self) -> io::Result<Vec<OsString>> {
        self.folder.names()
    }

    fn entry(&self, name: &OsStr) -> io::Result<Entry<Self>> {
        let folder = match self.folder.entry(name)? {
            Entry::Missing => return Ok(Entry::Missing),
            Entry::Other(other) => return Ok(Entry::Other(other)),
            Entry::Folder(folder) => folder,
        };
        let path = self.path.join(name);
        let mounted = path.join(MOUNTED);
        let is_mounted = self.is_mounted || mounted.exists();
        let _ = std::fs::rename(path.join(SOON), mounted);
        Ok(Entry::Folder(Self {
            folder,
            path,
            is_mounted,
        }))
    }

    fn remove(&self, name: &OsStr, entry: Entry<Self>) -> io::Result<()> {
        let entry = match entry {
            Entry::Missing => Entry::Missing,
            Entry::Other(other) => Entry::Other(other),
            Entry::Folder(folder) => Entry::Folder(folder.folder),
        };
        self.folder.remove(name, entry)
    }
}

/// Everything below `folder`.
fn all(folder: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            found.extend(all(&entry.path()));
        }
        found.insert(entry.path());
    }
    found
}

/// [`all`] of it but what is in `closed`, which cannot be listed.
fn all_but(folder: &Path, closed: &Path) -> BTreeSet<PathBuf> {
    mode(closed, 0o700);
    let found = all(folder);
    mode(closed, 0o000);
    found
}

#[track_caller]
fn assert_other_disk(outcome: &Outcome) {
    let Outcome::Refused(error) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(error.kind(), io::ErrorKind::CrossesDevices);
}

fn clear(worktrees: &Path, name: &str) -> Outcome {
    let target = Target::named(name).unwrap();
    remove::clear::<Folder>(worktrees, &target, &[Duration::ZERO; 2], &|| false)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn only_what_a_clean_up_set_aside_is_ever_deleted_here() {
    let gone = Target::named(GONE).unwrap();
    assert_eq!(gone.mark, None, "its name says it is being deleted");
    let aside = Target::named(ASIDE).unwrap();
    assert_eq!(aside.mark.as_deref(), Some(MARK));
    for other in [
        ".cm-task-kept.cm-lucky-t0001.0a1b2c",
        ".cm-removing-0a1b2c",
        ".cm-task-gone.other-t0001.0a1b2c",
        ".cm-task-gone.cm-lucky-t0001",
        ".cm-task-gone.cm-a/b.0a1b",
        ".cm-task-gone.cm-a.0a1b/..",
        "cm-lucky-t0001",
        "..",
        "",
    ] {
        assert_eq!(Target::named(other), None, "{other}");
    }
}

#[test]
fn a_folder_is_deleted_whole_and_no_link_in_it_is_followed() {
    let (_dir, worktrees, theirs) = folders();
    let folder = worktrees.join(GONE);
    fill(&folder, &theirs);
    assert!(matches!(clear(&worktrees, GONE), Outcome::Gone));
    assert!(!folder.exists());
    assert_eq!(names(&theirs), ["keep.txt"]);
    assert!(
        matches!(clear(&worktrees, GONE), Outcome::Gone),
        "gone already"
    );
}

#[test]
fn a_link_in_its_place_or_on_the_way_is_refused_and_nothing_is_deleted() {
    let (dir, worktrees, theirs) = folders();
    // The folder itself.
    symlink(&theirs, worktrees.join(GONE)).unwrap();
    let target = Target::named(GONE).unwrap();
    assert!(remove::probe::<Folder>(&worktrees, &target).is_err());
    assert!(matches!(clear(&worktrees, GONE), Outcome::Refused(_)));
    assert!(worktrees.join(GONE).is_symlink());
    assert_eq!(names(&theirs), ["keep.txt"]);

    // The worktrees' folder, or one it is in, out of the repository.
    let elsewhere = dir.path().canonicalize().unwrap().join("elsewhere");
    let away = elsewhere.join(GONE);
    write(&away.join("keep.txt"), "theirs\n");
    std::fs::remove_dir_all(&worktrees).unwrap();
    symlink(&elsewhere, &worktrees).unwrap();
    assert!(remove::probe::<Folder>(&worktrees, &target).is_err());
    assert!(matches!(clear(&worktrees, GONE), Outcome::Refused(_)));
    let claude = worktrees.parent().unwrap().to_owned();
    std::fs::remove_file(&worktrees).unwrap();
    std::fs::rename(&claude, claude.with_file_name("claude-away")).unwrap();
    std::fs::create_dir_all(elsewhere.join("worktrees")).unwrap();
    std::fs::rename(&away, elsewhere.join("worktrees").join(GONE)).unwrap();
    symlink(&elsewhere, &claude).unwrap();
    assert!(matches!(clear(&worktrees, GONE), Outcome::Refused(_)));
    assert!(
        elsewhere
            .join("worktrees")
            .join(GONE)
            .join("keep.txt")
            .exists()
    );
}

#[test]
fn files_set_aside_that_are_not_marked_are_never_deleted() {
    let (_dir, worktrees, theirs) = folders();
    let aside = worktrees.join(ASIDE);
    fill(&aside, &theirs);
    let target = Target::named(ASIDE).unwrap();
    assert!(remove::probe::<Folder>(&worktrees, &target).is_err());
    assert!(matches!(clear(&worktrees, ASIDE), Outcome::Refused(_)));
    assert!(aside.join("src/deep/er/a.rs").exists());
}

#[test]
fn nothing_goes_while_another_disk_is_mounted_in_it() {
    let (_dir, worktrees, theirs) = folders();
    for (name, mounted) in [(GONE, "mounted"), (ASIDE, "src/deep/er/mounted")] {
        let folder = worktrees.join(name);
        fill(&folder, &theirs);
        write(&folder.join(MARK), "");
        let mounted = folder.join(mounted);
        write(&mounted.join("photos/one.jpg"), "theirs\n");
        write(&mounted.join(MOUNTED), "");
        // Nobody may open this one, and nothing in it goes.
        let closed = folder.join("closed");
        std::fs::create_dir(&closed).unwrap();
        mode(&closed, 0o000);
        let before = all_but(&folder, &closed);
        let target = Target::named(name).unwrap();
        let clear =
            || remove::clear::<WithDisks>(&worktrees, &target, &[Duration::ZERO; 2], &|| false);
        assert_other_disk(&clear());
        assert_other_disk(&clear());
        assert_eq!(all_but(&folder, &closed), before);
        let for_linux = remove::probe_for_linux::<WithDisks>(&worktrees, &target);
        assert_eq!(for_linux.unwrap_err().kind(), io::ErrorKind::CrossesDevices);

        // Once it is taken off, the rest goes at the next clean-up.
        std::fs::remove_dir_all(&mounted).unwrap();
        mode(&closed, 0o700);
        remove::probe_for_linux::<WithDisks>(&worktrees, &target).unwrap();
        assert!(matches!(clear(), Outcome::Gone));
        assert!(!folder.exists());
    }
    assert_eq!(names(&theirs), ["keep.txt"]);
}

/// The folder itself is one, or the worktrees' folder is a link that only Linux goes through.
#[test]
fn neither_this_computer_nor_linux_deletes_what_is_on_another_disk() {
    let (dir, worktrees, _) = folders();
    let folder = worktrees.join(GONE);
    write(&folder.join("photos/one.jpg"), "theirs\n");
    write(&folder.join(MOUNTED), "");
    let target = Target::named(GONE).unwrap();
    let link = dir.path().canonicalize().unwrap().join("link");
    symlink(&worktrees, &link).unwrap();
    for place in [&worktrees, &link] {
        remove::probe::<WithDisks>(place, &target).unwrap_err();
        let for_linux = remove::probe_for_linux::<WithDisks>(place, &target);
        assert_eq!(for_linux.unwrap_err().kind(), io::ErrorKind::CrossesDevices);
    }
    let cleared = remove::clear::<WithDisks>(&worktrees, &target, &[], &|| false);
    assert_other_disk(&cleared);
    assert!(folder.join("photos/one.jpg").exists());

    std::fs::remove_file(folder.join(MOUNTED)).unwrap();
    remove::probe_for_linux::<WithDisks>(&link, &target).unwrap();
}

#[test]
fn a_disk_mounted_while_the_rest_goes_loses_nothing() {
    let (_dir, worktrees, theirs) = folders();
    let folder = worktrees.join(GONE);
    fill(&folder, &theirs);
    let mounted = folder.join("src/mounted");
    write(&mounted.join("photos/one.jpg"), "theirs\n");
    write(&mounted.join(SOON), "");
    let target = Target::named(GONE).unwrap();
    let left = remove::clear::<WithDisks>(&worktrees, &target, &[Duration::ZERO; 2], &|| false);
    assert!(matches!(left, Outcome::Left(1)), "{left:?}");
    assert_eq!(names(&mounted), [MOUNTED, "photos"]);
    assert!(mounted.join("photos/one.jpg").exists());
}

/// A folder that cannot be gone into stands for what a program on Windows holds open.
#[test]
fn what_cannot_be_deleted_yet_stays_with_the_mark_for_the_next_time() {
    let (_dir, worktrees, theirs) = folders();
    let aside = worktrees.join(ASIDE);
    fill(&aside, &theirs);
    write(&aside.join(MARK), "");
    write(&aside.join("held/open.txt"), "o\n");
    mode(&aside.join("held"), 0o500);
    let target = Target::named(ASIDE).unwrap();
    remove::probe::<Folder>(&worktrees, &target).unwrap();

    let tries = std::cell::Cell::new(0);
    let left = remove::clear::<Folder>(&worktrees, &target, &[Duration::ZERO; 2], &|| {
        tries.set(tries.get() + 1);
        false
    });
    assert!(matches!(left, Outcome::Left(1)), "{left:?}");
    assert_eq!(
        names(&aside),
        [MARK, "held"],
        "the mark stays until the last"
    );
    assert!(aside.join("held/open.txt").exists());
    assert!(tries.get() > 3, "tried again after each pause");

    mode(&aside.join("held"), 0o700);
    assert!(matches!(clear(&worktrees, ASIDE), Outcome::Gone));
    assert!(!aside.exists());
    assert_eq!(names(&theirs), ["keep.txt"]);
}

#[test]
fn a_closing_daemon_stops_deleting_and_leaves_the_rest() {
    let (_dir, worktrees, theirs) = folders();
    let folder = worktrees.join(GONE);
    fill(&folder, &theirs);
    let target = Target::named(GONE).unwrap();
    let left = remove::clear::<Folder>(&worktrees, &target, &[Duration::ZERO], &|| true);
    assert!(matches!(left, Outcome::Left(_)), "{left:?}");
    assert!(folder.join("src/deep/er/a.rs").exists());
}

fn git(cwd: &Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    command
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    for (name, value) in crate::team::naming::git_identity("Test", "test") {
        command.env(name, value);
    }
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

async fn until_gone(path: &Path) {
    for _ in 0..500 {
        if !path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{path:?} is still there");
}

/// What Linux ran: the scripts by their tag line, `mark` when it only marked.
fn scripts(linux: &LocalLinux) -> Vec<String> {
    linux
        .argvs()
        .iter()
        .filter(|argv| argv.first().is_some_and(|program| program == "sh"))
        .map(|argv| {
            let tag = argv[2].lines().next().unwrap_or_default();
            match argv.get(5).filter(|how| *how == "mark") {
                Some(how) => format!("{tag} {how}"),
                None => tag.to_owned(),
            }
        })
        .collect()
}

#[tokio::test]
async fn a_worktree_set_aside_is_marked_in_linux_and_deleted_here() {
    let fixture = crate::team::tests::fixture().await;
    let repository = fixture.root.join("repo");
    std::fs::create_dir(&repository).unwrap();
    git(&repository, &["init", "-q", "-b", "main"]);
    std::fs::write(repository.join("a"), "a").unwrap();
    git(&repository, &["add", "a"]);
    git(&repository, &["commit", "-qm", "First"]);
    let worktree = repository.join(WORKTREES).join("cm-work-t0001");
    let place = worktree.to_str().unwrap();
    git(&repository, &["worktree", "add", "-q", place]);
    let theirs = fixture.root.join("theirs");
    fill(&worktree, &theirs);
    write(&theirs.join("keep.txt"), "theirs\n");
    let linux = LocalLinux::new();
    let git_here = Git {
        linux: &*linux,
        account: cm_model::InstanceId::generate(),
        origin: "test".into(),
    };
    let aside = crate::team::leftovers::Aside::new(&worktree).unwrap();
    let aside_place = aside.path.to_str().unwrap();
    assert!(git_here.set_aside(&repository, place, aside_place).await);
    git(&repository, &["worktree", "remove", "--force", place]);

    fixture
        .team
        .clear_away(&git_here, &repository, &aside.path)
        .await;
    let name = aside.path.file_name().unwrap().to_str().unwrap();
    let gone = aside
        .path
        .with_file_name(name.replacen(ASIDE_PREFIX, GONE_PREFIX, 1));
    until_gone(&gone).await;
    assert!(!aside.path.exists());
    assert_eq!(names(&theirs), ["keep.txt"]);
    assert_eq!(
        scripts(&linux),
        ["# cm-aside set", "# cm-aside clear mark"],
        "Linux only marks it"
    );

    // One left renamed is deleted here without Linux.
    let left = repository.join(WORKTREES).join(GONE);
    fill(&left, &theirs);
    fixture.team.put_asides_back(&git_here, &repository).await;
    until_gone(&left).await;
    assert_eq!(scripts(&linux).len(), 2);
    assert_eq!(names(&theirs), ["keep.txt"]);
}

/// Through a link this computer refuses to follow, Linux deletes it as before.
#[tokio::test]
async fn what_this_computer_cannot_reach_is_deleted_in_linux() {
    let fixture = crate::team::tests::fixture().await;
    let repository = fixture.root.join("repo");
    let real = fixture.root.join("real-worktrees");
    std::fs::create_dir_all(repository.join(".claude")).unwrap();
    std::fs::create_dir_all(&real).unwrap();
    symlink(&real, repository.join(WORKTREES)).unwrap();
    let left = real.join(GONE);
    write(&left.join("a.txt"), "a\n");
    let linux = LocalLinux::new();
    let git_here = Git {
        linux: &*linux,
        account: cm_model::InstanceId::generate(),
        origin: "test".into(),
    };

    let through = repository.join(WORKTREES).join(GONE);
    fixture
        .team
        .clear_away(&git_here, &repository, &through)
        .await;
    until_gone(&left).await;
    assert_eq!(scripts(&linux), ["# cm-aside clear"]);
}
