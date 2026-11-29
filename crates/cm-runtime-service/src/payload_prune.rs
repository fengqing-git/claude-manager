//! Clearing what earlier releases left in the folders a release owns whole.
//!
//! The setup program writes only the new release's files, so a file an older release shipped and
//! this one doesn't stays behind, and so does anything else written there. The browser's and the
//! built-in DevTools' checks refuse a folder holding more than their lists, so once the new
//! signed inventory is in place, everything else in these folders goes. Names compare without
//! case, as Windows does. A link is removed as a link and never followed.

use std::collections::BTreeSet;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Component, Path};

/// The folders below the installation that hold release files only. The installation's root
/// and `installer\` also keep the setup program's own records, so they stay as they are.
pub(crate) const RELEASE_FOLDERS: &[&str] = &["browser", "linux", "mcp", "xray-core"];

/// What stays: the inventory's files and the folders on their way, in lowercase with `/`
/// between names.
#[derive(Default)]
pub(crate) struct Keep {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
}

impl Keep {
    pub(crate) fn members<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut keep = Self::default();
        for path in paths {
            let names: Vec<String> = path
                .components()
                .filter_map(|part| match part {
                    Component::Normal(name) => Some(name.to_string_lossy().to_ascii_lowercase()),
                    _ => None,
                })
                .collect();
            for depth in 1..names.len() {
                keep.folders.insert(names[..depth].join("/"));
            }
            keep.files.insert(names.join("/"));
        }
        keep
    }
}

/// When a removal takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    Now,
    /// The file is in use; Windows removes it when it next starts.
    AtRestart,
}

/// The file system operations a sweep needs, so the sweep itself can be tested anywhere.
pub(crate) trait Remover {
    type Held;
    /// Opens a folder so it can't be moved or replaced while it is read; refuses a link.
    fn hold(&self, folder: &Path) -> io::Result<Self::Held>;
    fn remove_file(&self, path: &Path) -> io::Result<Removal>;
    /// Removes an empty folder.
    fn remove_folder(&self, path: &Path) -> io::Result<Removal>;
    /// Removes a link or reparse point itself, never what it points to.
    fn remove_link(&self, path: &Path, metadata: &Metadata) -> io::Result<Removal>;
    /// Removes a folder whose contents go when Windows next starts, after them.
    fn remove_folder_at_restart(&self, path: &Path) -> io::Result<()>;
}

/// What a sweep removed, as paths relative to the installation.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub removed: Vec<String>,
    pub at_restart: Vec<String>,
}

impl Pruned {
    fn record(&mut self, name: String, removal: Removal) {
        match removal {
            Removal::Now => self.removed.push(name),
            Removal::AtRestart => self.at_restart.push(name),
        }
    }
}

/// Removes everything in the release folders below `root` that `keep` doesn't name; with an
/// empty `keep`, the folders themselves.
pub(crate) fn prune(root: &Path, keep: &Keep, remover: &impl Remover) -> io::Result<Pruned> {
    let mut pruned = Pruned::default();
    for folder in RELEASE_FOLDERS {
        let path = root.join(folder);
        let metadata = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            metadata => metadata?,
        };
        visit(
            &path,
            (*folder).to_owned(),
            &metadata,
            keep,
            remover,
            &mut pruned,
        )?;
    }
    Ok(pruned)
}

/// Keeps `path` (named `name`) when the inventory lists it, sweeping a kept folder; removes it
/// otherwise. Returns whether its removal waits for a restart.
fn visit(
    path: &Path,
    name: String,
    metadata: &Metadata,
    keep: &Keep,
    remover: &impl Remover,
    pruned: &mut Pruned,
) -> io::Result<bool> {
    let key = name.to_ascii_lowercase();
    let listed = keep.files.contains(&key) || keep.folders.contains(&key);
    if listed && is_link(metadata) {
        return Err(untrusted(&name, "is a link"));
    }
    if keep.files.contains(&key) && metadata.is_file() {
        return Ok(false);
    }
    if keep.folders.contains(&key) && metadata.is_dir() {
        let held = remover.hold(path)?;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let child = format!("{name}/{}", entry.file_name().to_string_lossy());
            let metadata = fs::symlink_metadata(entry.path())?;
            visit(&entry.path(), child, &metadata, keep, remover, pruned)?;
        }
        drop(held);
        return Ok(false);
    }
    remove(path, name, metadata, remover, pruned)
}

fn remove(
    path: &Path,
    name: String,
    metadata: &Metadata,
    remover: &impl Remover,
    pruned: &mut Pruned,
) -> io::Result<bool> {
    let removal = if is_link(metadata) {
        remover.remove_link(path, metadata)?
    } else if metadata.is_dir() {
        let held = remover.hold(path)?;
        let mut later = false;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let child = format!("{name}/{}", entry.file_name().to_string_lossy());
            let metadata = fs::symlink_metadata(entry.path())?;
            later |= remove(&entry.path(), child, &metadata, remover, pruned)?;
        }
        drop(held);
        if later {
            remover.remove_folder_at_restart(path)?;
            Removal::AtRestart
        } else {
            remover.remove_folder(path)?
        }
    } else {
        remover.remove_file(path)?
    };
    pruned.record(name, removal);
    Ok(removal == Removal::AtRestart)
}

#[cfg(windows)]
fn is_link(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink() || cm_platform::is_reparse(metadata)
}

#[cfg(not(windows))]
fn is_link(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn untrusted(name: &str, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("the installed {name} {why}; nothing more was removed"),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use super::*;

    /// Plain file system calls; files named `busy*` are in use.
    #[derive(Default)]
    struct Plain {
        later: RefCell<Vec<PathBuf>>,
    }

    impl Remover for Plain {
        type Held = ();
        fn hold(&self, folder: &Path) -> io::Result<()> {
            let metadata = fs::symlink_metadata(folder)?;
            if is_link(&metadata) || !metadata.is_dir() {
                return Err(io::Error::other("not a folder"));
            }
            Ok(())
        }
        fn remove_file(&self, path: &Path) -> io::Result<Removal> {
            if path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("busy")
            {
                self.later.borrow_mut().push(path.to_owned());
                return Ok(Removal::AtRestart);
            }
            fs::remove_file(path).map(|()| Removal::Now)
        }
        fn remove_folder(&self, path: &Path) -> io::Result<Removal> {
            fs::remove_dir(path).map(|()| Removal::Now)
        }
        fn remove_link(&self, path: &Path, _: &Metadata) -> io::Result<Removal> {
            fs::remove_file(path).map(|()| Removal::Now)
        }
        fn remove_folder_at_restart(&self, path: &Path) -> io::Result<()> {
            self.later.borrow_mut().push(path.to_owned());
            Ok(())
        }
    }

    fn write(root: &Path, name: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }

    fn keep(names: &[&str]) -> Keep {
        let paths: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
        Keep::members(paths.iter().map(PathBuf::as_path))
    }

    const LISTED: &[&str] = &[
        "cm.exe",
        "runtime-release.json",
        "browser/chrome.exe",
        "browser/cm-browser-manifest.json",
        "browser/locales/en-US.pak",
        "linux/qemu/cm-sandbox.exe",
        "mcp/chrome-devtools/manifest.json",
    ];

    fn installation() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for name in LISTED {
            write(root.path(), name);
        }
        root
    }

    #[test]
    fn files_no_release_lists_go_and_listed_ones_stay() {
        let root = installation();
        for name in [
            "browser/debug.log",
            "browser/locales/old.pak",
            "browser/157.0.0.0/chrome.dll",
            "browser/157.0.0.0/Locales/x.pak",
            "linux/qemu/libglib-2.0-0.dll",
            // QEMU's own name, which releases before 0.1.39 shipped it under.
            "linux/qemu/qemu-system-x86_64.exe",
            "xray-core/licenses/LICENSE",
        ] {
            write(root.path(), name);
        }
        fs::create_dir_all(root.path().join("mcp/empty")).unwrap();
        let mut pruned = prune(root.path(), &keep(LISTED), &Plain::default()).unwrap();
        pruned.removed.sort();
        assert_eq!(
            pruned.removed,
            [
                "browser/157.0.0.0",
                "browser/157.0.0.0/Locales",
                "browser/157.0.0.0/Locales/x.pak",
                "browser/157.0.0.0/chrome.dll",
                "browser/debug.log",
                "browser/locales/old.pak",
                "linux/qemu/libglib-2.0-0.dll",
                "linux/qemu/qemu-system-x86_64.exe",
                "mcp/empty",
                "xray-core",
                "xray-core/licenses",
                "xray-core/licenses/LICENSE",
            ]
        );
        assert!(pruned.at_restart.is_empty());
        for name in LISTED {
            assert!(root.path().join(name).is_file(), "{name}");
        }
        assert!(!root.path().join("xray-core").exists());
    }

    #[test]
    fn the_root_and_the_setup_records_are_left_alone() {
        let root = installation();
        for name in [
            "Uninstall.exe",
            "cm.exe.cm-old-20261118",
            "installer/update-status.txt",
            "installer/runtime-install.log",
        ] {
            write(root.path(), name);
        }
        let pruned = prune(root.path(), &keep(LISTED), &Plain::default()).unwrap();
        assert_eq!(pruned, Pruned::default());
        assert!(root.path().join("installer/update-status.txt").is_file());
        assert!(root.path().join("cm.exe.cm-old-20261118").is_file());
    }

    #[test]
    fn names_compare_without_case() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "browser/Chrome.EXE");
        write(root.path(), "BROWSER/Locales/en-us.pak");
        let pruned = prune(root.path(), &keep(LISTED), &Plain::default()).unwrap();
        assert!(pruned.removed.is_empty(), "{pruned:?}");
        assert!(root.path().join("browser/Chrome.EXE").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_goes_as_a_link_and_what_it_points_to_stays() {
        let root = installation();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "keep/me.txt");
        std::os::unix::fs::symlink(outside.path().join("keep"), root.path().join("browser/out"))
            .unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("keep/me.txt"),
            root.path().join("mcp/me.txt"),
        )
        .unwrap();
        let mut pruned = prune(root.path(), &keep(LISTED), &Plain::default()).unwrap();
        pruned.removed.sort();
        assert_eq!(pruned.removed, ["browser/out", "mcp/me.txt"]);
        assert!(outside.path().join("keep/me.txt").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_listed_name_that_is_a_link_stops_the_sweep() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "locales/en-US.pak");
        write(outside.path(), "locales/stray.pak");
        write(root.path(), "browser/chrome.exe");
        std::os::unix::fs::symlink(
            outside.path().join("locales"),
            root.path().join("browser/locales"),
        )
        .unwrap();
        let error = prune(root.path(), &keep(LISTED), &Plain::default()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains("browser/locales"), "{error}");
        assert!(outside.path().join("locales/stray.pak").is_file());
    }

    #[test]
    fn files_in_use_and_their_folders_go_at_restart() {
        let root = installation();
        write(root.path(), "browser/old/busy.dll");
        write(root.path(), "browser/old/idle.dll");
        let remover = Plain::default();
        let pruned = prune(root.path(), &keep(LISTED), &remover).unwrap();
        assert_eq!(pruned.removed, ["browser/old/idle.dll"]);
        assert_eq!(pruned.at_restart, ["browser/old/busy.dll", "browser/old"]);
        assert_eq!(
            *remover.later.borrow(),
            [
                root.path().join("browser/old/busy.dll"),
                root.path().join("browser/old")
            ]
        );
    }

    #[test]
    fn with_nothing_kept_the_release_folders_go_whole() {
        let root = installation();
        write(root.path(), "browser/debug.log");
        write(root.path(), "installer/update-status.txt");
        prune(root.path(), &Keep::default(), &Plain::default()).unwrap();
        for folder in RELEASE_FOLDERS {
            assert!(!root.path().join(folder).exists(), "{folder}");
        }
        assert!(root.path().join("cm.exe").is_file());
        assert!(root.path().join("installer/update-status.txt").is_file());
    }
}
