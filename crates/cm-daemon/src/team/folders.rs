//! Where a task may work: the shared folder a main account's session is in, and the git
//! repository around it. Linux chose the paths, so each is checked as written and again once
//! resolved. A helper account gets the folder as its task starts (`share`).

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_store::FolderRecord;

use crate::mcp::is_within;

/// The shared folder a session works in, and the repository it holds.
pub(super) struct Place<'a> {
    pub(super) folder: &'a FolderRecord,
    pub(super) repository: PathBuf,
}

/// The folder shared with `leader` that holds `cwd` (canonical), and the git repository
/// around `cwd` inside it. Blocking.
pub(super) fn place<'a>(
    cwd: &Path,
    folders: &'a [FolderRecord],
    leader: InstanceId,
) -> Result<Place<'a>, String> {
    let folder = shared_folder(cwd, folders, leader)
        .ok_or_else(|| format!("{} is not in a folder shared with this account", shown(cwd)))?;
    // Windows stores shared folders with the `\\?\` prefix; `cwd` comes without it.
    let root = plain(Path::new(&folder.folder.path));
    let cwd = plain(cwd);
    let repository = cwd
        .ancestors()
        .take_while(|ancestor| is_within(ancestor, &root))
        .find(|ancestor| std::fs::symlink_metadata(ancestor.join(".git")).is_ok())
        .ok_or_else(|| {
            format!(
                "{} is not in a git repository inside the shared folder {}",
                shown(&cwd),
                shown(&root)
            )
        })?;
    Ok(Place {
        folder,
        repository: repository.to_owned(),
    })
}

/// For a task of a team: the shared folder that holds `cwd`, which must lie in one of the
/// team's project folders (as written, and again once resolved), and the git repository
/// around it. Blocking.
pub(super) fn team_place<'a>(
    cwd: &Path,
    folders: &'a [FolderRecord],
    team_folders: &[String],
) -> Result<Place<'a>, String> {
    let refused = || format!("{} is not in one of the team's project folders", shown(cwd));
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
    Ok(Place {
        folder,
        repository: repository.to_owned(),
    })
}

pub(super) fn shared_folder<'a>(
    cwd: &Path,
    folders: &'a [FolderRecord],
    leader: InstanceId,
) -> Option<&'a FolderRecord> {
    let cwd = plain(cwd);
    folders
        .iter()
        .filter(|record| record.instances.contains(&leader))
        .find(|record| is_within(&cwd, &plain(Path::new(&record.folder.path))))
}

/// The shared folders that hold `cwd`, whoever they are shared with.
pub(super) fn folders_holding<'a>(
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
pub(super) fn can_write_at(cwd: &Path, folders: &[FolderRecord], account: InstanceId) -> bool {
    folders_holding(cwd, folders).any(|record| record.can_write(account))
}

/// The session's folder on this computer. Linux chose the path, so it must lie in a folder
/// shared with `leader` as written before anything opens it, and again once resolved; both
/// refusals read the same. Blocking.
pub(super) fn resolve_cwd(
    cwd: &Path,
    folders: &[FolderRecord],
    leader: InstanceId,
) -> Result<PathBuf, String> {
    let refused = || format!("{} is not in a folder shared with this account", shown(cwd));
    shared_folder(cwd, folders, leader).ok_or_else(refused)?;
    let resolved = canonical(cwd).ok_or_else(refused)?;
    shared_folder(&resolved, folders, leader).ok_or_else(refused)?;
    Ok(resolved)
}

/// An agent's worktree is made by git in the main account's Linux, so the main account must
/// be able to change the folder.
pub(super) fn check_leader_writes(folder: &FolderRecord, leader: InstanceId) -> Result<(), String> {
    if folder.can_write(leader) {
        Ok(())
    } else {
        Err(format!(
            "this account may only read {}, and git in its sandbox makes the worktree for an \
             agent on this computer; the user can let it change the folder in Claude Manager",
            shown(Path::new(&folder.folder.path))
        ))
    }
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
pub(super) fn shown(path: &Path) -> String {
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
        let leader = InstanceId::generate();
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
            instances: vec![leader],
            read_only: Vec::new(),
        }];
        let place = place(&shared.join("src"), &folders, leader).unwrap();
        assert_eq!(place.repository, shared);
    }
}
