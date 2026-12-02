//! Removing a worktree that has submodules: git refuses to without `--force`, and with it drops
//! the submodules' own repositories, which the worktree keeps for itself. So first everything in
//! it, and in every submodule, is shown to be committed, and every commit of theirs to be on a
//! remote branch; what git cannot say keeps the worktree.

use std::path::Path;

use super::super::worktrees::WORKTREE_LIMIT;
use super::{Git, Unran, failed};

impl Git<'_> {
    /// Whether `worktree` (as Linux sees it) has submodules, checked out or not.
    pub(crate) async fn has_submodules(
        &self,
        repository: &Path,
        worktree: &str,
    ) -> Result<bool, String> {
        let argv = ["sh", "-c", HAS, "sh", worktree];
        let ran = self
            .exec_within(repository, &argv, WORKTREE_LIMIT)
            .await
            .map_err(Unran::into_text)?;
        match ran.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed("looking for submodules", &ran)),
        }
    }

    /// Which of `folders` (as Linux sees them), repositories of their own, may have something
    /// that is only there: what git cannot say counts.
    pub(crate) async fn only_in(
        &self,
        repository: &Path,
        folders: &[String],
    ) -> Result<Vec<String>, String> {
        if folders.is_empty() {
            return Ok(Vec::new());
        }
        let argv: Vec<&str> = ["sh", "-c", ONLY_IN, "sh"]
            .into_iter()
            .chain(folders.iter().map(String::as_str))
            .collect();
        let ran = self
            .exec_within(repository, &argv, WORKTREE_LIMIT)
            .await
            .map_err(Unran::into_text)?;
        if ran.code != Some(0) {
            return Err(failed("looking at the repositories in a worktree", &ran));
        }
        // By number: a name may hold anything.
        let is_only = |at: usize| ran.stdout.lines().any(|line| line == at.to_string());
        Ok(folders
            .iter()
            .enumerate()
            .filter(|(at, _)| is_only(*at))
            .map(|(_, folder)| folder.clone())
            .collect())
    }

    /// Moves `worktree` to `aside` in one step and has git forget it, once nothing in it or its
    /// submodules is only there; all as Linux sees them.
    pub(crate) async fn remove_whole(
        &self,
        repository: &Path,
        worktree: &str,
        aside: &str,
        guest_repository: &str,
    ) -> Result<(), String> {
        let argv = [
            "sh",
            "-c",
            REMOVE_WHOLE,
            "sh",
            worktree,
            aside,
            guest_repository,
        ];
        let ran = self
            .exec_within(repository, &argv, WORKTREE_LIMIT)
            .await
            .map_err(Unran::into_text)?;
        match ran.code {
            Some(0) => Ok(()),
            Some(3) => {
                let left = super::super::stream::clean(&ran.stdout.replace('\n', " "), 300);
                Err(format!(
                    "its worktree has submodules with work that is only there ({left}); it stays"
                ))
            }
            _ => Err(failed("removing a worktree with submodules", &ran)),
        }
    }
}

/// `$1` is the worktree. Exits 0 with submodules, 1 without.
const HAS: &str = r#"# cm-submodules has
cd -- "$1" || exit 2
dir=$(git rev-parse --absolute-git-dir) || exit 2
[ -d "$dir/modules" ] && exit 0
links=$(git ls-files --stage) || exit 2
printf '%s\n' "$links" | grep -q '^160000 ' && exit 0
exit 1"#;

/// `$1` is the worktree, `$2` the new folder beside it, `$3` the repository. Exits 3, naming
/// what, when something is only there. `--all` and `--reflog` count branches, stashes and
/// commits nothing points at any more. A worktree whose folder is elsewhere is removed from
/// git's list without a look at its files.
const REMOVE_WHOLE: &str = r#"# cm-aside whole
wt=$1 aside=$2 repo=$3
cd -- "$wt" || exit 2
dir=$(git rev-parse --absolute-git-dir) || exit 2
status=$(git --no-optional-locks status --porcelain --ignore-submodules=none) || exit 2
[ -z "$status" ] || { echo 'not committed'; exit 3; }
left=$(git submodule --quiet foreach --recursive '
  status=$(git --no-optional-locks status --porcelain --ignore-submodules=none) || exit 1
  only=$(git rev-list --max-count=1 --all --reflog HEAD --not --remotes) || exit 1
  [ -z "$status$only" ] || printf "%s\n" "$displaypath"
') || exit 2
[ -z "$left" ] || { printf '%s\n' "$left"; exit 3; }
if [ -d "$dir/modules" ]; then
  left=$(find "$dir/modules" -type d -name objects | while IFS= read -r objects; do
    one=${objects%/objects}
    [ -f "$one/HEAD" ] || continue
    only=$(git --git-dir="$one" rev-list --max-count=1 --all --reflog --not --remotes) || only=unknown
    [ -z "$only" ] || printf '%s\n' "${one#"$dir/modules/"}"
  done)
  [ -z "$left" ] || { printf '%s\n' "$left"; exit 3; }
fi
cd / || exit 2
[ ! -e "$aside" ] && [ ! -L "$aside" ] && mv -- "$wt" "$aside" || exit 2
git -C "$repo" worktree remove "$wt" && exit 0
mv -- "$aside" "$wt"
exit 4"#;

/// The arguments are folders with a `.git` of their own: prints the number of each, from 0, that
/// may have something nothing else has.
const ONLY_IN: &str = r#"# cm-submodules only
at=0
for one in "$@"; do
  has=1
  if top=$(git -C "$one" rev-parse --show-toplevel) && [ "$top" = "$one" ] &&
    status=$(git --no-optional-locks -C "$one" status --porcelain --ignore-submodules=none) &&
    [ -z "$status" ] &&
    only=$(git -C "$one" rev-list --max-count=1 --all --reflog --not --remotes) &&
    [ -z "$only" ]; then has=0; fi
  [ "$has" = 0 ] || echo "$at"
  at=$((at + 1))
done
exit 0"#;

/// The scripts with real `sh` and git, as Linux runs them.
#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    use super::*;

    fn git(cwd: &Path, args: &[&str]) -> String {
        let output = cm_platform::std_child_output(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.invalid",
                    "-c",
                    "protocol.file.allow=always",
                ])
                .args(args)
                .current_dir(cwd)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null"),
        )
        .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn script(script: &str, args: &[&Path]) -> Output {
        cm_platform::std_child_output(
            Command::new("sh")
                .args(["-c", script, "sh"])
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null"),
        )
        .unwrap()
    }

    fn commit(folder: &Path, file: &str) {
        std::fs::write(folder.join(file), "x\n").unwrap();
        git(folder, &["add", "--all"]);
        git(folder, &["commit", "-qm", file]);
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        repo: PathBuf,
        worktree: PathBuf,
        aside: PathBuf,
    }

    /// A repository with a submodule, checked out in a worktree.
    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (library, repo) = (root.join("library"), root.join("repo"));
        for folder in [&library, &repo] {
            std::fs::create_dir_all(folder).unwrap();
            git(folder, &["init", "-q", "-b", "main"]);
            commit(folder, "a.txt");
        }
        let url = library.to_str().unwrap();
        git(&repo, &["submodule", "--quiet", "add", url, "lib"]);
        git(&repo, &["commit", "-qm", "lib"]);
        let worktrees = repo.join(".claude/worktrees");
        let worktree = worktrees.join("cm-lucky-t0001");
        let place = worktree.to_str().unwrap();
        git(&repo, &["worktree", "add", "-q", "-b", "cm/x", place]);
        git(&worktree, &["submodule", "--quiet", "update", "--init"]);
        Fixture {
            _dir: dir,
            repo,
            aside: worktrees.join(".cm-task-aside.cm-lucky-t0001.0a1b2c"),
            worktree,
        }
    }

    impl Fixture {
        fn remove(&self) -> Output {
            script(REMOVE_WHOLE, &[&self.worktree, &self.aside, &self.repo])
        }

        fn stays(&self, why: &str) {
            let out = self.remove();
            let said = String::from_utf8_lossy(&out.stdout).into_owned();
            assert_eq!(out.status.code(), Some(3), "{why}: {out:?}");
            assert!(self.worktree.join("lib/a.txt").exists(), "{why}: {said}");
            assert!(!self.aside.exists());
        }
    }

    #[test]
    fn a_worktree_whose_submodules_are_all_on_a_remote_goes() {
        let fixture = fixture();
        let has = script(HAS, &[&fixture.worktree]);
        assert_eq!(has.status.code(), Some(0));
        let out = fixture.remove();
        assert!(out.status.success(), "{out:?}");
        assert!(!fixture.worktree.exists() && fixture.aside.join("lib/a.txt").exists());
        let list = git(&fixture.repo, &["worktree", "list", "--porcelain"]);
        assert!(!list.contains("cm-lucky-t0001"), "{list}");
        assert!(
            fixture.repo.join("lib/a.txt").exists(),
            "the repository's own submodule is untouched"
        );
    }

    #[test]
    fn a_submodule_never_checked_out_is_no_reason_to_stay() {
        let fixture = fixture();
        let other = fixture.repo.join(".claude/worktrees/cm-lucky-t0002");
        git(
            &fixture.repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "cm/y",
                other.to_str().unwrap(),
            ],
        );
        assert_eq!(script(HAS, &[&other]).status.code(), Some(0));
        let out = script(REMOVE_WHOLE, &[&other, &fixture.aside, &fixture.repo]);
        assert!(out.status.success(), "{out:?}");
        assert!(!other.exists());
    }

    #[test]
    fn what_is_only_in_a_submodule_stays_with_its_worktree() {
        let fixture = fixture();
        let lib = fixture.worktree.join("lib");
        std::fs::write(lib.join("new.txt"), "x\n").unwrap();
        fixture.stays("a new file");
        git(&lib, &["stash", "--quiet", "--include-untracked"]);
        assert_eq!(git(&lib, &["status", "--porcelain"]), "");
        fixture.stays("a stash");
        git(&lib, &["stash", "drop", "--quiet"]);

        commit(&lib, "b.txt");
        git(&fixture.worktree, &["add", "--all"]);
        git(&fixture.worktree, &["commit", "-qm", "newer lib"]);
        fixture.stays("a commit on no remote branch");
        // Back where the remote is, the commit is only in the reflog.
        git(&lib, &["checkout", "--quiet", "origin/main"]);
        git(&fixture.worktree, &["add", "--all"]);
        git(&fixture.worktree, &["commit", "-qm", "older lib"]);
        fixture.stays("a commit nothing points at any more");
    }

    #[test]
    fn a_submodule_that_was_removed_from_the_worktree_still_counts() {
        let fixture = fixture();
        let lib = fixture.worktree.join("lib");
        git(&lib, &["checkout", "--quiet", "-b", "work"]);
        commit(&lib, "b.txt");
        git(&lib, &["checkout", "--quiet", "origin/main"]);
        git(&fixture.worktree, &["rm", "--quiet", "-r", "lib"]);
        git(&fixture.worktree, &["commit", "-qm", "no lib"]);
        let out = fixture.remove();
        assert_eq!(out.status.code(), Some(3), "{out:?}");
        assert!(fixture.worktree.exists());
    }

    #[test]
    fn a_worktree_without_submodules_has_none() {
        let fixture = fixture();
        let plain = fixture.repo.parent().unwrap().join("library");
        assert_eq!(script(HAS, &[&plain]).status.code(), Some(1));
    }
}
