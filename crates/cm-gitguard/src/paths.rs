//! Comparing paths without touching the disk. Macs usually format disks case-insensitively,
//! so names are compared that way: it errs towards treating more paths as inside a folder,
//! which only ever means guarding more.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// Resolves `.` and `..` in an absolute path without following links.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => result.push(part),
            Component::ParentDir => {
                result.pop();
            }
            Component::Prefix(prefix) => result.push(prefix.as_os_str()),
            Component::RootDir => result.push(std::path::MAIN_SEPARATOR_STR),
            Component::CurDir => {}
        }
    }
    result
}

pub(crate) fn same_name(first: &OsStr, second: &OsStr) -> bool {
    first
        .as_encoded_bytes()
        .eq_ignore_ascii_case(second.as_encoded_bytes())
}

fn same_prefix(first: std::path::Prefix<'_>, second: std::path::Prefix<'_>) -> bool {
    use std::path::Prefix::{Disk, VerbatimDisk};
    match (first, second) {
        (Disk(a) | VerbatimDisk(a), Disk(b) | VerbatimDisk(b)) => a.eq_ignore_ascii_case(&b),
        _ => first == second,
    }
}

/// The parts of `path` below `root`, or `None` when it is not inside (or is `root` itself,
/// which gives an empty list).
pub(crate) fn below<'a>(path: &'a Path, root: &Path) -> Option<Vec<&'a OsStr>> {
    let mut parts = path.components();
    for expected in root.components() {
        match (expected, parts.next()?) {
            (Component::Normal(want), Component::Normal(have)) if same_name(want, have) => {}
            (Component::RootDir, Component::RootDir) => {}
            (Component::Prefix(want), Component::Prefix(have))
                if same_prefix(want.kind(), have.kind()) => {}
            _ => return None,
        }
    }
    parts
        .map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect()
}

/// Whether `path` is `root` or inside it, after resolving `.` and `..`.
pub(crate) fn is_inside(path: &Path, root: &Path) -> bool {
    below(&normalize(path), root).is_some()
}

pub(crate) fn file_name_is(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|actual| same_name(actual, OsStr::new(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dots_without_leaving_the_root() {
        assert_eq!(normalize(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
        assert_eq!(normalize(Path::new("/../../x")), PathBuf::from("/x"));
    }

    #[test]
    fn tells_inside_from_outside_by_whole_names_ignoring_case() {
        let root = Path::new("/Users/me/Dev");
        assert!(is_inside(Path::new("/Users/me/Dev/app/.git"), root));
        assert!(is_inside(Path::new("/users/ME/dev/app"), root));
        assert!(is_inside(root, root));
        assert!(!is_inside(Path::new("/Users/me/Dev2/app"), root));
        assert!(!is_inside(Path::new("/Users/me/Dev/../x"), root));
        assert_eq!(
            below(Path::new("/Users/me/Dev/a/b"), root),
            Some(vec![OsStr::new("a"), OsStr::new("b")])
        );
    }
    #[test]
    #[cfg(windows)]
    fn drive_and_verbatim_prefixes_are_equivalent_but_other_drives_are_not() {
        let root = Path::new("C:/Users/test");
        assert!(is_inside(Path::new(r"\\?\C:\Users\test\repo"), root));
        assert!(!is_inside(Path::new("D:/Users/test/repo"), root));
        assert_eq!(
            normalize(Path::new("C:/../../repo")),
            PathBuf::from("C:/repo")
        );
    }
}
