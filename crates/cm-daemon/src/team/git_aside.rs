//! Moving a worktree's files aside so that `team.clean` removes it quickly, and putting them
//! back, for `leftovers.rs` and `clean.rs`. Through the shared folder a rename is one request
//! where deleting takes one per file. Every script takes its paths as arguments, never as
//! script text, and starts with a tag line the test Linux knows it by.

use std::path::Path;

use super::Git;

/// Why files set aside are not back in their worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotBack {
    /// Some could not go back (their names were taken, the worktree was gone): the folder that
    /// held them is now `kept`, which nothing ever deletes.
    Kept,
    /// Nothing ran (Linux stopped, the command failed): they are still set aside, and go back
    /// the next time Linux is asked.
    Unran(String),
}

impl Git<'_> {
    /// Moves what `worktree` holds, but its `.git`, into `aside` (a new folder beside it); both
    /// as Linux sees them. Whether anything moved; what would not move stays where it was.
    pub(crate) async fn set_aside(&self, repository: &Path, worktree: &str, aside: &str) -> bool {
        let argv = ["sh", "-c", SET_ASIDE, "sh", worktree, aside];
        self.exec(repository, &argv)
            .await
            .is_ok_and(|ran| ran.code == Some(0))
    }

    /// What `worktree` holds besides its `.git`, at most 20 names: after its files were set
    /// aside, what would not move or was written since.
    pub(crate) async fn left_in(
        &self,
        repository: &Path,
        worktree: &str,
    ) -> Result<Vec<String>, String> {
        let argv = ["sh", "-c", LEFT_IN, "sh", worktree];
        let ran = self.exec(repository, &argv).await?;
        if ran.code != Some(0) {
            return Err(super::failed("looking in the worktree", &ran));
        }
        Ok(ran
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| super::super::stream::clean(line, 200))
            .collect())
    }

    /// Returns what [`Git::set_aside`] moved into `aside`. Never over a name the worktree has
    /// again: what cannot go back stays, and its folder becomes `kept`.
    pub(crate) async fn put_back(
        &self,
        repository: &Path,
        aside: &str,
        worktree: &str,
        kept: &str,
    ) -> Result<(), NotBack> {
        let argv = ["sh", "-c", PUT_BACK, "sh", aside, worktree, kept];
        match self.exec(repository, &argv).await {
            Ok(ran) if ran.code == Some(0) => Ok(()),
            Ok(ran) if ran.code == Some(1) => Err(NotBack::Kept),
            Ok(ran) => Err(NotBack::Unran(super::failed("putting files back", &ran))),
            Err(problem) => Err(NotBack::Unran(problem)),
        }
    }

    /// Deletes `aside` in a process of its own that outlives this command.
    pub(crate) async fn clear_away(&self, repository: &Path, aside: &str) {
        let argv = ["sh", "-c", CLEAR_AWAY, "sh", aside];
        if self.exec(repository, &argv).await.is_err() {
            tracing::warn!("a removed worktree's files were left to delete later");
        }
    }

    /// Whether every file git has in `worktree` (as Linux sees it) is missing there, and there
    /// are some.
    pub(crate) async fn is_emptied(
        &self,
        repository: &Path,
        worktree: &str,
    ) -> Result<bool, String> {
        let argv = ["sh", "-c", EMPTIED, "sh", worktree];
        let ran = self
            .exec_within(repository, &argv, super::super::worktrees::WORKTREE_LIMIT)
            .await
            .map_err(super::Unran::into_text)?;
        match ran.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(super::failed("looking in the worktree", &ran)),
        }
    }

    /// The worktrees git lists for `repository`, as Linux sees them.
    pub(crate) async fn worktree_paths(&self, repository: &Path) -> Result<Vec<String>, String> {
        let listing = self.worktree_listing(repository).await?;
        Ok(listing
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(|path| path.trim_end_matches('/').to_owned())
            .collect())
    }
}

/// `$1` is the worktree, `$2` the new folder. Every name but `.git` moves, hidden ones too;
/// links move as they are. Exits 1 when nothing moved, and leaves no empty folder.
const SET_ASIDE: &str = r#"# cm-aside set
wt=$1 aside=$2
[ -d "$wt" ] && [ ! -L "$wt" ] || exit 1
mkdir -m 700 -- "$aside" || exit 1
moved=0
for f in "$wt"/* "$wt"/.[!.]* "$wt"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  [ "${f##*/}" = .git ] && continue
  mv -f -- "$f" "$aside/" && moved=1
done
[ "$moved" = 1 ] && exit 0
rmdir -- "$aside"
exit 1"#;

/// `$1` is the worktree.
const EMPTIED: &str = r#"# cm-aside emptied
cd -- "$1" || exit 2
all=$(git --no-optional-locks ls-files | wc -l) || exit 2
gone=$(git --no-optional-locks ls-files --deleted | wc -l) || exit 2
[ "$all" -gt 0 ] && [ "$gone" -ge "$all" ] && exit 0
exit 1"#;

/// `$1` is the worktree: the names in it but `.git`, at most 20.
const LEFT_IN: &str = r#"# cm-aside left
wt=$1 n=0
for f in "$wt"/* "$wt"/.[!.]* "$wt"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  [ "${f##*/}" = .git ] && continue
  printf '%s\n' "${f##*/}"
  n=$((n + 1))
  [ "$n" -ge 20 ] && break
done
exit 0"#;

/// `$1` is the folder set aside, `$2` the worktree, `$3` the name the folder takes when not
/// all of it goes back. A worktree moved whole goes back whole. Exits 0 when everything is back (or nothing was set aside), 1 when the
/// folder was kept, 2 when it could not even be kept.
const PUT_BACK: &str = r#"# cm-aside back
aside=$1 wt=$2 kept=$3
[ -d "$aside" ] && [ ! -L "$aside" ] || exit 0
if [ -f "$aside/.git" ] && [ ! -e "$wt" ] && [ ! -L "$wt" ]; then mv -- "$aside" "$wt" && exit 0; fi
stayed=0
for f in "$aside"/* "$aside"/.[!.]* "$aside"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  name=${f##*/}
  if [ -e "$wt/$name" ] || [ -L "$wt/$name" ]; then stayed=1; continue; fi
  mv -- "$f" "$wt/" || stayed=1
done
[ "$stayed" = 0 ] && rmdir -- "$aside" && exit 0
mv -- "$aside" "$kept" && exit 1
exit 2"#;

/// `$1` is the folder set aside. It takes another name first: a worktree made again at its place
/// meanwhile is not given what is left of it. `setsid` (Linux) keeps the deleting going once the
/// command's session ends; checked on a real Linux.
const CLEAR_AWAY: &str = r#"# cm-aside clear
aside=$1 name=${1##*/}
case "$name" in .cm-task-aside.*)
  gone="${aside%/*}/.cm-task-gone.${name#.cm-task-aside.}"
  [ ! -e "$gone" ] && [ ! -L "$gone" ] && mv -- "$aside" "$gone" && aside=$gone ;;
esac
if command -v setsid >/dev/null 2>&1; then
  setsid -f rm -rf -- "$aside" </dev/null >/dev/null 2>&1
else
  rm -rf -- "$aside" </dev/null >/dev/null 2>&1 &
fi"#;

/// The scripts with real `sh` and git, as Linux runs them (the commands they use are POSIX,
/// so the Mac's run alike): a worktree set aside keeps nothing but its `.git`, git removes it
/// and forgets it, and one put back has everything again, or keeps what could not go back.
#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};
    use std::time::Duration;

    use super::*;

    fn git(cwd: &Path, args: &[&str]) -> String {
        let output = cm_platform::std_child_output(
            Command::new("git")
                .args(args)
                .current_dir(cwd)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null"),
        )
        .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn script(script: &str, args: &[&str]) -> Output {
        cm_platform::std_child_output(Command::new("sh").args(["-c", script, "sh"]).args(args))
            .unwrap()
    }

    fn text(output: &Output) -> String {
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// A repository with a worktree of hidden files, a folder and a link in it.
    fn worktree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-q"]);
        std::fs::write(repo.join("src/a.rs"), "a\n").unwrap();
        std::fs::write(repo.join(".hidden"), "h\n").unwrap();
        std::fs::write(repo.join("..dots"), "d\n").unwrap();
        git(&repo, &["add", "."]);
        git(
            &repo,
            &[
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "user.name=t",
                "commit",
                "-qm",
                "start",
            ],
        );
        let worktree = repo.join(".claude/worktrees/cm-lucky-t0001");
        git(
            &repo,
            &[
                "-c",
                "checkout.workers=8",
                "worktree",
                "add",
                "-q",
                "-b",
                "cm/lucky/t0001",
                worktree.to_str().unwrap(),
            ],
        );
        std::os::unix::fs::symlink("/etc", worktree.join("link")).unwrap();
        (dir, repo, worktree)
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
    fn a_worktree_set_aside_is_removed_and_forgotten_by_git() {
        let (_dir, repo, worktree) = worktree();
        let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0001.0a1b2c");
        let (place, aside_text) = (worktree.to_str().unwrap(), aside.to_str().unwrap());
        assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
        assert_eq!(names(&worktree), [".git"]);
        assert_eq!(names(&aside), ["..dots", ".hidden", "link", "src"]);
        assert_eq!(
            text(&script(LEFT_IN, &[place])),
            "",
            "nothing but .git is left"
        );
        let tree = format!("--work-tree={aside_text}");
        assert_eq!(
            git(
                &worktree,
                &["--no-optional-locks", &tree, "status", "--porcelain"]
            ),
            "?? link\n",
            "git looks at the files where they are now"
        );
        git(&repo, &["worktree", "remove", "--force", place]);
        assert!(!worktree.exists());
        assert!(!git(&repo, &["worktree", "list", "--porcelain"]).contains("cm-lucky-t0001"));

        assert!(script(CLEAR_AWAY, &[aside_text]).status.success());
        for _ in 0..200 {
            if !aside.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!aside.exists(), "deleted by a process of its own");
        assert!(
            Path::new("/etc").exists(),
            "a link is deleted, not followed"
        );
    }

    #[test]
    fn what_is_written_in_the_worktree_after_it_was_set_aside_is_seen() {
        let (_dir, repo, worktree) = worktree();
        let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0001.0a1b2f");
        let place = worktree.to_str().unwrap();
        assert!(
            script(SET_ASIDE, &[place, aside.to_str().unwrap()])
                .status
                .success()
        );
        std::fs::write(worktree.join("late.txt"), "new\n").unwrap();
        std::fs::write(worktree.join(".late"), "new\n").unwrap();
        let mut left: Vec<String> = text(&script(LEFT_IN, &[place]))
            .lines()
            .map(str::to_owned)
            .collect();
        left.sort();
        assert_eq!(left, [".late", "late.txt"]);
    }

    #[test]
    fn a_worktree_with_nothing_but_git_is_not_set_aside() {
        let (_dir, repo, worktree) = worktree();
        let empty = repo.join(".claude/worktrees/cm-lucky-t0002");
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::write(empty.join(".git"), "gitdir: x\n").unwrap();
        let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0002.0a1b2d");
        let out = script(
            SET_ASIDE,
            &[empty.to_str().unwrap(), aside.to_str().unwrap()],
        );
        assert!(!out.status.success());
        assert!(!aside.exists(), "no empty folder is left");
        let link = repo.join(".claude/worktrees/elsewhere");
        std::os::unix::fs::symlink(&worktree, &link).unwrap();
        let out = script(
            SET_ASIDE,
            &[link.to_str().unwrap(), aside.to_str().unwrap()],
        );
        assert!(
            !out.status.success(),
            "a link to a worktree is not followed"
        );
        assert!(names(&worktree).contains(&"src".to_owned()));
    }

    #[test]
    fn files_put_back_are_all_there_again_or_kept_where_nothing_deletes_them() {
        let (_dir, repo, worktree) = worktree();
        let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0001.0a1b2e");
        let kept = repo.join(".claude/worktrees/.cm-task-kept.cm-lucky-t0001.0a1b2e");
        let (place, aside_text, kept_text) = (
            worktree.to_str().unwrap(),
            aside.to_str().unwrap(),
            kept.to_str().unwrap(),
        );
        let before = names(&worktree);
        assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
        let back = script(PUT_BACK, &[aside_text, place, kept_text]);
        assert_eq!(back.status.code(), Some(0));
        assert_eq!(names(&worktree), before);
        assert!(!aside.exists());
        assert_eq!(git(&worktree, &["status", "--porcelain"]), "?? link\n");
        assert_eq!(
            script(PUT_BACK, &[aside_text, place, kept_text])
                .status
                .code(),
            Some(0),
            "nothing set aside: nothing to do"
        );

        // Something new took a name meanwhile: neither is lost.
        assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
        std::fs::write(worktree.join(".hidden"), "new\n").unwrap();
        let back = script(PUT_BACK, &[aside_text, place, kept_text]);
        assert_eq!(back.status.code(), Some(1));
        assert_eq!(
            std::fs::read_to_string(worktree.join(".hidden")).unwrap(),
            "new\n"
        );
        assert_eq!(names(&kept), [".hidden"]);
        assert!(worktree.join("src/a.rs").exists());
    }
}
