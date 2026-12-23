//! A mark of where a task's worktree stands: its commit, and the contents of what is not
//! committed in it. A different mark means a file changed or a commit was made (`notices`
//! counts turns that get nowhere by it). Only read where an account's Linux runs already;
//! nothing is written to the repository.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use super::looks::Asked;
use super::place::task_place;
use super::{GoalGit, LinuxRepos, Site, TaskGit, Urgency};
use crate::team::git::{NO_HOOKS, Unran, failed, plain};

const LIMIT: Duration = Duration::from_secs(60);
/// Most bytes of a list read; past it, the list as cut still marks it.
const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;
/// Most changed files whose contents are read; past them, their names still mark it.
const MAX_HASHED: usize = 200;
/// Most bytes of their names on one command line.
const MAX_HASHED_BYTES: usize = 128 * 1024;

impl LinuxRepos {
    pub(super) async fn mark_of(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> Result<Option<String>, String> {
        let site = self.site_up(&goal).await?;
        let (worktree, _) = task_place(&site.repository, &task);
        let listed = self.listed(&site, &worktree).await?;
        let Some(listed) = listed.filter(|listed| !listed.is_prunable) else {
            return Ok(None);
        };
        let asked = site.asking(&worktree).await;
        let Some(head) = site.head_of(&worktree, &listed).await? else {
            return Ok(None);
        };
        // One look at the files for both lists.
        let list = [
            "ls-files",
            "-t",
            "-d",
            "-m",
            "-o",
            "--exclude-standard",
            "-z",
        ];
        let (gone, changed) = tagged(&said(&site, &worktree, &asked, &list).await?);
        let (hashed, named) = cut(&changed);
        let mut hasher = DefaultHasher::new();
        head.hash(&mut hasher);
        gone.hash(&mut hasher);
        named.hash(&mut hasher);
        if !hashed.is_empty() {
            let mut args = vec!["hash-object", "--"];
            args.extend(hashed.iter().map(String::as_str));
            // The contents themselves, so that an edit with the same counts changes the mark;
            // where they cannot be read (a submodule), their names alone.
            let objects = said(&site, &worktree, &asked, &args).await;
            hashed.hash(&mut hasher);
            objects.unwrap_or_default().hash(&mut hasher);
        }
        Ok(Some(format!("{head}:{:016x}", hasher.finish())))
    }
}

/// What a `ls-files -t -d -m -o -z` list holds: the files deleted, in git's order, and the
/// others changed or new, each once, sorted. Git lists a deleted file as changed too.
fn tagged(list: &str) -> (Vec<String>, Vec<String>) {
    let mut gone = Vec::new();
    let mut changed = Vec::new();
    for entry in list.split('\0') {
        match entry.split_once(' ') {
            Some(("R", name)) if !name.is_empty() => gone.push(name.to_owned()),
            Some(("C" | "?", name)) if !name.is_empty() => changed.push(name.to_owned()),
            _ => {}
        }
    }
    let deleted: HashSet<&str> = gone.iter().map(String::as_str).collect();
    changed.retain(|name| !deleted.contains(name.as_str()));
    changed.sort();
    changed.dedup();
    (gone, changed)
}

/// Those whose contents are read, and those only named.
fn cut(changed: &[String]) -> (&[String], &[String]) {
    let mut bytes = 0;
    let mut at = 0;
    for name in changed.iter().take(MAX_HASHED) {
        bytes += name.len() + 1;
        if bytes > MAX_HASHED_BYTES {
            break;
        }
        at += 1;
    }
    changed.split_at(at)
}

/// What a read-only git command says of the files of `worktree`.
async fn said(
    site: &Site<'_>,
    worktree: &Path,
    asked: &Asked,
    command: &[&str],
) -> Result<String, String> {
    let args: Vec<&str> = ["-c", NO_HOOKS, "--no-optional-locks"]
        .into_iter()
        .chain(command.iter().copied())
        .collect();
    let git = site.git();
    let git = git.run_capped(worktree, &args, plain(), LIMIT, MAX_LIST_BYTES);
    let ran = site
        .look(worktree, &args, Some(asked), Urgency::Background, git)
        .await
        .map_err(Unran::into_text)?;
    if ran.code != Some(0) {
        return Err(failed("git", &ran));
    }
    Ok(ran.stdout.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_list_says_what_is_deleted_and_what_changed() {
        let list =
            "? new.txt\0? a b.txt\0R gone.txt\0C gone.txt\0C edited.txt\0C edited.txt\0R old\0";
        let (gone, changed) = tagged(list);
        assert_eq!(gone, ["gone.txt", "old"]);
        assert_eq!(changed, ["a b.txt", "edited.txt", "new.txt"]);
        assert_eq!(tagged(""), (Vec::new(), Vec::new()));
    }
}
