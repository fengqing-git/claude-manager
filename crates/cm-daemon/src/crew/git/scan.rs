//! The worktrees Claude Manager names (`cm-…`) in a repository's `.claude/worktrees`, read from
//! files on this computer: no git runs, and nothing is followed.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::plain;
use crate::team::integration::commands::is_branch_name;

/// The name of a spare begins with this.
pub(super) const SPARE: &str = "cm-spare-";
/// Most entries looked at.
const MAX_ENTRIES: usize = 4000;
const MAX_NAME_BYTES: usize = 255;

/// One worktree folder.
#[derive(Debug, Clone)]
pub(in crate::crew) struct Managed {
    pub(in crate::crew) path: PathBuf,
    pub(in crate::crew) is_spare: bool,
    pub(in crate::crew) changed: Option<SystemTime>,
}

fn is_managed_name(name: &str) -> bool {
    name.starts_with("cm-")
        && name.len() <= MAX_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// The folders there, by name. Blocking.
pub(in crate::crew) fn managed(repository: &Path) -> Vec<Managed> {
    let mut folder = repository.to_owned();
    folder.extend([".claude", "worktrees"]);
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut found: Vec<Managed> = entries
        .take(MAX_ENTRIES)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !is_managed_name(&name) {
                return None;
            }
            let path = folder.join(&name);
            // A folder itself, in folders themselves.
            if !plain::is_plain(&path) {
                return None;
            }
            let about = std::fs::symlink_metadata(&path).ok()?;
            about.is_dir().then(|| Managed {
                is_spare: name.starts_with(SPARE),
                changed: about.modified().ok(),
                path,
            })
        })
        .collect();
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

/// The branch the worktree at `worktree` is on, as git's files say; none when it is on none or
/// they cannot be read. Blocking.
pub(in crate::crew) fn branch_on_disk(repository: &Path, worktree: &Path) -> Option<String> {
    let admin = admin_on_disk(repository, worktree)?;
    let head = plain::read(&admin.join("HEAD"))?;
    let branch = std::str::from_utf8(&head)
        .ok()?
        .trim()
        .strip_prefix("ref: refs/heads/")?;
    is_branch_name(branch).then(|| branch.to_owned())
}

/// Git's own folder for the worktree at `worktree`, in `repository`'s `.git/worktrees`, as the
/// worktree's `.git` names it; none when that is not a folder there. Blocking.
pub(super) fn admin_on_disk(repository: &Path, worktree: &Path) -> Option<PathBuf> {
    let link = plain::read(&worktree.join(".git"))?;
    let link = std::str::from_utf8(&link)
        .ok()?
        .strip_prefix("gitdir:")?
        .trim();
    // Only its name counts: where it points is the member's to write.
    let name = link.rsplit(['/', '\\']).next()?;
    if matches!(name, "" | "." | "..") || name.len() > MAX_NAME_BYTES {
        return None;
    }
    let mut admin = repository.to_owned();
    let mut is_folder = true;
    for level in [".git", "worktrees", name] {
        admin.push(level);
        is_folder &= std::fs::symlink_metadata(&admin).is_ok_and(|about| about.is_dir());
    }
    is_folder.then_some(admin)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn only_folders_claude_manager_names_are_listed_and_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        let folder = repository.join(".claude/worktrees");
        for name in ["cm-b-t0002", "cm-spare-1a2b", "other", ".cm-task-aside.x"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        std::fs::write(folder.join("cm-file"), "x").unwrap();
        std::os::unix::fs::symlink(&repository, folder.join("cm-link")).unwrap();
        let found: Vec<(String, bool)> = managed(&repository)
            .into_iter()
            .map(|each| {
                let name = each
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                (name, each.is_spare)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("cm-b-t0002".to_owned(), false),
                ("cm-spare-1a2b".to_owned(), true)
            ]
        );
    }

    #[test]
    fn a_branch_is_read_from_gits_own_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        let worktree = repository.join(".claude/worktrees/cm-a");
        let admin = repository.join(".git/worktrees/cm-a");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("HEAD"), "ref: refs/heads/cm/a\n").unwrap();
        // Where it points elsewhere, only its name counts.
        std::fs::write(worktree.join(".git"), "gitdir: /etc/cm-a\n").unwrap();
        assert_eq!(
            branch_on_disk(&repository, &worktree).as_deref(),
            Some("cm/a")
        );
        std::fs::write(admin.join("HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(branch_on_disk(&repository, &worktree), None);
        std::fs::write(worktree.join(".git"), "gitdir: ..\n").unwrap();
        assert_eq!(branch_on_disk(&repository, &worktree), None);
    }
}
