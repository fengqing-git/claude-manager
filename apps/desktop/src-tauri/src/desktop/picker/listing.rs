//! The folders inside a folder of this computer, for the picker: folders only (a link counts
//! when it leads to one), hidden ones marked, at most [`MAX_ENTRIES`], each with whether the
//! account already sees it.

use std::path::Path;

use cm_proto::ApiError;
use serde::Serialize;

use super::{folder_error, resolve_folder, shown};
use crate::desktop::files::Shares;

const MAX_ENTRIES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Sharing {
    /// The account sees it: a shared folder or inside one.
    Shared,
    None,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HostListing {
    path: String,
    parent: Option<String>,
    sharing: Sharing,
    entries: Vec<HostEntry>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HostEntry {
    name: String,
    path: String,
    sharing: Sharing,
    hidden: bool,
}

/// Lists `path`; blocking.
pub(super) fn list(path: &str, shares: &Shares) -> Result<HostListing, ApiError> {
    let folder = resolve_folder(path)?;
    let folder_sharing = sharing(shares, &folder);
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in std::fs::read_dir(&folder).map_err(|error| folder_error(&error))? {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let is_folder = metadata.is_dir()
            || (metadata.file_type().is_symlink()
                && std::fs::metadata(entry.path()).is_ok_and(|target| target.is_dir()));
        if !is_folder {
            continue;
        }
        if entries.len() == MAX_ENTRIES {
            truncated = true;
            break;
        }
        let path = folder.join(&name);
        entries.push(HostEntry {
            hidden: is_hidden(&name, &metadata),
            sharing: if folder_sharing == Sharing::Shared {
                Sharing::Shared
            } else {
                sharing(shares, &path)
            },
            path: shown(&path),
            name,
        });
    }
    entries.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(HostListing {
        path: shown(&folder),
        parent: folder.parent().map(shown),
        sharing: folder_sharing,
        entries,
        truncated,
    })
}

pub(super) fn sharing(shares: &Shares, path: &Path) -> Sharing {
    if shares.contains(path) {
        Sharing::Shared
    } else {
        Sharing::None
    }
}

/// Hidden the way the system's file manager hides it.
fn is_hidden(name: &str, metadata: &std::fs::Metadata) -> bool {
    if name.starts_with('.') {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt as _;
        const UF_HIDDEN: u32 = 0x8000;
        if metadata.st_flags() & UF_HIDDEN != 0 {
            return true;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
        if metadata.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
            return true;
        }
    }
    let _ = metadata;
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::files::tests::shares;

    #[test]
    fn lists_folders_only_sorted_with_hidden_ones_marked() {
        let root = tempfile::tempdir().unwrap();
        for name in ["beta", "Alpha", ".git", "gamma"] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        std::fs::write(root.path().join("file.txt"), b"x").unwrap();
        let listing = list(root.path().to_str().unwrap(), &Shares::default()).unwrap();
        let names: Vec<&str> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, [".git", "Alpha", "beta", "gamma"]);
        assert!(listing.entries[0].hidden);
        assert!(!listing.entries[1].hidden);
        assert_eq!(listing.sharing, Sharing::None);
        assert!(listing.parent.is_some());
    }

    #[test]
    fn marks_what_the_account_already_sees() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("shared/inner")).unwrap();
        std::fs::create_dir(root.path().join("private")).unwrap();
        let shares = shares(&[&root.path().join("shared")]);
        let top = list(root.path().to_str().unwrap(), &shares).unwrap();
        let by_name = |name: &str| top.entries.iter().find(|entry| entry.name == name).unwrap();
        assert_eq!(by_name("shared").sharing, Sharing::Shared);
        assert_eq!(by_name("private").sharing, Sharing::None);
        let inside = list(root.path().join("shared").to_str().unwrap(), &shares).unwrap();
        assert_eq!(inside.sharing, Sharing::Shared);
        assert_eq!(inside.entries[0].sharing, Sharing::Shared);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_a_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("real")).unwrap();
        std::os::unix::fs::symlink(root.path().join("real"), root.path().join("link")).unwrap();
        std::os::unix::fs::symlink(root.path().join("nowhere"), root.path().join("dangling"))
            .unwrap();
        let listing = list(root.path().to_str().unwrap(), &Shares::default()).unwrap();
        let names: Vec<&str> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["link", "real"]);
    }

    #[test]
    fn refuses_what_is_not_an_absolute_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("file.txt"), b"x").unwrap();
        let file = root.path().join("file.txt");
        assert_eq!(
            list(file.to_str().unwrap(), &Shares::default())
                .unwrap_err()
                .code,
            cm_proto::ErrorCode::NotADirectory
        );
        assert_eq!(
            list(
                root.path().join("gone").to_str().unwrap(),
                &Shares::default()
            )
            .unwrap_err()
            .code,
            cm_proto::ErrorCode::FolderMissing
        );
        assert!(list("relative/folder", &Shares::default()).is_err());
    }
}
