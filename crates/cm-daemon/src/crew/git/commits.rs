//! What git says of commits named by their whole ids stays so: it is asked once. Which commit a
//! branch is at is read from git's own files on this computer, so that nothing runs in a sandbox
//! only to see that no branch moved; what the files do not say for sure is left to git.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_model::InstanceId;

use super::{Site, plain};
use crate::team::git::{Listed, Ran};
use crate::team::integration::commands::{is_branch_name, is_commit};

const LIMIT: Duration = Duration::from_secs(60);
/// Replaced or grafted commits, which are not looked for here, count at the latest after this long.
const MAX_AGE: Duration = Duration::from_secs(10 * 60);

/// Whose sandbox git ran in, the repository and the command: a repository may lack commits
/// another has, and a sandbox may not see yet what the next one does.
type Question = (InstanceId, PathBuf, Vec<String>);

/// What git said.
#[derive(Default)]
pub(super) struct Commits {
    said: Mutex<HashMap<Question, (Instant, Arc<Ran>)>>,
}

impl Commits {
    fn find(&self, question: &Question) -> Option<Arc<Ran>> {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, ran) = said.get(question)?;
        (at.elapsed() < MAX_AGE).then(|| Arc::clone(ran))
    }

    fn keep(&self, question: Question, ran: &Arc<Ran>) {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        said.retain(|_, (at, _)| at.elapsed() < MAX_AGE);
        said.insert(question, (Instant::now(), Arc::clone(ran)));
    }
}

/// Whether the answer to `command` is the same whenever it is asked: every commit is named whole.
fn is_lasting(command: &[&str]) -> bool {
    command
        .iter()
        .skip(1)
        .all(|arg| arg.starts_with("--") || is_commit(arg))
}

impl Site<'_> {
    /// What the git command `command` says of commits; 1 is an answer as 0 is (`merge-base`).
    pub(super) async fn of_commits(&self, command: &[&str]) -> Result<Arc<Ran>, String> {
        let commits = &self.repos.commits;
        let args = command.iter().map(|arg| (*arg).to_owned()).collect();
        let question = (self.account, self.repository.clone(), args);
        if let Some(ran) = commits.find(&question) {
            return Ok(ran);
        }
        let ran = self.here().run(&self.repository, command, LIMIT).await?;
        let ran = Arc::new(ran);
        if is_lasting(command) && matches!(ran.code, Some(0 | 1)) {
            commits.keep(question, &ran);
        }
        Ok(ran)
    }

    /// The commit `branch` is at, when git's files say.
    pub(super) async fn tip(&self, branch: &str) -> Option<String> {
        let (repository, branch) = (self.repository.clone(), branch.to_owned());
        tokio::task::spawn_blocking(move || tip_on_disk(&repository, &branch))
            .await
            .ok()
            .flatten()
    }

    /// The commit the worktree is at.
    pub(super) async fn head_of(
        &self,
        worktree: &Path,
        listed: &Listed,
    ) -> Result<Option<String>, String> {
        let known = match &listed.branch {
            Some(branch) => self.tip(branch).await,
            None => listed.head.clone(),
        };
        if let Some(head) = known {
            // This sandbox may not see yet what was just committed elsewhere.
            let is_there = ["merge-base", "--is-ancestor", &head, &head];
            if self.of_commits(&is_there).await?.code == Some(0) {
                return Ok(Some(head));
            }
        }
        self.repo(worktree).commit_of("HEAD").await
    }
}

/// Blocking.
fn tip_on_disk(repository: &Path, branch: &str) -> Option<String> {
    let git = repository.join(".git");
    let is_kept_in_files = std::fs::symlink_metadata(&git).is_ok_and(|about| about.is_dir())
        && std::fs::symlink_metadata(git.join("reftable"))
            .is_err_and(|error| error.kind() == ErrorKind::NotFound);
    if !is_kept_in_files || !is_branch_name(branch) {
        return None;
    }
    // A file of its own first: what is packed may be older.
    let mut file = git.clone();
    let mut levels = ["refs", "heads"]
        .into_iter()
        .chain(branch.split('/'))
        .peekable();
    while let Some(level) = levels.next() {
        file.push(level);
        match std::fs::symlink_metadata(&file) {
            Ok(about) if about.is_dir() && levels.peek().is_some() => {}
            Ok(about) if about.is_file() && levels.peek().is_none() => {
                let text = String::from_utf8(plain::read(&file)?).ok()?;
                return Some(text.trim_end().to_owned()).filter(|tip| is_commit(tip));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            // A link, or anything else that is not git's.
            Ok(_) | Err(_) => return None,
        }
    }
    let packed = plain::read(&git.join("packed-refs"))?;
    let name = format!("refs/heads/{branch}");
    let text = String::from_utf8_lossy(&packed);
    text.split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n')?.split_once(' '))
        .find(|(_, reference)| *reference == name)
        .map(|(tip, _)| tip.to_owned())
        .filter(|tip| is_commit(tip))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn commit(digit: char) -> String {
        digit.to_string().repeat(40)
    }

    #[test]
    fn a_branch_is_read_where_git_keeps_it_and_no_link_is_followed() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        let git = repository.join(".git");
        let heads = git.join("refs/heads");
        std::fs::create_dir_all(heads.join("cm")).unwrap();
        let write = |path: &str, text: String| std::fs::write(git.join(path), text).unwrap();
        write("refs/heads/main", format!("{}\n", commit('1')));
        write("refs/heads/cm/moved", format!("{}\n", commit('2')));
        write("refs/heads/alias", "ref: refs/heads/main\n".into());
        write(
            "packed-refs",
            format!(
                "# pack-refs with: peeled fully-peeled sorted\n{} refs/heads/cm/moved\n{} refs/heads/cm/packed\n{} refs/tags/v1\n^{}\n{} refs/heads/z",
                commit('3'),
                commit('4'),
                commit('5'),
                commit('6'),
                commit('7')
            ),
        );
        let outside = repository.join("outside");
        std::fs::write(&outside, format!("{}\n", commit('8'))).unwrap();
        std::os::unix::fs::symlink(&outside, heads.join("link")).unwrap();
        std::os::unix::fs::symlink(&heads, heads.join("far")).unwrap();

        let tip = |branch: &str| tip_on_disk(&repository, branch);
        assert_eq!(tip("main"), Some(commit('1')));
        assert_eq!(tip("cm/moved"), Some(commit('2')), "newer than the packed");
        assert_eq!(tip("cm/packed"), Some(commit('4')));
        for unsure in ["alias", "link", "far/main", "cm", "gone", "z", "../HEAD"] {
            assert_eq!(tip(unsure), None, "{unsure}");
        }
        std::fs::create_dir(git.join("reftable")).unwrap();
        assert_eq!(tip("main"), None, "git keeps them another way");
    }

    #[test]
    fn an_answer_is_of_one_repository_in_one_sandbox() {
        let commits = Commits::default();
        let (account, other) = (InstanceId::generate(), InstanceId::generate());
        let question = |account, repository: &str| {
            let command = vec!["merge-base".to_owned(), commit('a'), commit('b')];
            (account, PathBuf::from(repository), command)
        };
        let ran = Arc::new(Ran {
            stdout: commit('c'),
            code: Some(0),
            stderr: String::new(),
        });
        commits.keep(question(account, "/r"), &ran);
        let is_known = |question| commits.find(&question).is_some();
        assert!(is_known(question(account, "/r")));
        assert!(!is_known(question(other, "/r")), "it may not see them yet");
        assert!(!is_known(question(account, "/shallow")), "it may lack some");
    }

    #[test]
    fn only_what_names_commits_whole_is_asked_once() {
        let whole = commit('a');
        assert!(is_lasting(&["merge-base", "--is-ancestor", &whole, &whole]));
        assert!(!is_lasting(&["merge-base", "refs/heads/main", &whole]));
        assert!(!is_lasting(&["merge-base", &whole[..12], &whole]));
    }
}
