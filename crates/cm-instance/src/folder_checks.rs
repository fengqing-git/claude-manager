//! Checking folders of this computer against the disk, each with a time limit: a folder on a
//! dead network volume can hang file system calls indefinitely, and must not hold up the others
//! (or a removal). A folder that is still being looked at is not looked at twice
//! (`folder_looks`).

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use cm_vm::ShareSet;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::folder_looks::{Looks, Waiting};
use crate::folder_rules::FolderRules;
use crate::project_path::{self, Rejection};
use crate::spec::{FolderIdentity, Project};

/// How long a check is waited for. The look itself goes on.
const FOLDER_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// Which folder is at exactly a path.
static FOLDERS: LazyLock<Looks<PathBuf, FolderIdentity>> = LazyLock::new(|| {
    Looks::new(|path: &PathBuf| {
        #[cfg(feature = "test-util")]
        crate::testing::before_look(path);
        project_path::find(path)
    })
});

/// The path of each project, if the folder there is allowed and still the one the daemon
/// resolved: same canonical spelling, same identity. They are checked side by side, within
/// [`FOLDER_CHECK_TIMEOUT`] in all; one that has not answered by then counts as
/// [`Rejection::Unresponsive`].
pub(crate) async fn verify_projects(
    projects: &[Project],
    rules: &FolderRules,
) -> Vec<Result<PathBuf, Rejection>> {
    let deadline = Instant::now() + FOLDER_CHECK_TIMEOUT;
    let looks: Vec<_> = projects
        .iter()
        .map(|project| begin(project, rules))
        .collect();
    let mut results = Vec::with_capacity(looks.len());
    for (project, look) in projects.iter().zip(looks) {
        results.push(match look {
            Ok(look) => look
                .until(deadline)
                .await
                .and_then(|found| compare(project, &found)),
            Err(reason) => Err(reason),
        });
    }
    results
}

fn begin(project: &Project, rules: &FolderRules) -> Result<Waiting<FolderIdentity>, Rejection> {
    // Policy first: a forbidden path is refused without touching the disk.
    project_path::check_allowed(&project.path, rules)?;
    Ok(FOLDERS.begin(project.path.clone()))
}

/// The project's path, if `found`, the folder there, is still the one that was chosen.
pub(crate) fn compare(project: &Project, found: &FolderIdentity) -> Result<PathBuf, Rejection> {
    if project.identity.matches(found) {
        Ok(project.path.clone())
    } else {
        Err(Rejection::Replaced)
    }
}

/// Drops what earlier looks that nobody waited for found out about `projects`: somebody just
/// chose these folders, so only how they are now counts.
pub(crate) fn forget(projects: &[Project]) {
    for project in projects {
        FOLDERS.forget(&project.path);
    }
}

/// Whether any of `missing` passes its check now. The first that does is enough, so one that
/// does not answer holds up nobody. What was found is left for the update of the shares that
/// follows.
pub(crate) async fn is_any_back(missing: Vec<Project>, rules: &FolderRules) -> bool {
    let deadline = Instant::now() + FOLDER_CHECK_TIMEOUT;
    let mut looks = JoinSet::new();
    for Project { path, identity, .. } in missing {
        if project_path::check_allowed(&path, rules).is_ok() {
            let is_chosen = move |found: &FolderIdentity| identity.matches(found);
            looks.spawn(FOLDERS.peek(path, deadline, is_chosen));
        }
    }
    while let Some(is_back) = looks.join_next().await {
        if is_back.unwrap_or(false) {
            return true;
        }
    }
    false
}

/// The shares whose folder is still a canonical directory, checked within
/// [`FOLDER_CHECK_TIMEOUT`]: the helper refuses a set naming a folder that was
/// removed or renamed on the Mac.
pub(crate) async fn still_valid(shares: &ShareSet) -> ShareSet {
    let deadline = Instant::now() + FOLDER_CHECK_TIMEOUT;
    let looks: Vec<_> = shares
        .0
        .iter()
        .map(|(key, dir)| {
            // The helper just refused one of them: how it was a moment ago is no help.
            FOLDERS.forget(&dir.host_path);
            (key, dir, FOLDERS.begin(dir.host_path.clone()))
        })
        .collect();
    let mut valid = ShareSet::default();
    for (key, dir, look) in looks {
        if look.until(deadline).await.is_ok() {
            valid.0.insert(key.clone(), dir.clone());
        }
    }
    valid
}

#[cfg(test)]
mod tests {
    use cm_vm::{ShareKey, SharedDir};

    use super::*;

    #[cfg(unix)]
    fn scratch() -> (tempfile::TempDir, PathBuf) {
        crate::project_path::tests::scratch_dir("folder-checks-")
    }

    #[cfg(windows)]
    fn scratch() -> (tempfile::TempDir, PathBuf) {
        let scratch = tempfile::tempdir().unwrap();
        let root = project_path::canonical_dir(scratch.path()).unwrap();
        (scratch, root)
    }

    #[tokio::test]
    async fn forgets_shares_whose_folder_is_gone() {
        let (_scratch, root) = scratch();
        std::fs::create_dir(root.join("kept")).unwrap();
        let dir = |path: PathBuf| SharedDir {
            host_path: path,
            read_only: false,
            conversations: None,
        };
        let shares = ShareSet(
            [
                (ShareKey::new("kept").unwrap(), dir(root.join("kept"))),
                (
                    ShareKey::new("gone").unwrap(),
                    dir(root.join("renamed-away")),
                ),
            ]
            .into_iter()
            .collect(),
        );
        let valid = still_valid(&shares).await;
        assert_eq!(valid.0.len(), 1);
        assert!(valid.0.contains_key(&ShareKey::new("kept").unwrap()));
    }

    #[tokio::test]
    async fn a_missing_project_is_back_only_as_the_folder_that_was_chosen() {
        let (_scratch, root) = scratch();
        let folder = root.join("app");
        std::fs::create_dir(&folder).unwrap();
        let project = Project {
            path: folder.clone(),
            read_only: false,
            identity: FolderIdentity::of(&folder).unwrap(),
        };
        let rules = FolderRules::default();
        let is_back = || is_any_back(vec![project.clone()], &rules);
        assert!(is_back().await);

        let away = root.join("away");
        std::fs::rename(&folder, &away).unwrap();
        forget(std::slice::from_ref(&project));
        assert!(!is_back().await);
        std::fs::create_dir(&folder).unwrap();
        assert!(!is_back().await, "another folder has its name");

        std::fs::remove_dir(&folder).unwrap();
        std::fs::rename(&away, &folder).unwrap();
        assert!(is_back().await);
        let verified = verify_projects(std::slice::from_ref(&project), &rules).await;
        assert!(matches!(verified.as_slice(), [Ok(path)] if *path == folder));
    }
}
