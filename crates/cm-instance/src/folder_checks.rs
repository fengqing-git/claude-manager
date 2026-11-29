//! Checking Mac folders against the disk, each with a time limit: a folder on a
//! dead network volume can hang file system calls indefinitely, and must not hold
//! up the others (or a removal).

use std::io;
use std::sync::Arc;
use std::time::Duration;

use cm_vm::{ShareKey, ShareSet, SharedDir};

use crate::project_path::{self, Rejection};

/// A folder on a dead network volume can hang file system calls indefinitely.
pub(crate) const FOLDER_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// The shares whose folder is still a canonical directory, each checked within
/// [`FOLDER_CHECK_TIMEOUT`]: the helper refuses a set naming a folder that was
/// removed or renamed on the Mac.
pub(crate) async fn still_valid(shares: &ShareSet) -> ShareSet {
    let entries: Vec<(ShareKey, SharedDir)> = shares
        .0
        .iter()
        .map(|(key, dir)| (key.clone(), dir.clone()))
        .collect();
    let checked = check_each(entries.clone(), FOLDER_CHECK_TIMEOUT, |(_, dir)| {
        match project_path::canonical_dir(&dir.host_path) {
            Ok(path) if path == dir.host_path => Ok(()),
            Ok(_) => Err(Rejection::Changed),
            Err(reason) => Err(reason),
        }
    })
    .await;
    ShareSet(
        entries
            .into_iter()
            .zip(checked)
            .filter(|(_, result)| result.is_ok())
            .map(|(entry, _)| entry)
            .collect(),
    )
}

/// Runs `check` on every item at once on the blocking pool. One that has not
/// answered within `limit` counts as [`Rejection::Unresponsive`]; its thread is
/// left to finish on its own.
pub(crate) async fn check_each<T, R, F>(
    items: Vec<T>,
    limit: Duration,
    check: F,
) -> Vec<std::result::Result<R, Rejection>>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(T) -> std::result::Result<R, Rejection> + Send + Sync + 'static,
{
    let check = Arc::new(check);
    let deadline = tokio::time::Instant::now() + limit;
    let running: Vec<_> = items
        .into_iter()
        .map(|item| {
            let check = Arc::clone(&check);
            tokio::task::spawn_blocking(move || check(item))
        })
        .collect();
    let mut results = Vec::with_capacity(running.len());
    for task in running {
        results.push(match tokio::time::timeout_at(deadline, task).await {
            Ok(Ok(result)) => result,
            Ok(Err(panicked)) => Err(Rejection::Unavailable(io::Error::other(panicked))),
            Err(_) => Err(Rejection::Unresponsive),
        });
    }
    results
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[tokio::test]
    async fn forgets_shares_whose_folder_is_gone() {
        #[cfg(not(windows))]
        let (_scratch, root) = crate::project_path::tests::scratch_dir("folder-checks-");
        #[cfg(windows)]
        let (_scratch, root) = {
            let scratch = tempfile::tempdir().unwrap();
            let root = project_path::canonical_dir(scratch.path()).unwrap();
            (scratch, root)
        };
        std::fs::create_dir(root.join("kept")).unwrap();
        let dir = |path: PathBuf| SharedDir {
            host_path: path,
            read_only: false,
            conversations: None,
        };
        let shares = ShareSet(
            [
                (ShareKey::new("kept").unwrap(), dir(root.join("kept"))),
                (
                    ShareKey::new("gone").unwrap(),
                    dir(root.join("renamed-away")),
                ),
            ]
            .into_iter()
            .collect(),
        );
        let valid = still_valid(&shares).await;
        assert_eq!(valid.0.len(), 1);
        assert!(valid.0.contains_key(&ShareKey::new("kept").unwrap()));
    }

    #[tokio::test]
    async fn a_folder_that_does_not_answer_is_given_up_on() {
        let started = std::time::Instant::now();
        let results = check_each(
            vec![Duration::ZERO, Duration::from_secs(1)],
            Duration::from_millis(100),
            |delay| {
                std::thread::sleep(delay);
                Ok(delay)
            },
        )
        .await;
        assert!(started.elapsed() < Duration::from_millis(900));
        assert!(matches!(results[0], Ok(delay) if delay.is_zero()));
        assert!(matches!(results[1], Err(Rejection::Unresponsive)));
    }
}
