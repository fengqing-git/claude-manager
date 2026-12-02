//! Where a task may work: a project's folder inside a shared one, and the git repository around
//! it. Paths are checked as written and again once resolved.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_store::FolderRecord;

use crate::mcp::is_within;

/// The git repository around `cwd`, which must lie in one of the project's folders (as written,
/// and again once resolved) inside a shared folder. Blocking.
pub(crate) fn team_place(
    cwd: &Path,
    folders: &[FolderRecord],
    team_folders: &[String],
) -> Result<PathBuf, String> {
    let refused = || format!("{} is not in one of the project's folders", shown(cwd));
    let in_team = |path: &Path| {
        team_folders
            .iter()
            .any(|folder| is_within(&plain(path), &plain(Path::new(folder))))
    };
    if !in_team(cwd) {
        return Err(refused());
    }
    let resolved = canonical(cwd).ok_or_else(refused)?;
    if !in_team(&resolved) {
        return Err(refused());
    }
    let folder = folders
        .iter()
        .find(|record| is_within(&resolved, &plain(Path::new(&record.folder.path))))
        .ok_or_else(|| format!("{} is not in a shared folder", shown(&resolved)))?;
    let root = plain(Path::new(&folder.folder.path));
    let repository = resolved
        .ancestors()
        .take_while(|ancestor| is_within(ancestor, &root))
        .find(|ancestor| std::fs::symlink_metadata(ancestor.join(".git")).is_ok())
        .ok_or_else(|| {
            format!(
                "{} is not in a git repository inside the shared folder {}",
                shown(&resolved),
                shown(&root)
            )
        })?;
    Ok(repository.to_owned())
}

/// The shared folders that hold `cwd`, whoever they are shared with.
pub(crate) fn folders_holding<'a>(
    cwd: &Path,
    folders: &'a [FolderRecord],
) -> impl Iterator<Item = &'a FolderRecord> {
    let cwd = plain(cwd);
    folders
        .iter()
        .filter(move |record| is_within(&cwd, &plain(Path::new(&record.folder.path))))
}

/// Whether `account` may change `cwd`: a folder that holds it is shared with it, not only to
/// read.
pub(crate) fn can_write_at(cwd: &Path, folders: &[FolderRecord], account: InstanceId) -> bool {
    folders_holding(cwd, folders).any(|record| record.can_write(account))
}

/// The folder's path as this computer spells it, the way shared folders are stored.
/// Blocking.
fn canonical(path: &Path) -> Option<PathBuf> {
    cm_platform::inspect_folder(path)
        .ok()
        .map(|info| plain(Path::new(&info.path)))
}

/// Without Windows' `\\?\` prefix, which the system adds to the paths it resolves.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

/// A path as Linux sees it.
pub(crate) fn shown(path: &Path) -> String {
    cm_instance::guest_path(path).unwrap_or_else(|| path.display().to_string())
}

#[cfg(all(test, windows))]
mod windows_tests {
    use cm_model::{Folder, FolderId, FolderIdentity};
    use jiff::Timestamp;

    use super::*;

    /// Windows stores shared folders as the system resolves them, with `\\?\`; the session's
    /// folder arrives without it. The repository must still be found inside the folder.
    #[test]
    fn finds_the_repository_in_a_folder_stored_with_the_verbatim_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let shared = plain(&dir.path().canonicalize().unwrap()).join("repo");
        std::fs::create_dir_all(shared.join(".git")).unwrap();
        std::fs::create_dir_all(shared.join("src")).unwrap();
        let folders = [FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: format!(r"\\?\{}", shared.display()),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 2,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: vec![InstanceId::generate()],
            read_only: Vec::new(),
        }];
        let of_project = [shared.display().to_string()];
        let repository = team_place(&shared.join("src"), &folders, &of_project).unwrap();
        assert_eq!(repository, shared);
    }
}
