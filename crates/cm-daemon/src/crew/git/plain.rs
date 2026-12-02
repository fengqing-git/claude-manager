//! Looking at a worktree's files on this computer: a member can write everything in it, so nothing
//! follows a link it put there, waits for what it made of a file, or reads without bound.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// As much of a file as is read.
pub(super) const MAX_READ: u64 = 256 * 1024;
/// How long looking may take.
const LIMIT: Duration = Duration::from_secs(60);
/// Most files and folders gone through for repositories.
const MAX_ENTRIES: usize = 1_000_000;
/// Most repositories a worktree may hold to be looked at.
const MAX_REPOSITORIES: usize = 50;

/// Whether the worktree, and the two folders it is in (`.claude/worktrees`), are folders
/// themselves, as far as they are there. Blocking.
pub(in crate::crew) fn is_plain(worktree: &Path) -> bool {
    worktree
        .ancestors()
        .take(3)
        .all(|level| match std::fs::symlink_metadata(level) {
            Ok(about) => about.is_dir(),
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        })
}

/// `look` on the files of `worktree`, refused where a link took its place, and when it takes too
/// long.
pub(super) async fn looking<T, F>(worktree: &Path, look: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&Path) -> T + Send + 'static,
{
    let folder = worktree.to_owned();
    let looked = tokio::task::spawn_blocking(move || is_plain(&folder).then(|| look(&folder)));
    match tokio::time::timeout(LIMIT, looked).await {
        Ok(Ok(Some(found))) => Ok(found),
        Ok(Ok(None)) => Err(
            "its worktree, or a folder it is in, is a link; put the folder itself back, then try again"
                .into(),
        ),
        Ok(Err(_)) => Err("its files could not be looked at".into()),
        Err(_) => Err("its files could not be looked at in time".into()),
    }
}

/// The start of a file, [`MAX_READ`] bytes of it; `None` for what is none (a link, a pipe).
/// Blocking, but never for long.
pub(super) fn read(path: &Path) -> Option<Vec<u8>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    let about = std::fs::symlink_metadata(path).ok()?;
    if !about.is_file() {
        return None;
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_READ).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The folders in `worktree` that have a `.git` of their own; `None` when there is more than can
/// be gone through. Blocking.
pub(super) fn repositories(worktree: &Path) -> Option<Vec<PathBuf>> {
    let until = Instant::now() + LIMIT;
    let mut found = Vec::new();
    let mut seen = 0_usize;
    let mut folders = vec![worktree.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).ok()? {
            let entry = entry.ok()?;
            seen += 1;
            if seen > MAX_ENTRIES || Instant::now() > until {
                return None;
            }
            if entry.file_name() == ".git" {
                if folder != worktree {
                    found.push(folder.clone());
                }
                if found.len() > MAX_REPOSITORIES {
                    return None;
                }
            } else if entry.file_type().ok()?.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    Some(found)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    #[test]
    fn a_link_at_any_level_is_not_plain() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let worktree = root.join("repo/.claude/worktrees/cm-a-t0001");
        assert!(is_plain(&worktree), "nothing is there yet");
        std::fs::create_dir_all(&worktree).unwrap();
        assert!(is_plain(&worktree));
        for level in [
            worktree.clone(),
            root.join("repo/.claude/worktrees"),
            root.join("repo/.claude"),
        ] {
            let away = root.join("away");
            std::fs::rename(&level, &away).unwrap();
            std::os::unix::fs::symlink(&away, &level).unwrap();
            assert!(!is_plain(&worktree), "{level:?}");
            std::fs::remove_file(&level).unwrap();
            std::fs::rename(&away, &level).unwrap();
        }
    }

    #[tokio::test]
    async fn a_pipe_or_a_link_is_never_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("file"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("file"), root.join("link")).unwrap();
        let made = cm_platform::std_child_output(
            std::process::Command::new("mkfifo").arg(root.join("pipe")),
        )
        .unwrap();
        assert!(made.status.success());
        assert_eq!(read(&root.join("file")).as_deref(), Some(&b"x"[..]));
        assert_eq!(read(&root.join("link")), None);
        assert_eq!(read(&root.join("pipe")), None);
        // Opened all the same, as one that took a file's place in between: it does not wait.
        let opened = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(root.join("pipe"))
        };
        assert!(!opened.unwrap().metadata().unwrap().is_file());
    }

    #[test]
    fn repositories_in_a_worktree_are_found_whatever_ignores_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for folder in ["deps/a/.git", "deps/a/b/.git", "src"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join(".git"), "gitdir: x").unwrap();
        std::fs::create_dir_all(root.join("linked")).unwrap();
        std::fs::write(root.join("linked/.git"), "gitdir: x").unwrap();
        std::os::unix::fs::symlink(root.join("deps"), root.join("elsewhere")).unwrap();
        let mut found = repositories(&root).unwrap();
        found.sort();
        assert_eq!(
            found,
            [
                root.join("deps/a"),
                root.join("deps/a/b"),
                root.join("linked")
            ]
        );
    }
}
