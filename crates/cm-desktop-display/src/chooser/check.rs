//! The folders a person chose must be folders in Linux. A host folder shared for this answer
//! is mounted moments after, so a missing one is looked for again for a little while.

use std::path::Path;
use std::time::{Duration, Instant};

/// How long a just-shared folder gets to appear.
pub(crate) const MOUNT_WAIT: Duration = Duration::from_secs(3);
pub(crate) const MOUNT_POLL: Duration = Duration::from_millis(100);

/// The chosen folders that are directories (links followed), in the order given. Blocks for
/// up to `wait` while some are missing.
pub(crate) fn existing_folders(folders: &[String], wait: Duration, poll: Duration) -> Vec<String> {
    let deadline = Instant::now() + wait;
    let mut found = vec![false; folders.len()];
    loop {
        for (folder, is_found) in folders.iter().zip(found.iter_mut()) {
            if !*is_found {
                *is_found = Path::new(folder).is_dir();
            }
        }
        if found.iter().all(|is_found| *is_found) {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::sleep(poll.min(deadline - now));
    }
    folders
        .iter()
        .zip(found)
        .filter(|(_, is_found)| *is_found)
        .map(|(folder, _)| folder.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: &Path) -> String {
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn keeps_folders_and_links_to_folders_only() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        let file = scratch.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let link = scratch.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        let dangling = scratch.path().join("dangling");
        std::os::unix::fs::symlink(scratch.path().join("gone"), &dangling).unwrap();
        let chosen = [
            &folder,
            &file,
            &link,
            &dangling,
            &scratch.path().join("missing"),
        ]
        .map(|path| text(path));
        assert_eq!(
            existing_folders(&chosen, Duration::ZERO, MOUNT_POLL),
            [text(&folder), text(&link)]
        );
    }

    #[test]
    fn waits_for_a_folder_that_appears() {
        let scratch = tempfile::tempdir().unwrap();
        let later = scratch.path().join("later");
        let making = later.clone();
        let maker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            std::fs::create_dir(making).unwrap();
        });
        let chosen = [text(&later)];
        let found = existing_folders(&chosen, Duration::from_secs(2), Duration::from_millis(5));
        maker.join().unwrap();
        assert_eq!(found, chosen);
    }

    #[test]
    fn gives_up_on_missing_folders_after_the_wait() {
        let started = Instant::now();
        let found = existing_folders(
            &["/nonexistent/cm-chooser-test".to_owned()],
            Duration::from_millis(40),
            Duration::from_millis(10),
        );
        assert!(found.is_empty());
        assert!(started.elapsed() >= Duration::from_millis(40));
    }
}
