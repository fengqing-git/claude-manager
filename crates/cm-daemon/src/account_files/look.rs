//! Looking at a disk that may sleep, hang or be gone.

use std::io;
use std::time::Duration;

use cm_instance::{DiskLocation, InstanceDir, InstanceError};

/// A disk that sleeps answers sooner; one that hangs must not hold up the rest.
const LIMIT: Duration = Duration::from_secs(20);

/// What `look` answers, or `None` when it takes too long. It has a thread of its own, which is
/// left behind then: one of tokio's would keep the daemon from ending. Nothing that changes files
/// belongs in it, because it may go on after this gave up.
pub(crate) async fn within_limit<T: Send + 'static>(
    look: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    within(LIMIT, look).await
}

async fn within<T: Send + 'static>(
    limit: Duration,
    look: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, answer) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("disk-look".to_owned())
        .spawn(move || {
            let _ = sender.send(look());
        })
        .ok()?;
    tokio::time::timeout(limit, answer).await.ok()?.ok()
}

/// [`DiskLocation::check`], where a disk that does not answer counts as away.
pub(crate) async fn check_place(place: &DiskLocation) -> Result<(), InstanceError> {
    let looked_at = place.clone();
    within_limit(move || looked_at.check())
        .await
        .unwrap_or_else(|| Err(unanswered(place)))
}

/// [`InstanceDir::check_location`], where a disk that does not answer counts as away.
pub(crate) async fn check_account(dir: &InstanceDir) -> Result<(), InstanceError> {
    let Some(place) = dir.location() else {
        return Ok(());
    };
    let looked_at = dir.clone();
    within_limit(move || looked_at.check_location())
        .await
        .unwrap_or_else(|| Err(unanswered(place)))
}

fn unanswered(place: &DiskLocation) -> InstanceError {
    InstanceError::DiskLocationMissing {
        root: place.root.clone(),
        source: io::Error::new(io::ErrorKind::TimedOut, "the disk does not answer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_look_that_takes_too_long_is_left_behind() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let hung = within(Duration::from_millis(50), move || held.recv()).await;
        assert!(hung.is_none());
        drop(release);
        assert_eq!(within(Duration::from_secs(20), || 7).await, Some(7));
    }
}
