//! The folders inside a Linux folder, for the picker to browse: folders only (a link counts
//! when it leads to one), plain UTF-8 names, in the order a person expects. Blocks; runs off
//! the Wayland loop.

use std::cmp::Ordering;
use std::io::ErrorKind;
use std::path::Path;

use cm_desktop_wire::{ListingError, MAX_LISTING_ENTRIES, is_absolute_clean, is_file_name};

/// Entries read from one folder at most; a folder with more is listed in part.
const MAX_SCANNED: usize = 16 * MAX_LISTING_ENTRIES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The folder with links resolved; `/` for the root.
    pub path: String,
    pub entries: Vec<String>,
    pub truncated: bool,
}

pub(crate) fn list(path: &str) -> Result<Listing, ListingError> {
    let real = std::fs::canonicalize(path).map_err(|error| reason(&error))?;
    let real = real.to_str().ok_or(ListingError::Failed)?;
    if real != "/" && !is_absolute_clean(real) {
        return Err(ListingError::Failed);
    }
    if !Path::new(real).is_dir() {
        return Err(ListingError::NotFolder);
    }
    let mut names = Vec::new();
    let mut is_cut = false;
    for (index, entry) in std::fs::read_dir(real)
        .map_err(|error| reason(&error))?
        .enumerate()
    {
        if index >= MAX_SCANNED {
            is_cut = true;
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_file_name(&name) {
            continue;
        }
        let is_folder = match entry.file_type() {
            Ok(kind) if kind.is_dir() => true,
            Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
            _ => false,
        };
        if is_folder {
            names.push(name);
        }
    }
    let (entries, is_over) = sorted(names, MAX_LISTING_ENTRIES);
    Ok(Listing {
        path: real.to_owned(),
        entries,
        truncated: is_cut || is_over,
    })
}

fn reason(error: &std::io::Error) -> ListingError {
    match error.kind() {
        ErrorKind::NotFound => ListingError::Missing,
        ErrorKind::PermissionDenied => ListingError::Denied,
        ErrorKind::NotADirectory => ListingError::NotFolder,
        _ => ListingError::Failed,
    }
}

/// The first `limit` names in natural order, and whether any were left out.
fn sorted(mut names: Vec<String>, limit: usize) -> (Vec<String>, bool) {
    names.sort_by(|a, b| natural(a, b));
    let is_over = names.len() > limit;
    names.truncate(limit);
    (names, is_over)
}

/// Case-insensitive, with runs of digits compared as numbers (`2` before `10`); ties fall
/// back to the plain bytes so the order is total.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    while let (Some(&x), Some(&y)) = (left.peek(), right.peek()) {
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let first = digits(&mut left);
            let second = digits(&mut right);
            let (first, second) = (
                first.trim_start_matches('0'),
                second.trim_start_matches('0'),
            );
            first
                .len()
                .cmp(&second.len())
                .then_with(|| first.cmp(second))
        } else {
            left.next();
            right.next();
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.count().cmp(&right.count()).then_with(|| a.cmp(b))
}

fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut run = String::new();
    while let Some(&c) = chars.peek() {
        if !c.is_ascii_digit() {
            break;
        }
        run.push(c);
        chars.next();
    }
    run
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn orders_names_as_a_person_would() {
        let (entries, is_over) = sorted(
            names(&[
                "b", "Apple", "file10", "file2", "apple", "Zebra", "file02", "專案", "_x",
            ]),
            100,
        );
        assert_eq!(
            entries,
            names(&[
                "_x", "Apple", "apple", "b", "file02", "file2", "file10", "Zebra", "專案"
            ])
        );
        assert!(!is_over);
    }

    #[test]
    fn keeps_at_most_the_limit() {
        let (entries, is_over) = sorted(names(&["c", "a", "b"]), 2);
        assert_eq!(entries, names(&["a", "b"]));
        assert!(is_over);
    }

    #[test]
    fn lists_folders_and_links_to_folders_only() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        for folder in ["beta", "Alpha", "gamma 10", "gamma 9", ".hidden"] {
            std::fs::create_dir(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("file.txt"), b"x").unwrap();
        std::os::unix::fs::symlink(root.join("beta"), root.join("link")).unwrap();
        std::os::unix::fs::symlink(root.join("file.txt"), root.join("file-link")).unwrap();
        std::os::unix::fs::symlink(root.join("gone"), root.join("dangling")).unwrap();
        let listing = list(root.to_str().unwrap()).unwrap();
        assert_eq!(
            listing.entries,
            names(&[".hidden", "Alpha", "beta", "gamma 9", "gamma 10", "link"])
        );
        assert!(!listing.truncated);
        assert_eq!(
            listing.path,
            root.canonicalize().unwrap().to_str().unwrap(),
            "links in the path are resolved"
        );
    }

    #[test]
    fn says_why_a_folder_cannot_be_listed() {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(list(file.to_str().unwrap()), Err(ListingError::NotFolder));
        let missing = scratch.path().join("missing");
        assert_eq!(list(missing.to_str().unwrap()), Err(ListingError::Missing));
        let root = list("/").unwrap();
        assert_eq!(root.path, "/");
        assert!(!root.entries.is_empty(), "{root:?}");
    }

    #[test]
    fn a_folder_it_may_not_read_is_denied() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = tempfile::tempdir().unwrap();
        let locked = scratch.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = list(locked.to_str().unwrap());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            result,
            Err(ListingError::Denied),
            "run the tests as a user, not root"
        );
    }
}
