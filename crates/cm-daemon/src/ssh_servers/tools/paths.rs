//! Where a Linux path of a transfer really is. In a folder shared with the account it is a
//! file on this computer, read and written here without going through the VM; anywhere else
//! only Linux has it. Linux chose the path, so a shared one is checked as written and again
//! once resolved, and writes need a folder the account may change. Claude Manager's own
//! folders stay out of reach even inside a shared folder, as Linux doesn't see them there.

use std::path::{Component, Path, PathBuf};

use cm_model::InstanceId;
use cm_platform::FolderRules;
use cm_store::FolderRecord;

use crate::mcp::is_within;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// On this computer, resolved and inside a folder shared with the account.
    Shared(PathBuf),
    /// Only in the account's Linux; Linux resolves it.
    Linux(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

/// `path` as an absolute Linux path: relative ones start at the session's folder `cwd`.
/// `.` and `..` are resolved by name.
pub(crate) fn absolute(path: &str, cwd: &str) -> Result<String, String> {
    if path.starts_with('~') {
        return Err(
            "give Linux paths as absolute paths or relative to your working folder; ~ is not expanded"
                .into(),
        );
    }
    let joined = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("{}/{path}", cwd.trim_end_matches('/'))
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

/// Where `guest` (absolute, from [`absolute`]) is. Blocking.
pub(crate) fn classify(
    guest: &str,
    folders: &[FolderRecord],
    rules: &FolderRules,
    instance: InstanceId,
    access: Access,
) -> Result<Place, String> {
    let Some(host) = cm_instance::host_path(guest) else {
        return Ok(Place::Linux(guest.to_owned()));
    };
    let Some(folder) = containing(&host, folders, instance) else {
        return Ok(Place::Linux(guest.to_owned()));
    };
    let outside = || {
        format!(
            "{guest} leads outside the shared folder through a symbolic link; give the path it points to"
        )
    };
    match access {
        Access::Read => {
            let missing = || format!("{guest} does not exist");
            let resolved = canonical(&host).map_err(|_| missing())?;
            containing(&resolved, folders, instance).ok_or_else(outside)?;
            if rules.protected_holding(&resolved).is_some() {
                return Err(missing());
            }
            Ok(Place::Shared(resolved))
        }
        Access::Write => {
            if !folder.can_write(instance) {
                return Err(format!(
                    "{guest} is in a shared folder this account may only read; the user can let it change the folder in Claude Manager"
                ));
            }
            let existing = host
                .ancestors()
                .find(|ancestor| std::fs::symlink_metadata(ancestor).is_ok())
                .ok_or_else(outside)?;
            let rest = host.strip_prefix(existing).map_err(|_| outside())?;
            if rest
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            {
                return Err(outside());
            }
            let resolved = canonical(existing).map_err(|_| outside())?.join(rest);
            let folder = containing(&resolved, folders, instance).ok_or_else(outside)?;
            if !folder.can_write(instance) {
                return Err(outside());
            }
            if rules.protected_holding(&resolved).is_some() {
                return Err(format!(
                    "{guest} is in one of Claude Manager's own folders, which Linux can't use"
                ));
            }
            Ok(Place::Shared(resolved))
        }
    }
}

/// The innermost folder shared with `instance` that holds `path`.
fn containing<'a>(
    path: &Path,
    folders: &'a [FolderRecord],
    instance: InstanceId,
) -> Option<&'a FolderRecord> {
    let path = plain(path);
    folders
        .iter()
        .filter(|record| record.instances.contains(&instance))
        .filter(|record| is_within(&path, &plain(Path::new(&record.folder.path))))
        .max_by_key(|record| record.folder.path.len())
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|resolved| plain(&resolved))
}

/// Without Windows' `\\?\` prefix, which the system adds to the paths it resolves.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use cm_model::{Folder, FolderId, FolderIdentity};
    use jiff::Timestamp;

    use super::*;

    fn shared(path: &Path, instances: Vec<InstanceId>, read_only: Vec<InstanceId>) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.to_str().unwrap().to_owned(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 2,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances,
            read_only,
        }
    }

    fn no_rules() -> FolderRules {
        FolderRules::new(PathBuf::new(), [])
    }

    #[test]
    fn claude_managers_own_folders_stay_out_of_reach_inside_a_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let own = home.join("Library/App");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("state.db"), "x").unwrap();
        std::fs::write(home.join("notes"), "x").unwrap();
        let account = InstanceId::generate();
        let folders = [shared(&home, vec![account], Vec::new())];
        let rules = FolderRules::new(PathBuf::new(), [own.clone()]);
        let file = format!("{}/state.db", own.display());
        let error = classify(&file, &folders, &rules, account, Access::Read).unwrap_err();
        assert!(error.contains("does not exist"), "{error}");
        let upper = format!("{}/LIBRARY/app/state.db", home.display());
        assert!(classify(&upper, &folders, &rules, account, Access::Read).is_err());
        let new = format!("{}/new", own.display());
        assert!(classify(&new, &folders, &rules, account, Access::Write).is_err());
        let notes = format!("{}/notes", home.display());
        assert_eq!(
            classify(&notes, &folders, &rules, account, Access::Read).unwrap(),
            Place::Shared(home.join("notes"))
        );
    }

    #[test]
    fn relative_paths_start_at_the_working_folder() {
        assert_eq!(
            absolute("src/a.rs", "/work/app").unwrap(),
            "/work/app/src/a.rs"
        );
        assert_eq!(absolute("../b", "/work/app/").unwrap(), "/work/b");
        assert_eq!(absolute("/etc/./hosts", "/x").unwrap(), "/etc/hosts");
        assert_eq!(absolute("../../..", "/a").unwrap(), "/");
        assert!(absolute("~/x", "/a").is_err());
    }

    #[test]
    fn shared_paths_are_files_here_and_private_ones_stay_in_linux() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let folder = root.join("project");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src/a.rs"), "x").unwrap();
        let (account, other) = (InstanceId::generate(), InstanceId::generate());
        let folders = [shared(&folder, vec![account], Vec::new())];
        let rules = no_rules();
        let file = format!("{}/src/a.rs", folder.display());
        assert_eq!(
            classify(&file, &folders, &rules, account, Access::Read).unwrap(),
            Place::Shared(folder.join("src/a.rs"))
        );
        assert_eq!(
            classify(&file, &folders, &rules, other, Access::Read).unwrap(),
            Place::Linux(file.clone()),
            "not shared with this account: only its Linux has the path"
        );
        assert_eq!(
            classify("/home/claude/x", &folders, &rules, account, Access::Write).unwrap(),
            Place::Linux("/home/claude/x".to_owned())
        );
        let missing = format!("{}/src/missing.rs", folder.display());
        assert!(classify(&missing, &folders, &rules, account, Access::Read).is_err());
        assert_eq!(
            classify(
                &format!("{}/new/dir/f", folder.display()),
                &folders,
                &rules,
                account,
                Access::Write
            )
            .unwrap(),
            Place::Shared(folder.join("new/dir/f"))
        );
    }

    #[test]
    fn read_only_folders_take_no_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let account = InstanceId::generate();
        let folders = [shared(&folder, vec![account], vec![account])];
        let rules = no_rules();
        let target = format!("{}/out", folder.display());
        let error = classify(&target, &folders, &rules, account, Access::Write).unwrap_err();
        assert!(error.contains("may only read"), "{error}");
        std::fs::write(folder.join("in"), "x").unwrap();
        assert!(
            classify(
                &format!("{}/in", folder.display()),
                &folders,
                &rules,
                account,
                Access::Read
            )
            .is_ok()
        );
    }

    #[test]
    fn symbolic_links_out_of_the_folder_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let folder = root.join("shared");
        let private = root.join("private");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(&private, folder.join("link")).unwrap();
        let account = InstanceId::generate();
        let folders = [shared(&folder, vec![account], Vec::new())];
        let rules = no_rules();
        let through = format!("{}/link/secret", folder.display());
        assert!(classify(&through, &folders, &rules, account, Access::Read).is_err());
        let into = format!("{}/link/new", folder.display());
        assert!(classify(&into, &folders, &rules, account, Access::Write).is_err());
    }
}
