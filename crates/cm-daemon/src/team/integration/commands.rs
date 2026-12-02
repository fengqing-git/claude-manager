//! The only git the merge queue runs (`docs/delegation.md`〈固定參數的 git 指令〉): fixed
//! arguments through argv, never a shell; every value in them is a commit read back and
//! checked, a branch name the daemon made or checked, a path the daemon made, or a message
//! the daemon wrote. Repository hooks never run (`core.hooksPath=/dev/null`).

use std::path::Path;
use std::time::Duration;

use cm_proto::{MAX_CONFLICT_FILE_CHARS, MAX_CONFLICT_FILES};

use super::super::git::{Git, Ran, Unran, failed};
use super::super::stream;
use super::super::worktrees::WORKTREE_LIMIT;

const LIMIT: Duration = Duration::from_secs(60);
const NO_HOOKS: [&str; 2] = ["-c", "core.hooksPath=/dev/null"];
/// Who makes a merge commit when git in Linux does not know who commits.
const IDENTITY_NAME: &str = "Claude Manager";
const IDENTITY_EMAIL: &str = "integration@claude-manager.invalid";
/// Most bytes a list of conflicting files takes (the store keeps at most 32 KiB of it).
const MAX_FILES_BYTES: usize = 24 * 1024;
/// Longest work branch name kept (`team_integrations.work_branch`).
const MAX_BRANCH_BYTES: usize = 255;

/// What `git merge-tree` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Merged {
    /// The merged tree.
    Clean(String),
    /// The files git could not merge.
    Conflict(Listed),
}

/// Files named by git, as many as are kept, and how many there were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// At most [`MAX_CONFLICT_FILES`], one line each.
    pub(crate) files: Vec<String>,
    /// All of them, kept or not.
    pub(crate) total: usize,
}

impl Listed {
    /// Keeps the distinct, non-empty names of `names` while they fit.
    fn of<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let mut listed = Self {
            files: Vec::new(),
            total: 0,
        };
        let mut bytes = 0;
        let mut seen = std::collections::HashSet::new();
        for name in names {
            let file = stream::clean(name, MAX_CONFLICT_FILE_CHARS);
            if file.is_empty() || !seen.insert(file.clone()) {
                continue;
            }
            listed.total += 1;
            bytes += file.len() + 4;
            if listed.files.len() < MAX_CONFLICT_FILES && bytes <= MAX_FILES_BYTES {
                listed.files.push(file);
            }
        }
        listed
    }
}

/// Git in one account's Linux, on one repository (a path on this computer).
pub(crate) struct Repo<'a> {
    pub(crate) git: Git<'a>,
    pub(crate) path: &'a Path,
}

impl Repo<'_> {
    pub(crate) async fn run(
        &self,
        cwd: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Ran, String> {
        self.run_env(cwd, args, Vec::new(), limit).await
    }

    pub(crate) async fn run_env(
        &self,
        cwd: &Path,
        args: &[&str],
        env: Vec<(String, String)>,
        limit: Duration,
    ) -> Result<Ran, String> {
        let argv: Vec<&str> = NO_HOOKS.iter().chain(args).copied().collect();
        self.git
            .run_with(cwd, &argv, env, limit)
            .await
            .map_err(Unran::into_text)
    }

    /// The commit `reference` names; `None` when it names none.
    pub(crate) async fn commit_of(&self, reference: &str) -> Result<Option<String>, String> {
        let spec = format!("{reference}^{{commit}}");
        let ran = self
            .run(
                self.path,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    "--end-of-options",
                    &spec,
                ],
                LIMIT,
            )
            .await?;
        let id = ran.stdout.trim();
        match ran.code {
            Some(0) if is_commit(id) => Ok(Some(id.to_owned())),
            Some(0) => Err("git rev-parse did not answer with a commit".into()),
            Some(1) => Ok(None),
            _ => Err(failed("git rev-parse", &ran)),
        }
    }

    /// The commit at the tip of branch `branch`.
    pub(crate) async fn branch_commit(&self, branch: &str) -> Result<Option<String>, String> {
        self.commit_of(&format!("refs/heads/{branch}")).await
    }

    /// The branch the repository folder is on; `None` when it is on none (or one whose name
    /// Claude Manager does not take).
    pub(crate) async fn current_branch(&self) -> Result<Option<String>, String> {
        let ran = self
            .run(
                self.path,
                &["symbolic-ref", "--quiet", "--short", "HEAD"],
                LIMIT,
            )
            .await?;
        match ran.code {
            Some(0) => Ok(Some(ran.stdout.trim().to_owned()).filter(|name| is_branch_name(name))),
            Some(1) => Ok(None),
            _ => Err(failed("git symbolic-ref", &ran)),
        }
    }

    /// Makes branch `branch` at `commit`, only when it does not exist yet; false when it did.
    pub(crate) async fn create_branch(&self, branch: &str, commit: &str) -> Result<bool, String> {
        let reference = format!("refs/heads/{branch}");
        let zero = "0".repeat(commit.len());
        let ran = self
            .run(
                self.path,
                &[
                    "update-ref",
                    "-m",
                    "Claude Manager: integration branch",
                    &reference,
                    commit,
                    &zero,
                ],
                LIMIT,
            )
            .await?;
        if ran.code == Some(0) {
            return Ok(true);
        }
        match self.branch_commit(branch).await? {
            Some(_) => Ok(false),
            None => Err(failed("git update-ref", &ran)),
        }
    }

    /// Whether `ancestor` is in the history of `commit`.
    pub(crate) async fn is_ancestor(&self, ancestor: &str, commit: &str) -> Result<bool, String> {
        let ran = self
            .run(
                self.path,
                &["merge-base", "--is-ancestor", ancestor, commit],
                LIMIT,
            )
            .await?;
        match ran.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed("git merge-base", &ran)),
        }
    }

    /// Merges `commit` into `head` without a working folder.
    pub(crate) async fn merge_tree(&self, head: &str, commit: &str) -> Result<Merged, String> {
        let ran = self
            .run(
                self.path,
                &[
                    "merge-tree",
                    "--write-tree",
                    "--name-only",
                    "--no-messages",
                    "-z",
                    head,
                    commit,
                ],
                LIMIT,
            )
            .await?;
        merge_tree_answer(&ran).ok_or_else(|| failed("git merge-tree", &ran))
    }

    /// Who commits, when git in Linux does not know: the variables git reads before any
    /// setting. No git setting is changed.
    async fn identity(&self, cwd: &Path) -> Vec<(String, String)> {
        if self.git.has_identity(cwd).await {
            return Vec::new();
        }
        [
            ("GIT_AUTHOR_NAME", IDENTITY_NAME),
            ("GIT_COMMITTER_NAME", IDENTITY_NAME),
            ("GIT_AUTHOR_EMAIL", IDENTITY_EMAIL),
            ("GIT_COMMITTER_EMAIL", IDENTITY_EMAIL),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
    }

    /// Moves the folder's branch forward to `commit`.
    pub(crate) async fn merge_fast_forward(&self, commit: &str) -> Result<(), String> {
        let ran = self
            .run(
                self.path,
                &["merge", "--ff-only", "--quiet", commit],
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(failed("git merge", &ran))
        }
    }

    /// Merges `commit` into the folder's branch with a merge commit saying `message`.
    pub(crate) async fn merge_commit(&self, commit: &str, message: &str) -> Result<(), String> {
        let env = self.identity(self.path).await;
        let ran = self
            .run_env(
                self.path,
                &[
                    "merge",
                    "--no-ff",
                    "--no-edit",
                    "--quiet",
                    "-m",
                    message,
                    commit,
                ],
                env,
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(failed("git merge", &ran))
        }
    }
}

/// A full commit id as git prints it.
pub(crate) fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A branch name Claude Manager takes from git and hands back to it: what
/// `git check-ref-format --branch` accepts, without spaces or anything git reads as more.
pub(crate) fn is_branch_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_BRANCH_BYTES
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.ends_with(".lock")
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains("//")
        && !name.contains("/.")
        && name != "@"
        && !name.chars().any(|character| {
            character.is_control()
                || character.is_whitespace()
                || matches!(character, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        })
}

/// `git merge-tree --write-tree --name-only --no-messages -z`: the tree, then each file in
/// conflict; exit 0 is clean and 1 a conflict. `None` for anything else (git also exits 1 when
/// it cannot read a commit, and then prints no tree).
fn merge_tree_answer(ran: &Ran) -> Option<Merged> {
    let mut parts = ran.stdout.split('\0');
    let tree = parts.next().filter(|tree| is_commit(tree))?.to_owned();
    match ran.code {
        Some(0) => Some(Merged::Clean(tree)),
        Some(1) => Some(Merged::Conflict(Listed::of(parts))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran(code: i32, stdout: &str) -> Ran {
        Ran {
            stdout: stdout.to_owned(),
            code: Some(code),
            stderr: String::new(),
        }
    }

    #[test]
    fn merge_tree_says_clean_conflict_or_nothing_it_can_use() {
        let tree = "ef963ca67ccbd218b3c1d0b5fce49ede79b95837";
        assert_eq!(
            merge_tree_answer(&ran(0, &format!("{tree}\0"))),
            Some(Merged::Clean(tree.into()))
        );
        assert_eq!(
            merge_tree_answer(&ran(1, &format!("{tree}\0src/a.rs\0b\nc\0src/a.rs\0"))),
            Some(Merged::Conflict(Listed {
                files: vec!["src/a.rs".into(), "b c".into()],
                total: 2
            }))
        );
        let many: String = (0..80).map(|n| format!("f{n}\0")).collect();
        let Some(Merged::Conflict(Listed { files, total })) =
            merge_tree_answer(&ran(1, &format!("{tree}\0{many}")))
        else {
            panic!("a conflict");
        };
        assert_eq!((files.len(), total), (MAX_CONFLICT_FILES, 80));
        let wide: String = (0..50)
            .map(|n| format!("{n}{}\0", "測".repeat(390)))
            .collect();
        let Some(Merged::Conflict(Listed { files, .. })) =
            merge_tree_answer(&ran(1, &format!("{tree}\0{wide}")))
        else {
            panic!("a conflict");
        };
        assert!(files.iter().map(String::len).sum::<usize>() <= MAX_FILES_BYTES);
        assert!(serde_json::to_string(&files).unwrap().len() <= 32 * 1024);
        assert_eq!(merge_tree_answer(&ran(1, "")), None, "no tree: git failed");
        assert_eq!(
            merge_tree_answer(&ran(1, "merge-tree: x - not something we can merge")),
            None
        );
        assert_eq!(merge_tree_answer(&ran(128, &format!("{tree}\0"))), None);
    }

    #[test]
    fn only_plain_branch_names_are_taken() {
        for name in ["main", "feature/login", "release-1.2", "user_x/topic"] {
            assert!(is_branch_name(name), "{name}");
        }
        for name in [
            "",
            "-x",
            "a b",
            "a..b",
            "a@{1}",
            "x.lock",
            "a//b",
            "a/",
            ".hidden",
            "a/.b",
            "a~1",
            "a^",
            "a:b",
            "a\nb",
            "@",
            &"a".repeat(256),
        ] {
            assert!(!is_branch_name(name), "{name:?}");
        }
        assert!(is_commit(&"a".repeat(40)));
        assert!(is_commit(&"0".repeat(64)));
        assert!(!is_commit("HEAD"));
        assert!(!is_commit(&"g".repeat(40)));
    }
}
