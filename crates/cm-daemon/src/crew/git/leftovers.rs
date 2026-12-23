//! What a member left uncommitted, committed for it before its branch is merged or put away.
//! New files that look like secrets, and folders that are repositories of their own, are never
//! committed: they stay where they are, and are named.

use std::path::{Path, PathBuf};

use super::{LinuxRepos, Site, TaskGit, guest, plain};
use crate::team::git::{NO_HOOKS, failed};
use crate::team::naming;
use crate::team::worktrees::WORKTREE_LIMIT;

const MAX_SUBJECT_CHARS: usize = 72;
/// Most new files looked at; more have to be committed, or ignored, by the member.
const MAX_FILES: usize = 5000;
/// Most files left out of one commit.
const MAX_LEFT_OUT: usize = 100;
const MAX_SHOWN: usize = 10;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Leftovers {
    pub(super) is_committed: bool,
    /// Files that look like secrets, which are in no commit.
    pub(super) left_out: Vec<String>,
    /// Folders that are git repositories of their own: a commit would hold none of their files.
    pub(super) nested: Vec<String>,
}

/// `a, b and 3 more`.
fn named(files: &[String]) -> String {
    let shown: Vec<String> = files
        .iter()
        .take(MAX_SHOWN)
        .map(|file| crate::team::stream::clean(file, 200))
        .collect();
    let more = files.len() - shown.len();
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("{}{more}", shown.join(", "))
}

impl Leftovers {
    /// The files left out, in plain words.
    pub(super) fn shown(&self) -> Option<String> {
        let mut what = Vec::new();
        if !self.left_out.is_empty() {
            let files = named(&self.left_out);
            what.push(format!("new files that look like secrets ({files})"));
        }
        if !self.nested.is_empty() {
            let folders = named(&self.nested);
            what.push(format!(
                "folders that are git repositories of their own ({folders})"
            ));
        }
        (!what.is_empty()).then(|| {
            format!(
                "{} were not committed; they are in its worktree, which stays",
                what.join(" and ")
            )
        })
    }
}

impl LinuxRepos {
    /// Commits what the member left uncommitted, as the member. Refused while the worktree is
    /// not on its own branch or something is under way there.
    pub(super) async fn commit_leftovers(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        task: &TaskGit,
        branch: &str,
    ) -> Result<Leftovers, String> {
        let _turn = site.turn(worktree).await;
        self.on_its_branch(site, worktree, branch).await?;
        let git = site.git();
        // Pictures that came with messages are no work.
        plain::looking(worktree, crate::team::live::attach::remove).await?;
        if git.uncommitted(worktree).await?.lines.is_empty() {
            return Ok(Leftovers::default());
        }
        if git.is_emptied(&site.repository, &guest(worktree)?).await? {
            return Err(
                "every file of its worktree is missing, which is not committed for it: put them back (git checkout -- .), or send the task a message to commit that, then try again"
                    .into(),
            );
        }
        let (left_out, nested) = self.uncommittable(site, worktree).await?;
        let repo = site.repo(worktree);
        let excluded: Vec<String> = left_out
            .iter()
            .chain(&nested)
            .map(|file| format!(":(top,exclude,literal){}", file.trim_end_matches('/')))
            .collect();
        let mut add = vec!["add", "--all", "--", "."];
        add.extend(excluded.iter().map(String::as_str));
        let added = repo.run(worktree, &add, WORKTREE_LIMIT).await?;
        if added.code != Some(0) {
            return Err(failed("git add", &added));
        }
        let message = crate::team::stream::clean(
            &format!("{}: what was not committed yet", task.title),
            MAX_SUBJECT_CHARS,
        );
        let identity = naming::git_identity(&task.member, &naming::slug(&task.member, "member"));
        let committed = repo
            .run_env(
                worktree,
                &["commit", "--quiet", "--no-verify", "-m", &message],
                identity,
                WORKTREE_LIMIT,
            )
            .await?;
        if committed.code == Some(0) {
            return Ok(Leftovers {
                is_committed: true,
                left_out,
                nested,
            });
        }
        // Nothing to commit once line endings are as git wants them, and secrets are left out.
        let left = repo
            .run(worktree, &["diff", "--cached", "--quiet"], WORKTREE_LIMIT)
            .await?;
        if left.code == Some(0) {
            Ok(Leftovers {
                is_committed: false,
                left_out,
                nested,
            })
        } else {
            Err(failed("git commit", &committed))
        }
    }

    /// The new files of the worktree that look like secrets, and its new folders that are
    /// repositories of their own.
    async fn uncommittable(
        &self,
        site: &Site<'_>,
        worktree: &Path,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let listed = site
            .git()
            .run_list(
                worktree,
                &[
                    "-c",
                    NO_HOOKS,
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                    "-z",
                ],
                WORKTREE_LIMIT,
            )
            .await?;
        // Git lists a repository in the worktree as its folder.
        let (nested, files): (Vec<String>, Vec<String>) =
            listed.into_iter().partition(|file| file.ends_with('/'));
        if files.len() + nested.len() > MAX_FILES {
            return Err(format!(
                "its worktree has {} new files that are not committed: send the task a message to commit what belongs and ignore the rest, then try again",
                files.len() + nested.len()
            ));
        }
        if nested.len() > MAX_LEFT_OUT {
            return Err(format!(
                "its worktree has {} folders that are git repositories of their own: send the task a message to move or ignore them, then try again",
                nested.len()
            ));
        }
        let found = plain::looking(worktree, move |folder| {
            files
                .into_iter()
                .filter(|file| looks_secret(folder, file))
                .collect::<Vec<_>>()
        })
        .await?;
        if found.len() > MAX_LEFT_OUT {
            return Err(format!(
                "its worktree has {} new files that look like secrets: send the task a message to remove or ignore them, then try again",
                found.len()
            ));
        }
        Ok((found, nested))
    }

    /// Ignored files secrets are kept in, when the repository's own folder does not have the
    /// same: whether removing the worktree would lose them, in plain words.
    pub(super) async fn secrets_only_here(
        &self,
        site: &Site<'_>,
        worktree: &Path,
    ) -> Result<Option<String>, String> {
        let _turn = site.turn(worktree).await;
        let listed = site
            .git()
            .run_list(
                worktree,
                &[
                    "-c",
                    NO_HOOKS,
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "--directory",
                    "-z",
                ],
                WORKTREE_LIMIT,
            )
            .await?;
        let files: Vec<String> = listed
            .into_iter()
            .filter(|file| {
                let name = file.rsplit('/').next().unwrap_or_default().to_lowercase();
                !file.ends_with('/') && is_secret_name(&name)
            })
            .collect();
        if files.is_empty() {
            return Ok(None);
        }
        let own = site.repository.clone();
        let only: Vec<String> = plain::looking(worktree, move |folder| {
            files
                .into_iter()
                .filter(|file| !is_same_file(folder, &own, file))
                .collect()
        })
        .await?;
        Ok((!only.is_empty()).then(|| {
            format!(
                "ignored files secrets are kept in are only there ({}); its worktree stays",
                named(&only)
            )
        }))
    }
}

/// Whether `file` holds the same in both folders.
fn is_same_file(one: &Path, other: &Path, file: &str) -> bool {
    let relative = PathBuf::from(file);
    let is_inside = relative
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    let read = |folder: &Path| {
        let bytes = plain::read(&folder.join(&relative))?;
        // Cut off, the rest may differ.
        (u64::try_from(bytes.len()).unwrap_or(u64::MAX) < plain::MAX_READ).then_some(bytes)
    };
    is_inside && read(one).is_some_and(|bytes| read(other) == Some(bytes))
}

/// Whether new file `file` of `folder` is one secrets are kept in, or has a line that looks
/// like one.
fn looks_secret(folder: &Path, file: &str) -> bool {
    let relative = PathBuf::from(file);
    let is_inside = relative
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    if !is_inside {
        return true;
    }
    let name = relative
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if is_secret_name(&name) {
        return true;
    }
    let path = folder.join(&relative);
    // A link is committed as a link; what it points at is not.
    let Ok(about) = std::fs::symlink_metadata(&path) else {
        return false;
    };
    if !about.is_file() {
        return false;
    }
    let Some(bytes) = plain::read(&path) else {
        return true;
    };
    // Not text: nothing to read in it.
    if bytes.contains(&0) {
        return false;
    }
    crate::teams::secrets::secret_line(&String::from_utf8_lossy(&bytes)).is_some()
}

fn is_secret_name(name: &str) -> bool {
    const EXAMPLES: [&str; 5] = ["example", "sample", "template", "dist", "defaults"];
    const NAMES: [&str; 8] = [
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
    ];
    const ENDINGS: [&str; 5] = [".pem", ".p12", ".pfx", ".jks", ".keystore"];
    if name == ".env" || name.starts_with(".env.") {
        return !EXAMPLES.iter().any(|example| name.contains(example));
    }
    NAMES.contains(&name) || ENDINGS.iter().any(|ending| name.ends_with(ending))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn what_was_left_out_is_said_as_the_app_reads_it() {
        let notes = crate::crew::git::merge_notes();
        let listed = |note: &serde_json::Value, name: &str| -> Vec<String> {
            let files = note[name].as_array().into_iter().flatten();
            files
                .map(|file| file.as_str().unwrap().to_owned())
                .collect()
        };
        let samples = ["secrets", "others"].map(|kind| notes[kind].as_array().unwrap().clone());
        for note in samples.into_iter().flatten() {
            let left = Leftovers {
                is_committed: true,
                left_out: listed(&note, "leftOut"),
                nested: listed(&note, "nested"),
            };
            assert_eq!(left.shown().as_deref(), note["reason"].as_str());
        }
    }

    #[test]
    fn files_secrets_are_kept_in_are_known_by_their_names() {
        for name in [".env", ".env.local", "id_rsa", "server.pem", ".npmrc"] {
            assert!(is_secret_name(name), "{name}");
        }
        for name in [".env.example", "environment.rs", "id_rsa.pub", "main.rs"] {
            assert!(!is_secret_name(name), "{name}");
        }
    }
}
