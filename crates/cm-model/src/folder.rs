use jiff::Timestamp;

use crate::id::FolderId;

/// The most folders that can be shared at once.
pub const MAX_FOLDERS: usize = 64;

/// Linux's own folders in an account's VM. On the Mac a shared folder is bound inside Linux
/// at its own path, so it must not cover one of these: the system folders, `/home` and
/// `/root` (the users' homes), `/mnt/cm` (where the shared folders arrive) and
/// `/mnt/cm-host` (Windows' shared drives). Checked by the daemon (`cm_platform::FolderRules`)
/// and by cm-instance, the last check before Linux sees a folder.
pub const LINUX_RESERVED_PATHS: &[&str] = &[
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/home",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/mnt/cm",
    "/mnt/cm-host",
    "/proc",
    "/root",
    "/run",
    "/sbin",
    "/srv",
    "/sys",
    "/tmp",
    "/usr",
    "/var",
];

/// The folder of Linux's own that a folder bound at `path` would cover: `/` for the root, else
/// the entry of [`LINUX_RESERVED_PATHS`] that `path` is, lies inside, or contains. Whole names
/// compare exactly, as Linux compares them.
pub fn covered_linux_path(path: &str) -> Option<&'static str> {
    if path.trim_end_matches('/').is_empty() {
        return Some("/");
    }
    let names = components(path);
    LINUX_RESERVED_PATHS.iter().copied().find(|reserved| {
        let reserved = components(reserved);
        names.starts_with(&reserved) || reserved.starts_with(&names)
    })
}

fn components(path: &str) -> Vec<&str> {
    path.split('/').filter(|name| !name.is_empty()).collect()
}

/// A Mac folder the user allowed accounts to see. Which accounts may see it is stored
/// separately as folder access pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    /// Canonical absolute path, in the exact spelling the file system reports.
    pub path: String,
    pub identity: FolderIdentity,
    pub created_at: Timestamp,
}

/// Detects a folder being replaced by another one at the same path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderIdentity {
    /// Inode number.
    pub file_id: u64,
    /// Creation time in nanoseconds since the Unix epoch.
    pub birth_ns: i64,
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn reserved_paths_are_distinct_absolute_paths() {
        let mut seen = HashSet::new();
        for path in LINUX_RESERVED_PATHS {
            assert!(path.starts_with('/') && !path.ends_with('/'), "{path}");
            assert!(seen.insert(*path), "{path} is listed twice");
        }
    }

    #[test]
    fn finds_the_linux_folder_a_path_would_cover() {
        let cases: &[(&str, Option<&str>)] = &[
            ("/", Some("/")),
            ("/usr", Some("/usr")),
            ("/usr/local/src", Some("/usr")),
            ("/bin", Some("/bin")),
            ("/dev/disk1", Some("/dev")),
            ("/home/zoe", Some("/home")),
            ("/mnt", Some("/mnt/cm")),
            ("/mnt/cm/p-1", Some("/mnt/cm")),
            ("/mnt/cm-host/c", Some("/mnt/cm-host")),
            ("/tmp", Some("/tmp")),
            ("/Users/me", None),
            ("/Users", None),
            ("/Volumes/Work", None),
            ("/Applications", None),
            ("/opt/homebrew", None),
            ("/private/tmp", None),
            ("/private/etc", None),
            ("/System/Volumes/Data/home", None),
            ("/usrlocal", None),
            ("/mnt/cmx", None),
            ("/mnt/other", None),
            ("/USR", None),
        ];
        for (path, expected) in cases {
            assert_eq!(covered_linux_path(path), *expected, "{path}");
        }
    }
}
