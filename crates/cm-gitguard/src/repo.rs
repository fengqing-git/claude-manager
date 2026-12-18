//! Recognizing git folders as git does, and reading the files that point from one part of a
//! repository to another.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::fsops::{self, Contents, Kind};
use crate::path_text::from_guest;
use crate::paths;

/// Largest pointer file read (`.git` files, `commondir`); git reads longer ones, but no path
/// that long resolves.
pub(crate) const MAX_POINTER: u64 = 4096;

fn kind(path: &Path) -> Option<Kind> {
    fsops::inspect(path).ok().flatten().map(|meta| meta.kind)
}

/// Whether git would use `dir` as a git folder: it has `HEAD` and either `objects` and
/// `refs`, or a `commondir` file (a linked worktree's folder). Links count; git follows them.
pub(crate) fn is_gitdir(dir: &Path) -> bool {
    if !matches!(kind(&dir.join("HEAD")), Some(Kind::File | Kind::Symlink)) {
        return false;
    }
    let is_folder =
        |name: &str| matches!(kind(&dir.join(name)), Some(Kind::Directory | Kind::Symlink));
    (is_folder("objects") && is_folder("refs"))
        || matches!(
            kind(&dir.join("commondir")),
            Some(Kind::File | Kind::Symlink)
        )
}

/// Where a repository keeps what the guard looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) gitdir: PathBuf,
    /// The repository for people: its working tree, or the git folder when it has none.
    pub(crate) repo: PathBuf,
    /// A linked worktree's git folder, whose configuration and hooks are the common ones.
    pub(crate) is_linked: bool,
    /// Where hooks run with the working tree this layout shows, or the git folder when it
    /// shows none. Git may run them from other places too (see `check::bases`).
    pub(crate) hook_base: PathBuf,
}

pub(crate) fn layout(gitdir: &Path) -> Layout {
    let is_linked = matches!(kind(&gitdir.join("commondir")), Some(Kind::File));
    let worktree = if paths::file_name_is(gitdir, ".git") {
        gitdir.parent().map(Path::to_owned)
    } else if is_linked {
        match fsops::read(&gitdir.join("gitdir"), MAX_POINTER) {
            Ok(Contents::File { bytes, .. }) => pointer_text(&bytes)
                .and_then(|text| from_guest(Path::new(text)).parent().map(Path::to_owned)),
            _ => None,
        }
    } else {
        None
    };
    let base = worktree.unwrap_or_else(|| gitdir.to_owned());
    Layout {
        gitdir: gitdir.to_owned(),
        repo: base.clone(),
        is_linked,
        hook_base: base,
    }
}

/// The path in a pointer file, without the line end git strips.
fn pointer_text(bytes: &[u8]) -> Option<&OsStr> {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    (end > 0)
        .then(|| crate::path_text::decode(&bytes[..end]).ok())
        .flatten()
}

/// The path a `.git` file names, from the folder it is in, with links not yet followed;
/// `None` when git would not read it as a pointer.
pub(crate) fn gitfile_named(file: &Path, contents: &[u8]) -> Option<PathBuf> {
    let text = pointer_text(contents.strip_prefix(b"gitdir: ")?)?;
    Some(file.parent()?.join(from_guest(Path::new(text))))
}

/// The path a `commondir` file names, from its git folder, with links not yet followed.
pub(crate) fn commondir_named(gitdir: &Path, contents: &[u8]) -> Option<PathBuf> {
    let text = pointer_text(contents)?;
    Some(gitdir.join(from_guest(Path::new(text))))
}

/// Where a symbolic link at `link` with this target leads.
pub(crate) fn link_target(link: &Path, target: &[u8]) -> PathBuf {
    link_named(link, target).map_or_else(PathBuf::new, |named| resolve(&named))
}

/// The path a symbolic link at `link` names, from the folder it is in.
pub(crate) fn link_named(link: &Path, target: &[u8]) -> Option<PathBuf> {
    let base = link.parent().unwrap_or(Path::new("/"));
    fsops::link_path(target)
        .ok()
        .map(|target| base.join(target))
}

/// Where `path` leads, following links where it exists, so a link inside a shared folder
/// that leads out of it is seen for what it is.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return paths::normalize(path);
    }
    std::fs::canonicalize(path).unwrap_or_else(|_| paths::normalize(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gitfile_target(file: &Path, contents: &[u8]) -> Option<PathBuf> {
        gitfile_named(file, contents).map(|named| resolve(&named))
    }

    fn commondir_target(gitdir: &Path, contents: &[u8]) -> Option<PathBuf> {
        commondir_named(gitdir, contents).map(|named| resolve(&named))
    }

    #[test]
    fn reads_pointer_files_like_git() {
        let file = Path::new("/w/sub/.git");
        assert_eq!(
            gitfile_target(file, b"gitdir: ../.git/modules/sub\n"),
            Some(PathBuf::from("/w/.git/modules/sub"))
        );
        assert_eq!(
            gitfile_target(file, b"gitdir: /elsewhere/repo.git\r\n"),
            Some(PathBuf::from("/elsewhere/repo.git"))
        );
        assert_eq!(gitfile_target(file, b"gitdir:/x"), None);
        assert_eq!(gitfile_target(file, b"gitdir: \n"), None);
        assert_eq!(
            commondir_target(Path::new("/w/.git/worktrees/a"), b"../..\n"),
            Some(PathBuf::from("/w/.git"))
        );
        // Windows reads a link's raw reparse data, not a plain path.
        #[cfg(not(windows))]
        assert_eq!(
            link_target(Path::new("/w/.git"), b"../other/.git"),
            PathBuf::from("/other/.git")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn mac_reads_linux_pointers_as_written() {
        let file = Path::new("/Users/x/repo/.claude/worktrees/cm-x/.git");
        assert_eq!(
            gitfile_target(
                file,
                b"gitdir: /mnt/cm-host/c/Users/x/repo/.git/worktrees/cm-x\n"
            ),
            Some(PathBuf::from(
                "/mnt/cm-host/c/Users/x/repo/.git/worktrees/cm-x"
            ))
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_reads_linux_pointers_into_shared_drives_by_their_drive() {
        let folder = Path::new(r"C:\Users\x\repo");
        let admin = folder.join(r".git\worktrees\cm-x");
        let file = folder.join(r".claude\worktrees\cm-x\.git");
        let target = gitfile_target(
            &file,
            b"gitdir: /mnt/cm-host/c/Users/x/repo/.git/worktrees/cm-x\n",
        );
        assert_eq!(target.as_deref(), Some(admin.as_path()));
        assert_eq!(
            commondir_target(&admin, b"/mnt/cm-host/c/Users/x/repo/.git\n"),
            Some(folder.join(".git"))
        );
        assert_eq!(
            gitfile_target(&file, b"gitdir: ../../../.git/worktrees/cm-x\n").as_deref(),
            Some(admin.as_path())
        );
        assert_eq!(
            commondir_target(&admin, b"../..\n"),
            Some(folder.join(".git"))
        );
        for outside in [
            "/mnt/cm-host/c/Windows/System32",
            "/mnt/cm-host/c/Users/x/repo2/.git",
            "/mnt/cm-host/d/Users/x/repo/.git",
            "/home/u/repo/.git",
            "/mnt/cm-host/cc/Users/x/repo/.git",
            "/mnt/cm-host/C/Users/x/repo/.git",
            "/mnt/cm-host/c/Users/x/repo/../repo/.git",
            "/mnt/cm-host/c/Users/x/./repo/.git",
            "/mnt/cm-host/c/Users//x/repo/.git",
        ] {
            let gitfile = format!("gitdir: {outside}\n");
            let target = gitfile_target(&file, gitfile.as_bytes()).unwrap();
            assert!(!paths::is_inside(&target, folder), "{outside}: {target:?}");
            let common = commondir_target(&admin, outside.as_bytes()).unwrap();
            assert!(!paths::is_inside(&common, folder), "{outside}: {common:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_finds_a_linux_made_worktree_by_its_drive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let admin = root.join(r"repo\.git\worktrees\cm-x");
        let tree = root.join(r"repo\.claude\worktrees\cm-x");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("HEAD"), b"ref: refs/heads/cm\n").unwrap();
        std::fs::write(admin.join("commondir"), b"../..\n").unwrap();
        let guest = cm_model::guest_path(&tree.join(".git")).unwrap();
        std::fs::write(admin.join("gitdir"), format!("{guest}\n")).unwrap();
        let layout = layout(&admin);
        assert!(layout.is_linked);
        let same = |first: &Path, second: &Path| {
            paths::is_inside(first, second) && paths::is_inside(second, first)
        };
        assert!(same(&layout.repo, &tree), "{:?}", layout.repo);
        assert!(same(&layout.hook_base, &tree), "{:?}", layout.hook_base);
    }

    #[test]
    fn recognizes_git_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let bare = root.join("bare.git");
        std::fs::create_dir_all(bare.join("objects")).unwrap();
        std::fs::create_dir_all(bare.join("refs")).unwrap();
        assert!(!is_gitdir(&bare));
        std::fs::write(bare.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
        assert!(is_gitdir(&bare));
        let linked = root.join("linked");
        std::fs::create_dir(&linked).unwrap();
        std::fs::write(linked.join("HEAD"), b"x").unwrap();
        std::fs::write(linked.join("commondir"), b"../bare.git\n").unwrap();
        std::fs::write(
            linked.join("gitdir"),
            format!("{}\n", root.join("wt").join(".git").display()),
        )
        .unwrap();
        assert!(is_gitdir(&linked));
        let layout = layout(&linked);
        assert!(layout.is_linked);
        assert_eq!(layout.repo, root.join("wt"));
        assert_eq!(super::layout(&bare).repo, bare);
    }
}
