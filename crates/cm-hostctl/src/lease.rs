//! One connection at a time moves the pointer, types, or brings an app forward. Every
//! account's control program shares a lease through one file: an action takes it, renews it
//! while running and once more when done, and it lapses after a pause, so another connection
//! waits instead of clicking into the middle of a sequence.

use std::fs::{File, OpenOptions};
use std::future::Future;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

/// How long the lease stays with a connection after its last action.
const HOLD: Duration = Duration::from_secs(20);
/// How often a running action renews it.
const RENEW: Duration = Duration::from_secs(5);
/// How long an action waits for another connection to finish.
const WAIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(250);
/// Longest lease file read; anything larger is treated as no lease.
const MAX_FILE: u64 = 4096;

#[derive(Debug, Clone)]
pub(crate) struct InputLease {
    path: PathBuf,
    account: String,
    /// This connection: two sessions of one account must not interleave either.
    owner: String,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum LeaseError {
    #[error(
        "{0} is using the mouse and keyboard on this computer; try again in a moment, or use ui_act, which does not need them"
    )]
    Busy(String),
    #[error("the shared input lease could not be read: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Serialize, Deserialize)]
struct Holder {
    account: String,
    #[serde(default)]
    owner: String,
    /// Unix milliseconds.
    until: u64,
}

/// Stops the renewing task however the action ends, cancelled included.
struct Renewing(JoinHandle<()>);

impl Drop for Renewing {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl InputLease {
    pub(crate) fn new(path: PathBuf, account: String) -> Self {
        let owner = format!("{account}#{}", std::process::id());
        Self {
            path,
            account,
            owner,
        }
    }

    /// Runs `action` holding the lease: waits for another connection to finish, renews it
    /// while `action` runs and once more after, so the hold counts from the end.
    pub(crate) async fn hold<F: Future>(&self, action: F) -> Result<F::Output, LeaseError> {
        self.acquire().await?;
        let lease = self.clone();
        let _renewing = Renewing(tokio::spawn(async move {
            loop {
                tokio::time::sleep(RENEW).await;
                lease.renew().await;
            }
        }));
        let outcome = action.await;
        self.renew().await;
        Ok(outcome)
    }

    async fn acquire(&self) -> Result<(), LeaseError> {
        let lease = self.clone();
        tokio::task::spawn_blocking(move || lease.acquire_blocking(WAIT))
            .await
            .map_err(|_| LeaseError::Io(io::Error::other("the lease task stopped")))?
    }

    /// Best effort: an action already running finishes even if the file went away.
    async fn renew(&self) {
        let lease = self.clone();
        let _ = tokio::task::spawn_blocking(move || lease.try_take(now_millis())).await;
    }

    fn acquire_blocking(&self, wait: Duration) -> Result<(), LeaseError> {
        let deadline = Instant::now() + wait;
        loop {
            match self.try_take(now_millis())? {
                None => return Ok(()),
                Some(holder) if Instant::now() >= deadline => {
                    return Err(LeaseError::Busy(holder));
                }
                Some(_) => std::thread::sleep(POLL),
            }
        }
    }

    /// Takes the lease when it is free, lapsed or already ours; otherwise describes its
    /// holder.
    fn try_take(&self, now: u64) -> io::Result<Option<String>> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.path)?;
        file.lock()?;
        if let Some(held) = read_holder(&mut file)?
            && held.until > now
            && held.owner != self.owner
        {
            return Ok(Some(if held.account == self.account {
                "another Claude session of this account".to_owned()
            } else {
                format!("account {}", held.account)
            }));
        }
        let ours = Holder {
            account: self.account.clone(),
            owner: self.owner.clone(),
            until: now.saturating_add(u64::try_from(HOLD.as_millis()).unwrap_or(u64::MAX)),
        };
        let bytes = serde_json::to_vec(&ours).map_err(io::Error::other)?;
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&bytes)?;
        Ok(None)
    }
}

fn read_holder(file: &mut File) -> io::Result<Option<Holder>> {
    let mut text = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut text)?;
    if text.is_empty() || text.len() as u64 > MAX_FILE {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&text).ok())
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(dir: &std::path::Path, account: &str, owner: &str) -> InputLease {
        InputLease {
            path: dir.join("input.lease"),
            account: account.to_owned(),
            owner: owner.to_owned(),
        }
    }

    fn held_until(dir: &std::path::Path) -> u64 {
        let text = std::fs::read(dir.join("input.lease")).unwrap();
        serde_json::from_slice::<Holder>(&text).unwrap().until
    }

    #[test]
    fn the_first_connection_takes_it_and_others_see_who_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (lease(dir.path(), "A", "A#1"), lease(dir.path(), "B", "B#2"));
        assert_eq!(a.try_take(1_000).unwrap(), None);
        assert_eq!(b.try_take(1_500).unwrap(), Some("account A".to_owned()));
        assert_eq!(a.try_take(2_000).unwrap(), None, "the holder renews it");
    }

    #[test]
    fn two_sessions_of_one_account_take_turns() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (lease(dir.path(), "A", "A#1"), lease(dir.path(), "A", "A#2"));
        assert_eq!(first.try_take(1_000).unwrap(), None);
        assert_eq!(
            second.try_take(1_500).unwrap(),
            Some("another Claude session of this account".to_owned())
        );
    }

    #[test]
    fn it_lapses_after_the_hold() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (lease(dir.path(), "A", "A#1"), lease(dir.path(), "B", "B#2"));
        assert_eq!(a.try_take(1_000).unwrap(), None);
        let lapsed = 1_000 + u64::try_from(HOLD.as_millis()).unwrap();
        assert_eq!(b.try_take(lapsed).unwrap(), None);
        assert_eq!(
            a.try_take(lapsed + 1).unwrap(),
            Some("account B".to_owned())
        );
    }

    #[test]
    fn a_damaged_file_counts_as_free() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("input.lease"), b"{not json").unwrap();
        assert_eq!(lease(dir.path(), "A", "A#1").try_take(1_000).unwrap(), None);
    }

    #[test]
    fn waiting_gives_up_naming_the_holder() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (lease(dir.path(), "A", "A#1"), lease(dir.path(), "B", "B#2"));
        a.acquire_blocking(Duration::ZERO).unwrap();
        let refused = b.acquire_blocking(Duration::from_millis(300)).unwrap_err();
        assert!(matches!(refused, LeaseError::Busy(holder) if holder == "account A"));
    }

    #[tokio::test]
    async fn holding_renews_when_the_action_ends() {
        let dir = tempfile::tempdir().unwrap();
        let a = lease(dir.path(), "A", "A#1");
        let start = now_millis();
        let outcome = a
            .hold(async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                7
            })
            .await
            .unwrap();
        assert_eq!(outcome, 7);
        let hold = u64::try_from(HOLD.as_millis()).unwrap();
        assert!(held_until(dir.path()) >= start + 300 + hold);
    }
}
