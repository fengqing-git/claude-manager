//! Where a task's own work starts (`docs/crew.md`〈git〉): the newest of where it was placed and
//! where it meets the goal's branch and the work branch, which a reset, a rebase or a merge may
//! have brought it onto since.

use std::collections::HashMap;

use cm_proto::TeamChangedFile;

use super::{GoalGit, Site, is_object_id};
use crate::team::git::failed;

/// Where the work of a commit starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Start {
    /// The one all the others lead to.
    At(String),
    /// None leads to all the others: a file is its work only when it differs from each.
    Apart(Vec<String>),
    /// Nothing says.
    Unknown,
}

/// Where the work in `head` starts. `base` is where the task was placed; the goal's branch and
/// the work branch count where `head` meets them. A finished task's work may be on them: one that
/// has all of `head` then says nothing of where it starts.
pub(super) async fn find(
    site: &Site<'_>,
    goal: &GoalGit,
    base: Option<&str>,
    head: &str,
    is_finished: bool,
) -> Result<Start, String> {
    let mut found = Vec::new();
    if let Some(base) = base.filter(|base| is_object_id(base))
        && leads_to(site, base, head).await?
    {
        found.push(base.to_owned());
    }
    for branch in [&goal.placed.branch, &goal.placed.work_branch]
        .into_iter()
        .flatten()
    {
        let Some(met) = meet(site, branch, head).await? else {
            continue;
        };
        let has_taken_it = is_finished && met == head;
        if !has_taken_it && !found.contains(&met) {
            found.push(met);
        }
    }
    if found.len() < 2 {
        return Ok(found.pop().map_or(Start::Unknown, Start::At));
    }
    let mut args = vec!["merge-base", "--independent"];
    args.extend(found.iter().map(String::as_str));
    let ran = site.of_commits(&args).await?;
    if ran.code != Some(0) {
        return Err(failed("git merge-base", &ran));
    }
    let newest: Vec<&str> = ran.stdout.lines().map(str::trim).collect();
    found.retain(|commit| newest.contains(&commit.as_str()));
    Ok(match found.len() {
        0 => Start::Unknown,
        1 => Start::At(found.remove(0)),
        _ => Start::Apart(found),
    })
}

/// The files each list has, each counted where it changed least.
pub(super) fn in_each(lists: Vec<Vec<TeamChangedFile>>) -> Vec<TeamChangedFile> {
    let mut lists = lists.into_iter();
    let Some(mut files) = lists.next() else {
        return Vec::new();
    };
    for list in lists {
        let by_path: HashMap<&str, &TeamChangedFile> =
            list.iter().map(|file| (file.path.as_str(), file)).collect();
        files.retain_mut(|file| {
            let Some(other) = by_path.get(file.path.as_str()) else {
                return false;
            };
            if size(other) < size(file) {
                *file = (*other).clone();
            }
            true
        });
    }
    files
}

fn size(file: &TeamChangedFile) -> u64 {
    u64::from(file.added.unwrap_or(0)) + u64::from(file.removed.unwrap_or(0))
}

/// Whether `ancestor` is in the history of `head`; not when git does not know it.
async fn leads_to(site: &Site<'_>, ancestor: &str, head: &str) -> Result<bool, String> {
    let ran = site
        .of_commits(&["merge-base", "--is-ancestor", ancestor, head])
        .await?;
    Ok(ran.code == Some(0))
}

/// Where `head` meets branch `branch`; none when they share nothing or the branch is gone.
async fn meet(site: &Site<'_>, branch: &str, head: &str) -> Result<Option<String>, String> {
    let name = format!("refs/heads/{branch}");
    let tip = site.tip(branch).await;
    let into = tip.as_deref().unwrap_or(&name);
    let mut ran = site.of_commits(&["merge-base", into, head]).await?;
    if tip.is_some() && !matches!(ran.code, Some(0 | 1)) {
        // A sandbox may not see yet what was just committed elsewhere.
        ran = site.of_commits(&["merge-base", &name, head]).await?;
    }
    let found = ran.stdout.trim();
    Ok((ran.code == Some(0) && is_object_id(found)).then(|| found.to_owned()))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn file(path: &str, added: u32, removed: u32) -> TeamChangedFile {
        TeamChangedFile {
            path: path.into(),
            added: Some(added),
            removed: Some(removed),
        }
    }

    #[test]
    fn a_file_is_the_tasks_when_it_differs_from_each_start() {
        let from_goal = vec![
            file("a.rs", 5, 1),
            file("mine.rs", 3, 0),
            file("theirs.rs", 9, 9),
        ];
        let from_work = vec![
            file("a.rs", 2, 1),
            file("mine.rs", 3, 0),
            file("goals.rs", 1, 0),
        ];
        assert_eq!(
            in_each(vec![from_goal.clone(), from_work]),
            [file("a.rs", 2, 1), file("mine.rs", 3, 0)]
        );
        assert_eq!(in_each(vec![from_goal.clone()]), from_goal);
        assert_eq!(in_each(Vec::new()), Vec::<TeamChangedFile>::new());
    }
}
