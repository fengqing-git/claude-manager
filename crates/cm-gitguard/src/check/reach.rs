//! Where a path leads once the links on it outside shared folders are followed, as git
//! follows them: the VM cannot change those. From where the path enters a shared folder it
//! is taken as written, as everywhere else in the guard. Shared folders are known by the
//! paths they were given as, so a link on the way to one is not followed either.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::paths;

/// Links followed at most in one path, as on macOS; past that the rest is taken as written.
const MAX_LINKS: usize = 32;

enum Part {
    Root(PathBuf),
    Up,
    Name(OsString),
}

fn parts(path: &Path) -> VecDeque<Part> {
    let mut root: Option<PathBuf> = None;
    let mut found = VecDeque::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                root.get_or_insert_with(PathBuf::new)
                    .push(component.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => found.push_back(Part::Up),
            Component::Normal(name) => found.push_back(Part::Name(name.to_owned())),
        }
    }
    if let Some(root) = root {
        found.push_front(Part::Root(root));
    }
    found
}

/// `path`, absolute, with the links on it outside every folder in `shared` followed.
pub(crate) fn outside_links(path: &Path, shared: &[PathBuf]) -> PathBuf {
    if !path.is_absolute() {
        return paths::normalize(path);
    }
    let is_shared = |path: &Path| shared.iter().any(|root| paths::is_inside(path, root));
    let is_above_shared = |path: &Path| shared.iter().any(|root| paths::is_inside(root, path));
    if is_shared(path) {
        return paths::normalize(path);
    }
    let mut queue = parts(path);
    let mut resolved = PathBuf::new();
    let mut links = 0;
    while let Some(part) = queue.pop_front() {
        let name = match part {
            Part::Root(root) => {
                resolved = root;
                continue;
            }
            Part::Up => {
                resolved.pop();
                continue;
            }
            Part::Name(name) => name,
        };
        let next = resolved.join(name);
        if links < MAX_LINKS
            && !is_shared(&next)
            && !is_above_shared(&next)
            && let Ok(target) = std::fs::read_link(&next)
        {
            links += 1;
            let mut ahead = parts(&target);
            ahead.extend(queue);
            queue = ahead;
            continue;
        }
        resolved = next;
    }
    paths::normalize(&resolved)
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn symlink(target: &str, at: &Path) {
        std::os::unix::fs::symlink(target, at).unwrap();
    }

    #[test]
    fn links_are_followed_until_the_path_enters_a_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared = root.join("shared");
        for folder in ["shared/team", "shared/real", "home/dotfiles"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        symlink(
            "dotfiles/work.gitconfig",
            &root.join("home/.gitconfig-work"),
        );
        symlink("../shared/team", &root.join("home/team"));
        symlink(root.join("home").to_str().unwrap(), &root.join("me"));
        symlink("real", &shared.join("inside"));
        let shared = [shared];
        let resolve = |path: &str| outside_links(&root.join(path), &shared);

        assert_eq!(
            resolve("home/.gitconfig-work"),
            root.join("home/dotfiles/work.gitconfig")
        );
        assert_eq!(
            resolve("home/team/extra.inc"),
            root.join("shared/team/extra.inc")
        );
        assert_eq!(
            resolve("me/./dotfiles/../team/a"),
            root.join("shared/team/a")
        );
        assert_eq!(resolve("shared/inside/x"), root.join("shared/inside/x"));
        assert_eq!(resolve("home/missing/x"), root.join("home/missing/x"));
    }

    #[test]
    fn shared_folders_are_reached_by_the_paths_they_were_given_as() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for folder in ["disk/dev/shared/team", "home"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        // The shared folder was given through a link above it.
        symlink("disk/dev", &root.join("dev"));
        symlink("../dev/shared/team", &root.join("home/team"));
        let shared = [root.join("dev/shared")];
        let resolve = |path: &str| outside_links(&root.join(path), &shared);

        assert_eq!(resolve("dev/shared/team/a"), root.join("dev/shared/team/a"));
        assert_eq!(resolve("dev/shared/../x"), root.join("dev/x"));
        assert_eq!(resolve("home/team/a"), root.join("dev/shared/team/a"));
    }

    #[test]
    fn a_loop_of_links_ends() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        symlink("b", &root.join("a"));
        symlink("a", &root.join("b"));

        let resolved = outside_links(&root.join("a/x"), &[]);
        assert!(resolved.starts_with(&root), "{resolved:?}");
        assert!(resolved.ends_with("x"), "{resolved:?}");
    }
}
