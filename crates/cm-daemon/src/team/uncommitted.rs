//! What is left uncommitted in a worktree. Git in Linux compares the files itself, so a
//! file an agent on Windows wrote with CRLF line endings (its git converting them, by the
//! user's `core.autocrlf`, which Linux's git does not know) looks modified when only its line
//! endings differ. Such files do not count; real changes, deletions and new files do.

use std::collections::HashSet;
use std::path::Path;

use super::git::Git;

const MAX_UNCOMMITTED: usize = 100;
const MAX_LINE_CHARS: usize = 200;

/// What `uncommitted` found.
pub(super) struct Left {
    /// `git status --porcelain` lines, without line-ending-only changes; at most 100.
    pub(super) lines: Vec<String>,
    /// Whether git itself sees anything, line endings included: removing the worktree then
    /// needs `--force` even when nothing real is left.
    pub(super) is_dirty_to_git: bool,
}

impl Git<'_> {
    pub(super) async fn uncommitted(&self, worktree: &Path) -> Result<Left, String> {
        self.uncommitted_in(worktree, None).await
    }

    /// With `files`, the worktree's files are there (as Linux sees it), not in the worktree.
    pub(super) async fn uncommitted_in(
        &self,
        worktree: &Path,
        files: Option<&str>,
    ) -> Result<Left, String> {
        let tree = files.map(|files| format!("--work-tree={files}"));
        let args = |rest: &[&str]| -> Vec<String> {
            std::iter::once("--no-optional-locks".to_owned())
                .chain(tree.clone())
                .chain(rest.iter().map(|arg| (*arg).to_owned()))
                .collect()
        };
        let status = args(&["status", "--porcelain"]);
        let status = self.run(worktree, &borrowed(&status)).await?;
        if status.code != Some(0) {
            return Err(super::git::failed("git status", &status));
        }
        let changed = args(&["diff", "--numstat", "--ignore-cr-at-eol", "HEAD", "--"]);
        let changed = self.run(worktree, &borrowed(&changed)).await?;
        // Without the comparison, every change counts.
        let numstat = (changed.code == Some(0)).then_some(changed.stdout.as_str());
        Ok(Left {
            lines: left(&status.stdout, numstat),
            is_dirty_to_git: status.stdout.lines().any(|line| !line.trim().is_empty()),
        })
    }
}

fn borrowed(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

/// The status lines worth reporting: a file shown only as modified (` M`, `M `, `MM`) counts
/// when `git diff --numstat --ignore-cr-at-eol HEAD` still finds lines changed in it. Newer
/// git leaves such files out of that list; older git lists them as `0 0`.
fn left(status: &str, numstat: Option<&str>) -> Vec<String> {
    let changed: Option<HashSet<&str>> = numstat.map(|numstat| {
        numstat
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
                (added != "0" || removed != "0").then_some(path)
            })
            .collect()
    });
    status
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| {
            let (code, path) = (
                line.get(..2).unwrap_or_default(),
                line.get(3..).unwrap_or_default(),
            );
            let is_modified_only = matches!(code, " M" | "M " | "MM");
            !is_modified_only
                || changed
                    .as_ref()
                    .is_none_or(|changed| changed.contains(path))
        })
        .take(MAX_UNCOMMITTED)
        .map(|line| super::stream::clean(line, MAX_LINE_CHARS))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ending_only_changes_are_not_left_uncommitted() {
        let status = " M crlf.txt\n M real.txt\nM  staged.txt\n D gone.txt\n?? new.txt\n";
        let newer = "1\t1\treal.txt\n1\t1\tstaged.txt\n0\t1\tgone.txt\n";
        let older = "0\t0\tcrlf.txt\n1\t1\treal.txt\n1\t1\tstaged.txt\n0\t1\tgone.txt\n";
        for numstat in [newer, older] {
            assert_eq!(
                left(status, Some(numstat)),
                // Trimmed, as the lines always were.
                ["M real.txt", "M  staged.txt", "D gone.txt", "?? new.txt"]
            );
        }
        assert_eq!(
            left(status, None).len(),
            5,
            "everything counts without the comparison"
        );
        assert!(left("", Some("")).is_empty());
        assert_eq!(left(&"?? f\n".repeat(150), Some("")).len(), MAX_UNCOMMITTED);
    }

    /// With real git: a file whose only change is CRLF endings is not left, a real change is.
    #[cfg(unix)]
    #[test]
    fn real_git_agrees_about_line_endings() {
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let output = cm_platform::std_child_output(
                Command::new("git")
                    .args(args)
                    .current_dir(dir.path())
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null"),
            )
            .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        run(&["init", "-q"]);
        std::fs::write(dir.path().join("crlf.txt"), "a\nb\n").unwrap();
        std::fs::write(dir.path().join("real.txt"), "x\ny\n").unwrap();
        run(&["add", "."]);
        run(&[
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "start",
        ]);
        std::fs::write(dir.path().join("crlf.txt"), "a\r\nb\r\n").unwrap();
        std::fs::write(dir.path().join("real.txt"), "x\r\nchanged\r\n").unwrap();
        let status = run(&["--no-optional-locks", "status", "--porcelain"]);
        assert!(
            status.contains(" M crlf.txt"),
            "git alone counts it: {status}"
        );
        let numstat = run(&[
            "--no-optional-locks",
            "diff",
            "--numstat",
            "--ignore-cr-at-eol",
            "HEAD",
            "--",
        ]);
        assert_eq!(left(&status, Some(&numstat)), ["M real.txt"]);
    }
}
