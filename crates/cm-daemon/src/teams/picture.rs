//! Role pictures: `<data>/teams/<team>/roles/<role>.png`, folders 0700 and files 0600. The
//! names come only from ids checked by `is_team_id` and `is_role_id`, so a path is never more
//! than these two levels. Blocking.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use cm_proto::{is_role_id, is_team_id};
use tempfile::NamedTempFile;

use crate::avatar::file::MAX_STORED_BYTES;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn checked(team: &str, role: Option<&str>) -> io::Result<()> {
    if is_team_id(team) && role.is_none_or(is_role_id) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a team or role id",
        ))
    }
}

fn roles_folder(root: &Path, team: &str) -> PathBuf {
    root.join(team).join("roles")
}

/// Writes the picture beside its final name; [`publish`] puts it in place, and dropping it
/// leaves the role's picture as it was.
pub(super) fn stage(root: &Path, team: &str, png: &[u8]) -> io::Result<NamedTempFile> {
    checked(team, None)?;
    let folder = roles_folder(root, team);
    cm_platform::create_private_dir(&folder).map_err(io::Error::other)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".role-")
        .suffix(".tmp")
        .tempfile_in(&folder)?;
    staged.write_all(png)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

pub(super) fn publish(
    staged: NamedTempFile,
    root: &Path,
    team: &str,
    role: &str,
) -> io::Result<()> {
    checked(team, Some(role))?;
    staged
        .persist(roles_folder(root, team).join(format!("{role}.png")))
        .map(drop)
        .map_err(|error| error.error)
}

/// The role's picture; `None` when there is none or what is there is no picture this daemon
/// could have written.
pub(super) fn read(root: &Path, team: &str, role: &str) -> io::Result<Option<Vec<u8>>> {
    checked(team, Some(role))?;
    let path = roles_folder(root, team).join(format!("{role}.png"));
    let file = match cm_platform::open_without_links(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_STORED_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STORED_BYTES || !bytes.starts_with(PNG_SIGNATURE) {
        tracing::warn!(
            team,
            role,
            bytes = bytes.len(),
            "a role's picture is not one this app wrote; it is ignored"
        );
        return Ok(None);
    }
    Ok(Some(bytes))
}

pub(super) fn remove_role(root: &Path, team: &str, role: &str) -> io::Result<()> {
    checked(team, Some(role))?;
    match std::fs::remove_file(roles_folder(root, team).join(format!("{role}.png"))) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(super) fn remove_team(root: &Path, team: &str) -> io::Result<()> {
    checked(team, None)?;
    match std::fs::remove_dir_all(root.join(team)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest of a picture";

    #[test]
    fn writes_reads_and_removes_a_role_picture() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(read(root.path(), "gaaaaa", "coding").unwrap(), None);
        let staged = stage(root.path(), "gaaaaa", PNG).unwrap();
        publish(staged, root.path(), "gaaaaa", "coding").unwrap();
        assert_eq!(
            read(root.path(), "gaaaaa", "coding").unwrap().as_deref(),
            Some(PNG)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            let folder = root.path().join("gaaaaa").join("roles");
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&folder.join("coding.png")), 0o600);
        }
        remove_role(root.path(), "gaaaaa", "coding").unwrap();
        remove_role(root.path(), "gaaaaa", "coding").unwrap();
        assert_eq!(read(root.path(), "gaaaaa", "coding").unwrap(), None);
        drop(stage(root.path(), "gaaaaa", PNG).unwrap());
        remove_team(root.path(), "gaaaaa").unwrap();
        assert!(!root.path().join("gaaaaa").exists());
        remove_team(root.path(), "gaaaaa").unwrap();
    }

    #[test]
    fn refuses_paths_that_are_not_ids() {
        let root = tempfile::tempdir().unwrap();
        assert!(stage(root.path(), "../../x", PNG).is_err());
        assert!(read(root.path(), "gaaaaa", "../../etc/passwd").is_err());
        assert!(remove_team(root.path(), "..").is_err());
        assert!(remove_role(root.path(), "gaaaaa", "r/../x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_link() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere.png");
        std::fs::write(&elsewhere, PNG).unwrap();
        let folder = root.path().join("gaaaaa").join("roles");
        std::fs::create_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.join("coding.png")).unwrap();
        assert!(read(root.path(), "gaaaaa", "coding").is_err());
    }
}
