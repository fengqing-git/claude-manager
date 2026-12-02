//! Codex's own session records (Agent Speed QUOTAS 3): every `token_count` line Codex writes
//! into its rollouts carries the account's windows, and the newest one across every rollout is
//! the reading. Read every minute while a Codex agent is a team member, from rollouts that can
//! number thousands, so a read looks only at recent ones and only at what each gained since
//! the last read. Nothing else in the Codex home is ever opened.

mod lines;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use cm_proto::TeamQuotaSource;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan};

use self::lines::Origin;
use super::window::Snapshot;

/// Day folders this many days before today are read (one more on each side, as Codex names
/// them by local time and may fall back to UTC).
const RECENT_DAYS: i64 = 7;
/// A folder is listed again when it changes, and at least this often.
const RELIST_EVERY: SignedDuration = SignedDuration::from_mins(5);
/// The most read of a rollout seen for the first time, or one that grew more than this since
/// the last read: its end, which holds its newest lines.
const TAIL: u64 = 2 << 20;
/// A longer line is skipped: `token_count` lines are a few hundred bytes.
const MAX_LINE: usize = 1 << 20;
/// The most read in one call; what is left waits for the next.
const MAX_READ: u64 = 16 << 20;
const MAX_FILES: usize = 4096;
/// File times may be this coarse, so a rollout must be older than the newest reading by more
/// than this to be passed over unread.
const TIME_SLACK: SignedDuration = SignedDuration::from_secs(2);
const CHUNK: usize = 64 << 10;

/// The Codex home of an agent: its `CODEX_HOME` when that is an absolute path, else `.codex`
/// in the home folder (`%USERPROFILE%\.codex` on Windows).
pub(in crate::team) fn codex_home(home: &Path, env: &[(String, String)]) -> PathBuf {
    env.iter()
        .find(|(name, _)| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case("CODEX_HOME")
            } else {
                name == "CODEX_HOME"
            }
        })
        .map(|(_, value)| PathBuf::from(value))
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".codex"))
}

/// What the rollouts of one Codex home said so far, and how far each was read.
#[derive(Debug, Default)]
pub(in crate::team) struct CodexRecords {
    /// The Codex home the rest belongs to.
    home: Option<PathBuf>,
    folders: HashMap<PathBuf, Listing>,
    files: HashMap<PathBuf, Followed>,
    newest: Option<Snapshot>,
}

#[derive(Debug, Clone, Copy)]
struct Listing {
    at: Timestamp,
    modified: Option<SystemTime>,
}

/// How far one rollout was read.
#[derive(Debug, Default)]
struct Followed {
    /// The size it was read up to; `None` before its first read.
    size: Option<u64>,
    /// Where the next read starts.
    offset: u64,
    /// Bytes are dropped up to the next line break: the read started inside a line, or the line
    /// is too long.
    is_skipping: bool,
    /// The start of a line whose end is not written yet.
    partial: Vec<u8>,
    origin: Origin,
    /// Its volume and file number when last read, which tell a replaced file apart.
    identity: Option<(u64, u64)>,
}

impl CodexRecords {
    /// What is new under `codex_home` since the last call; the newest snapshot seen so far
    /// (`None` before any). Blocking: the caller runs it in `spawn_blocking`.
    pub(in crate::team) fn read(&mut self, codex_home: &Path, now: Timestamp) -> Option<Snapshot> {
        let read = self.poll(codex_home, now);
        tracing::trace!(bytes = read, files = self.files.len(), "codex records read");
        self.newest.clone()
    }

    /// One read; how many bytes it read.
    fn poll(&mut self, codex_home: &Path, now: Timestamp) -> u64 {
        if self.home.as_deref() != Some(codex_home) {
            *self = Self {
                home: Some(codex_home.to_owned()),
                ..Self::default()
            };
        }
        self.list(codex_home, now);
        let forgotten_before = recent_since(now);
        let mut current = Vec::with_capacity(self.files.len());
        self.files.retain(|path, _| {
            let Ok(metadata) = fs::symlink_metadata(path) else {
                return false;
            };
            let modified = modified_at(&metadata);
            if !metadata.is_file() || modified.is_none_or(|modified| modified < forgotten_before) {
                return false;
            }
            current.push((path.clone(), metadata, modified));
            true
        });
        // Newest first: once a reading is newer than a rollout's last write, that rollout
        // holds nothing newer.
        current.sort_by_key(|(_, _, modified)| std::cmp::Reverse(*modified));
        let mut budget = MAX_READ;
        for (path, metadata, modified) in current {
            let Some(followed) = self.files.get_mut(&path) else {
                continue;
            };
            if let Err(error) = follow(
                &path,
                followed,
                &metadata,
                modified,
                &mut self.newest,
                now,
                &mut budget,
            ) {
                tracing::debug!(%error, "a codex rollout could not be read");
                self.files.remove(&path);
            }
        }
        MAX_READ - budget
    }

    /// Lists the recent folders that changed since they were last listed, or that were listed
    /// long ago.
    fn list(&mut self, codex_home: &Path, now: Timestamp) {
        let folders = recent_folders(codex_home, now);
        self.folders.retain(|folder, _| folders.contains(folder));
        for folder in &folders {
            let Ok(metadata) = fs::symlink_metadata(folder) else {
                self.folders.remove(folder);
                continue;
            };
            if !metadata.is_dir() {
                continue;
            }
            let modified = metadata.modified().ok();
            let is_due = self.folders.get(folder).is_none_or(|listing| {
                listing.modified != modified
                    || modified.is_none()
                    || !(SignedDuration::ZERO..RELIST_EVERY)
                        .contains(&now.duration_since(listing.at))
            });
            if !is_due {
                continue;
            }
            let is_archive = folder.file_name() == Some("archived_sessions".as_ref());
            match rollouts_in(folder, is_archive, now) {
                Ok(present) => {
                    self.files.retain(|path, _| {
                        path.parent() != Some(folder.as_path()) || present.contains(path)
                    });
                    for path in present {
                        if self.files.len() >= MAX_FILES {
                            break;
                        }
                        self.files.entry(path).or_default();
                    }
                    self.folders
                        .insert(folder.clone(), Listing { at: now, modified });
                }
                Err(error) => {
                    tracing::debug!(%error, "a codex sessions folder could not be listed")
                }
            }
        }
    }
}

/// The day folders around `now` and the archive.
fn recent_folders(codex_home: &Path, now: Timestamp) -> HashSet<PathBuf> {
    let sessions = codex_home.join("sessions");
    let today = now.to_zoned(TimeZone::system()).date();
    let mut folders: HashSet<PathBuf> = (-RECENT_DAYS - 1..=1)
        .filter_map(|offset| today.checked_add(offset.days()).ok())
        .map(|day| {
            sessions
                .join(format!("{:04}", day.year()))
                .join(format!("{:02}", day.month()))
                .join(format!("{:02}", day.day()))
        })
        .collect();
    folders.insert(codex_home.join("archived_sessions"));
    folders
}

/// The rollouts in `folder`: regular `rollout-*.jsonl` files, never links; in the archive
/// only those written within the recent days.
fn rollouts_in(folder: &Path, is_archive: bool, now: Timestamp) -> io::Result<HashSet<PathBuf>> {
    let written_after = recent_since(now);
    let mut found = HashSet::new();
    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
            continue;
        }
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        if is_archive
            && entry
                .metadata()
                .ok()
                .and_then(|metadata| modified_at(&metadata))
                .is_none_or(|modified| modified < written_after)
        {
            continue;
        }
        found.insert(entry.path());
    }
    Ok(found)
}

/// Reads what `path` gained since `followed` was last read into `newest`, within `budget`.
fn follow(
    path: &Path,
    followed: &mut Followed,
    metadata: &Metadata,
    modified: Option<Timestamp>,
    newest: &mut Option<Snapshot>,
    now: Timestamp,
    budget: &mut u64,
) -> io::Result<()> {
    let size = metadata.len();
    if followed.size == Some(size) {
        return Ok(());
    }
    let is_older_than_newest = match (modified, newest.as_ref()) {
        (Some(modified), Some(newest)) => modified
            .checked_add(TIME_SLACK)
            .is_ok_and(|end| end < newest.observed_at),
        _ => false,
    };
    if followed.size.is_none() && is_older_than_newest {
        // Followed from its end from now on; the next read starts on the last byte, which
        // tells whether a line starts after it.
        *followed = Followed {
            size: Some(size),
            offset: size.saturating_sub(1),
            is_skipping: size > 0,
            ..Followed::default()
        };
        return Ok(());
    }
    let mut file = cm_platform::open_without_links(path)?;
    let identity = cm_platform::file_identity(&file).ok();
    let is_continued = followed.size.is_some_and(|seen| size > seen)
        && (followed.identity.is_none() || followed.identity == identity)
        && size - followed.offset <= TAIL + 1;
    if !is_continued {
        let start = size.saturating_sub(TAIL);
        *followed = Followed {
            // Starting on the byte before the tail tells whether a line starts there.
            offset: start.saturating_sub(1),
            is_skipping: start > 0,
            ..Followed::default()
        };
    }
    let wanted = size - followed.offset;
    if wanted > *budget {
        return Ok(());
    }
    *budget -= wanted;
    if followed.offset > 0 && !followed.origin.is_known {
        followed.origin = Origin::of_first_line(&first_line(&mut file, budget)?);
    }
    file.seek(SeekFrom::Start(followed.offset))?;
    let mut remaining = file.take(wanted);
    let mut chunk = vec![0; CHUNK];
    loop {
        let count = remaining.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        followed.feed(&chunk[..count], newest, now);
        followed.offset += count as u64;
    }
    followed.size = Some(followed.offset);
    followed.identity = identity;
    Ok(())
}

/// The file's first line, when it ends within [`MAX_LINE`]; empty otherwise.
fn first_line(file: &mut File, budget: &mut u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut line = Vec::new();
    let mut chunk = vec![0; CHUNK];
    while line.len() < MAX_LINE {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        *budget = budget.saturating_sub(count as u64);
        if let Some(end) = chunk[..count].iter().position(|byte| *byte == b'\n') {
            line.extend_from_slice(&chunk[..end]);
            return Ok(line);
        }
        line.extend_from_slice(&chunk[..count]);
    }
    Ok(Vec::new())
}

impl Followed {
    /// Takes the complete lines of `chunk`, keeping an unfinished one for the next.
    fn feed(&mut self, mut chunk: &[u8], newest: &mut Option<Snapshot>, now: Timestamp) {
        while let Some(end) = chunk.iter().position(|byte| *byte == b'\n') {
            let line = &chunk[..end];
            chunk = &chunk[end + 1..];
            if self.is_skipping {
                self.is_skipping = false;
                self.partial.clear();
            } else if self.partial.is_empty() {
                if line.len() <= MAX_LINE {
                    take(line, &mut self.origin, newest, now);
                }
            } else {
                if self.partial.len() + line.len() <= MAX_LINE {
                    self.partial.extend_from_slice(line);
                    take(&self.partial, &mut self.origin, newest, now);
                }
                self.partial.clear();
            }
        }
        if self.is_skipping {
            return;
        }
        if self.partial.len() + chunk.len() > MAX_LINE {
            self.partial = Vec::new();
            self.is_skipping = true;
        } else {
            self.partial.extend_from_slice(chunk);
        }
    }
}

/// A line written this far ahead of this computer's clock is not believed: a clock set back,
/// a virtual machine's drift, a Codex home shared with another computer. Kept, it would read as
/// newer than every later reading.
const AHEAD_TOLERATED: SignedDuration = SignedDuration::from_mins(5);
static HAS_SEEN_FUTURE: AtomicBool = AtomicBool::new(false);

fn take(line: &[u8], origin: &mut Origin, newest: &mut Option<Snapshot>, now: Timestamp) {
    let Some((at, windows)) = lines::limits(line, origin) else {
        return;
    };
    if at > now + AHEAD_TOLERATED {
        if !HAS_SEEN_FUTURE.swap(true, Ordering::Relaxed) {
            tracing::info!("a codex record is dated ahead of this computer's clock; skipped");
        }
        return;
    }
    let observed_at = at.min(now);
    if newest
        .as_ref()
        .is_none_or(|kept| observed_at > kept.observed_at)
    {
        *newest = Some(Snapshot::new(
            TeamQuotaSource::CodexRecords,
            observed_at,
            windows,
        ));
    }
}

/// The start of the recent days before `now`.
fn recent_since(now: Timestamp) -> Timestamp {
    now.checked_sub(SignedDuration::from_hours(24 * RECENT_DAYS))
        .unwrap_or(Timestamp::MIN)
}

fn modified_at(metadata: &Metadata) -> Option<Timestamp> {
    Timestamp::try_from(metadata.modified().ok()?).ok()
}

#[cfg(test)]
#[path = "codex_records_tests.rs"]
mod tests;
