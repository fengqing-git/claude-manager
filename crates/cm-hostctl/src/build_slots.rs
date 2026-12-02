//! Builds, test suites and package installs from every account take turns on this computer:
//! at most [`SLOTS`] run at once. A slot is an exclusive lock on a file in a folder every
//! account's control program shares, so the operating system frees it when its holder exits,
//! crashed or not. Next to each lock file the holder leaves a note saying who it is, so a
//! waiter can name what it waits for (Windows locks keep other handles from reading a locked
//! file, so the note cannot live in the lock file itself).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Heavy commands that may run at once across every account.
pub(crate) const SLOTS: usize = 2;
/// How long a command waits for its turn, apart from its own time limit.
const WAIT: Duration = Duration::from_secs(10 * 60);
const POLL: Duration = Duration::from_millis(500);
/// Longest note read; anything larger counts as unknown.
const MAX_NOTE: u64 = 4096;
/// Longest account name shown from a note.
const MAX_NAME_CHARS: usize = 80;
/// Notes claiming to be older than this are not believed.
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Debug, Clone)]
pub(crate) struct BuildSlots {
    folder: PathBuf,
    account: String,
    /// This connection: tells this session's own builds apart from another session's.
    owner: String,
    wait: Duration,
    poll: Duration,
}

/// A taken slot; dropping it lets the next build start.
#[derive(Debug)]
pub(crate) struct Slot {
    _lock: File,
    waited: Option<Duration>,
}

impl Slot {
    /// How long it took to get, when none was free at first.
    pub(crate) fn waited(&self) -> Option<Duration> {
        self.waited
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SlotError {
    #[error(
        "Two builds are already running on this computer ({}) and neither finished within {}.",
        .holders.join("; "),
        duration_text(.waited.as_millis())
    )]
    Busy {
        holders: Vec<String>,
        waited: Duration,
    },
    #[error("the shared build slots could not be prepared")]
    Folder(#[source] cm_platform::PathsError),
    #[error("the shared build slots could not be used: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Serialize, Deserialize)]
struct Note {
    account: String,
    #[serde(default)]
    owner: String,
    /// Unix milliseconds.
    since: u64,
}

enum Attempt {
    Taken(File),
    /// Who holds each slot.
    Busy(Vec<String>),
}

impl BuildSlots {
    pub(crate) fn new(folder: PathBuf, account: String) -> Self {
        let owner = format!("{account}#{}", std::process::id());
        Self {
            folder,
            account,
            owner,
            wait: WAIT,
            poll: POLL,
        }
    }

    #[cfg(test)]
    pub(crate) fn waiting(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Takes a free slot, waiting its turn; dropping the future stops waiting.
    pub(crate) async fn take(&self) -> Result<Slot, SlotError> {
        let wait = self.wait;
        let started = tokio::time::Instant::now();
        let deadline = started + wait;
        let folder = self.folder.clone();
        blocking(move || cm_platform::create_private_dir(&folder))
            .await?
            .map_err(SlotError::Folder)?;
        let mut has_waited = false;
        loop {
            let slots = self.clone();
            match blocking(move || slots.try_take(now_millis())).await?? {
                Attempt::Taken(lock) => {
                    return Ok(Slot {
                        _lock: lock,
                        waited: has_waited.then(|| started.elapsed()),
                    });
                }
                Attempt::Busy(holders) => {
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        return Err(SlotError::Busy {
                            holders,
                            waited: wait,
                        });
                    }
                    has_waited = true;
                    tokio::time::sleep(self.poll.min(deadline - now)).await;
                }
            }
        }
    }

    /// Takes the first free slot, or describes who holds each.
    fn try_take(&self, now: u64) -> io::Result<Attempt> {
        let mut holders = Vec::with_capacity(SLOTS);
        for number in 1..=SLOTS {
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(self.folder.join(format!("slot-{number}.lock")))?;
            match lock.try_lock() {
                Ok(()) => {
                    self.leave_note(number, now);
                    return Ok(Attempt::Taken(lock));
                }
                Err(TryLockError::WouldBlock) => {
                    holders.push(self.describe(read_note(&self.note_path(number)), now));
                }
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(Attempt::Busy(holders))
    }

    /// Best effort: without a note the slot still works, its holder is just unnamed.
    fn leave_note(&self, number: usize, now: u64) {
        let note = Note {
            account: self.account.clone(),
            owner: self.owner.clone(),
            since: now,
        };
        let written = serde_json::to_vec(&note)
            .map_err(io::Error::other)
            .and_then(|bytes| fs::write(self.note_path(number), bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "could not note who holds a build slot");
        }
    }

    fn describe(&self, note: Option<Note>, now: u64) -> String {
        let Some(note) = note else {
            return "an unknown account".to_owned();
        };
        let who = if note.owner == self.owner {
            "another command of this session".to_owned()
        } else if note.account == self.account {
            "another Claude session of this account".to_owned()
        } else {
            format!("account {}", shown_name(&note.account))
        };
        match now.checked_sub(note.since) {
            Some(age) if u128::from(age) <= MAX_AGE.as_millis() => {
                format!("{who}, for {}", duration_text(u128::from(age)))
            }
            _ => who,
        }
    }

    fn note_path(&self, number: usize) -> PathBuf {
        self.folder.join(format!("slot-{number}.json"))
    }
}

fn read_note(path: &std::path::Path) -> Option<Note> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_NOTE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_NOTE {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// An account name from a note, short and printable.
fn shown_name(name: &str) -> String {
    let shown: String = name
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    if shown.is_empty() {
        "(unnamed)".to_owned()
    } else {
        shown
    }
}

/// "40 s", "3 min", "2 h".
pub(crate) fn duration_text(millis: u128) -> String {
    let seconds = millis / 1000;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..7200 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3600),
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| io::Error::other("the build slot task stopped"))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::path::Path;
    use std::process::{Command, Stdio};

    use super::*;

    /// Names the slot file the helper below locks in its own process.
    const HOLD_VARIABLE: &str = "HOSTCTL_TEST_HOLD_SLOT";
    const HELD: &str = "slot held";

    fn slots(dir: &Path, account: &str, owner: &str) -> BuildSlots {
        BuildSlots {
            folder: dir.to_owned(),
            account: account.to_owned(),
            owner: owner.to_owned(),
            wait: Duration::ZERO,
            poll: Duration::from_millis(20),
        }
    }

    fn taken(attempt: Attempt) -> File {
        match attempt {
            Attempt::Taken(lock) => lock,
            Attempt::Busy(holders) => panic!("no slot was free: {holders:?}"),
        }
    }

    fn holders(attempt: Attempt) -> Vec<String> {
        match attempt {
            Attempt::Taken(_) => panic!("a slot was free"),
            Attempt::Busy(holders) => holders,
        }
    }

    #[test]
    fn two_holders_block_a_third_until_one_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let first = taken(slots(dir.path(), "A", "A#1").try_take(1_000).unwrap());
        let _second = taken(slots(dir.path(), "B", "B#2").try_take(2_000).unwrap());
        let third = slots(dir.path(), "C", "C#3");
        assert_eq!(
            holders(third.try_take(62_000).unwrap()),
            ["account A, for 1 min", "account B, for 1 min"]
        );
        drop(first);
        let _third = taken_soon(&third);
    }

    /// A child that another test forks in this process shares our descriptors, and with
    /// them a lock just let go, until it execs a moment later.
    fn taken_soon(slots: &BuildSlots) -> File {
        for _ in 0..100 {
            if let Attempt::Taken(lock) = slots.try_take(1_000).unwrap() {
                return lock;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        taken(slots.try_take(1_000).unwrap())
    }

    #[test]
    fn names_holders_of_this_account_and_this_session() {
        let dir = tempfile::tempdir().unwrap();
        let _first = taken(slots(dir.path(), "A", "A#1").try_take(1_000).unwrap());
        let _second = taken(slots(dir.path(), "A", "A#2").try_take(1_000).unwrap());
        assert_eq!(
            holders(slots(dir.path(), "A", "A#2").try_take(4_000).unwrap()),
            [
                "another Claude session of this account, for 3 s",
                "another command of this session, for 3 s"
            ]
        );
    }

    #[test]
    fn garbage_in_the_slot_files_is_harmless() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("slot-1.lock"), b"\0\xff not a lock").unwrap();
        let _first = taken(slots(dir.path(), "A", "A#1").try_take(1_000).unwrap());
        let _second = taken(slots(dir.path(), "B", "B#2").try_take(1_000).unwrap());
        fs::write(dir.path().join("slot-1.json"), b"{not json").unwrap();
        fs::write(
            dir.path().join("slot-2.json"),
            br#"{"account":"\u0007X\u001b","since":99999999999999}"#,
        )
        .unwrap();
        let third = slots(dir.path(), "C", "C#3");
        assert_eq!(
            holders(third.try_take(2_000).unwrap()),
            ["an unknown account", "account X"]
        );
        fs::write(dir.path().join("slot-1.json"), vec![b' '; 10_000]).unwrap();
        assert_eq!(
            holders(third.try_take(2_000).unwrap())[0],
            "an unknown account"
        );
    }

    /// Run by the test below in a child process: holds the slot file named by
    /// `HOSTCTL_TEST_HOLD_SLOT` until it is killed.
    #[test]
    #[ignore = "a helper that the cross-process test runs in a child process"]
    fn hold_a_slot_until_killed() {
        let Some(path) = std::env::var_os(HOLD_VARIABLE) else {
            return;
        };
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .unwrap();
        lock.lock().unwrap();
        println!("{HELD}");
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_slot_held_by_another_process_counts_until_that_process_dies() {
        let dir = tempfile::tempdir().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "build_slots::tests::hold_a_slot_until_killed",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(HOLD_VARIABLE, dir.path().join("slot-1.lock"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut holder = cm_platform::spawn_std_child(&mut command).unwrap();
        let output = BufReader::new(holder.stdout.take().unwrap());
        let is_held = output
            .lines()
            .any(|line| line.is_ok_and(|line| line.contains(HELD)));
        assert!(is_held, "the helper process did not take the slot");

        let _ours = taken(slots(dir.path(), "A", "A#1").try_take(1_000).unwrap());
        let other = slots(dir.path(), "B", "B#2");
        assert_eq!(holders(other.try_take(1_000).unwrap()).len(), SLOTS);

        holder.kill().unwrap();
        holder.wait().unwrap();
        let _freed = taken_soon(&other);
    }

    #[tokio::test]
    async fn waits_for_a_slot_to_free_and_says_how_long_it_waited() {
        let dir = tempfile::tempdir().unwrap();
        let first = slots(dir.path(), "A", "A#1").take().await.unwrap();
        assert_eq!(first.waited(), None);
        let _second = slots(dir.path(), "B", "B#2").take().await.unwrap();
        let release = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(first);
        });
        let third = slots(dir.path(), "C", "C#3")
            .waiting(Duration::from_secs(10))
            .take()
            .await
            .unwrap();
        assert!(
            third
                .waited()
                .is_some_and(|waited| waited >= Duration::from_millis(250)),
            "{:?}",
            third.waited()
        );
        release.await.unwrap();
    }

    #[tokio::test]
    async fn gives_up_after_the_wait_naming_the_holders() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("run").join("host-builds");
        let _first = slots(&nested, "A", "A#1").take().await.unwrap();
        let _second = slots(&nested, "B", "B#2").take().await.unwrap();
        let refused = slots(&nested, "C", "C#3")
            .waiting(Duration::from_millis(200))
            .take()
            .await
            .unwrap_err();
        assert!(matches!(&refused, SlotError::Busy { holders, .. } if holders.len() == 2));
        assert_eq!(
            refused.to_string(),
            "Two builds are already running on this computer (account A, for 0 s; account B, \
             for 0 s) and neither finished within 0 s."
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&nested).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    #[test]
    fn writes_durations_plainly() {
        assert_eq!(duration_text(40_500), "40 s");
        assert_eq!(duration_text(185_000), "3 min");
        assert_eq!(duration_text(3 * 3_600_000), "3 h");
    }
}
