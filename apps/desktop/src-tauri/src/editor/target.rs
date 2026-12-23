//! Where a path really leads, and whether that is still inside a folder the account sees.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    File,
    Folder,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Target {
    /// Every link resolved; Windows' `\\?\` dropped.
    pub(super) path: PathBuf,
    pub(super) kind: Kind,
}

#[derive(Debug)]
pub(super) enum Refusal {
    NotShared,
    Missing,
    /// A device, socket or pipe.
    NotFileOrFolder,
    AccessDenied {
        /// The shared folder the path is in, as the daemon names it.
        folder: PathBuf,
    },
    Unreadable(io::Error),
}

/// The shared folder `path` is in, by its text alone.
pub(super) fn folder_of<'a>(path: &Path, roots: &'a [PathBuf]) -> Option<&'a Path> {
    roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
        .map(PathBuf::as_path)
}

/// Resolves `path`, a host path whose links are not yet resolved, against `roots`, the folders
/// the account sees. A path outside them is refused before anything on disk is looked at, and
/// only a path whose existing part is still inside one can be "missing", so the answer never
/// tells whether something exists elsewhere. Blocking.
pub(super) fn resolve(path: &Path, roots: &[PathBuf]) -> Result<Target, Refusal> {
    // Linux sees a shared folder at the daemon's path; anything else it names is its own file.
    let folder = folder_of(path, roots).ok_or(Refusal::NotShared)?;
    let refusal = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Refusal::Missing,
        io::ErrorKind::PermissionDenied => Refusal::AccessDenied {
            folder: folder.to_owned(),
        },
        _ => Refusal::Unreadable(error),
    };
    let real_folder = fs::canonicalize(folder).map_err(refusal)?;
    let real_roots: Vec<PathBuf> = roots
        .iter()
        .filter(|root| root.as_path() != folder)
        .filter_map(|root| fs::canonicalize(root).ok())
        .chain(std::iter::once(real_folder))
        .collect();
    let is_shared = |real: &Path| real_roots.iter().any(|root| real.starts_with(root));
    let real = match fs::canonicalize(path) {
        Ok(real) if is_shared(&real) => real,
        Ok(_) => return Err(Refusal::NotShared),
        Err(error) => {
            // The first part that does not resolve decides, below the deepest part that does
            // (`folder` at the latest). A link there may lead anywhere, so only a part that is
            // absent from a shared folder counts as missing.
            let mut child = path;
            for ancestor in path.ancestors().skip(1) {
                if let Ok(real) = fs::canonicalize(ancestor) {
                    let is_link = fs::symlink_metadata(child)
                        .is_ok_and(|metadata| metadata.file_type().is_symlink());
                    return Err(if is_shared(&real) && !is_link {
                        refusal(error)
                    } else {
                        Refusal::NotShared
                    });
                }
                child = ancestor;
            }
            return Err(Refusal::NotShared);
        }
    };
    let metadata = fs::metadata(&real).map_err(refusal)?;
    let kind = if metadata.is_file() {
        Kind::File
    } else if metadata.is_dir() {
        Kind::Folder
    } else {
        return Err(Refusal::NotFileOrFolder);
    };
    Ok(Target {
        path: cm_platform::without_verbatim_prefix(&real),
        kind,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;
    use tempfile::TempDir;

    use super::*;

    /// A shared folder and an outside one, side by side.
    struct Disk {
        _base: TempDir,
        shared: PathBuf,
        outside: PathBuf,
    }

    impl Disk {
        fn new() -> Self {
            let base = tempfile::tempdir().unwrap();
            let real = fs::canonicalize(base.path()).unwrap();
            let shared = real.join("shared");
            let outside = real.join("outside");
            fs::create_dir_all(shared.join("src")).unwrap();
            fs::create_dir_all(&outside).unwrap();
            fs::write(shared.join("src/main.rs"), "fn main() {}\n").unwrap();
            fs::write(outside.join("secret.txt"), "secret\n").unwrap();
            Self {
                _base: base,
                shared,
                outside,
            }
        }

        fn roots(&self) -> Vec<PathBuf> {
            vec![self.shared.clone()]
        }
    }

    fn refusal(outcome: Result<Target, Refusal>) -> String {
        match outcome {
            Ok(target) => format!("opened {target:?}"),
            Err(refusal) => format!("{refusal:?}"),
        }
    }

    #[test]
    fn opens_files_and_folders_inside_a_shared_folder() {
        let disk = Disk::new();
        let file = disk.shared.join("src/main.rs");
        assert_eq!(
            resolve(&file, &disk.roots()).unwrap(),
            Target {
                path: file,
                kind: Kind::File
            }
        );
        for folder in [disk.shared.join("src"), disk.shared.clone()] {
            assert_eq!(resolve(&folder, &disk.roots()).unwrap().kind, Kind::Folder);
        }
    }

    #[test]
    fn refuses_paths_outside_every_shared_folder() {
        let disk = Disk::new();
        for path in [
            disk.outside.join("secret.txt"),
            disk.outside.join("missing.txt"),
            disk.outside.clone(),
        ] {
            assert_eq!(
                refusal(resolve(&path, &disk.roots())),
                "NotShared",
                "{path:?}"
            );
        }
        assert_eq!(
            refusal(resolve(&disk.shared.join("src/main.rs"), &[])),
            "NotShared"
        );
    }

    #[test]
    fn compares_whole_components_not_text() {
        let disk = Disk::new();
        let sibling = disk.shared.with_file_name("shared-old");
        fs::create_dir_all(&sibling).unwrap();
        fs::write(sibling.join("a.txt"), "a\n").unwrap();
        assert_eq!(
            refusal(resolve(&sibling.join("a.txt"), &disk.roots())),
            "NotShared"
        );
    }

    #[test]
    fn missing_paths_inside_a_shared_folder_are_missing() {
        let disk = Disk::new();
        for path in [
            disk.shared.join("missing.md"),
            disk.shared.join("missing/deeper.md"),
            disk.shared.join("src/main.rs/not-a-folder"),
        ] {
            assert_eq!(
                refusal(resolve(&path, &disk.roots())),
                "Missing",
                "{path:?}"
            );
        }
    }

    #[test]
    fn another_accounts_folder_is_not_shared() {
        let disk = Disk::new();
        // The outside folder is shared too, with someone else: `roots` never lists it.
        let theirs = disk.outside.join("secret.txt");
        assert_eq!(refusal(resolve(&theirs, &disk.roots())), "NotShared");
        let both = vec![disk.shared.clone(), disk.outside.clone()];
        assert_eq!(resolve(&theirs, &both).unwrap().kind, Kind::File);
    }

    #[cfg(unix)]
    #[test]
    fn links_that_lead_out_of_the_folder_are_not_shared() {
        use std::os::unix::fs::symlink;

        let disk = Disk::new();
        symlink(
            disk.outside.join("secret.txt"),
            disk.shared.join("file-link"),
        )
        .unwrap();
        symlink(&disk.outside, disk.shared.join("folder-link")).unwrap();
        symlink(disk.outside.join("gone"), disk.shared.join("dangling")).unwrap();
        for path in [
            disk.shared.join("file-link"),
            disk.shared.join("folder-link"),
            disk.shared.join("folder-link/secret.txt"),
            // Whether something exists out there stays unknown either way.
            disk.shared.join("folder-link/missing.txt"),
            disk.shared.join("dangling"),
            disk.shared.join("dangling/deeper.txt"),
        ] {
            assert_eq!(
                refusal(resolve(&path, &disk.roots())),
                "NotShared",
                "{path:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_inside_the_folder_open_their_target() {
        use std::os::unix::fs::symlink;

        let disk = Disk::new();
        symlink("src/main.rs", disk.shared.join("entry")).unwrap();
        let target = resolve(&disk.shared.join("entry"), &disk.roots()).unwrap();
        assert_eq!(target.path, disk.shared.join("src/main.rs"));
    }

    #[cfg(unix)]
    #[test]
    fn a_shared_folder_named_through_a_link_still_counts() {
        use std::os::unix::fs::symlink;

        let disk = Disk::new();
        let alias = disk.outside.join("alias");
        symlink(&disk.shared, &alias).unwrap();
        let target = resolve(&alias.join("src/main.rs"), std::slice::from_ref(&alias)).unwrap();
        assert_eq!(target.path, disk.shared.join("src/main.rs"));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_anything_but_files_and_folders() {
        let disk = Disk::new();
        let socket = disk.shared.join("s");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(refusal(resolve(&socket, &disk.roots())), "NotFileOrFolder");
    }
}
