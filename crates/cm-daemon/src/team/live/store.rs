//! A task's transcript on disk, next to its report in the main account's folder: one event per
//! line in `<job>.events.jsonl`, appended. Past [`SEGMENT_BYTES`] that file becomes
//! `<job>.events.old.jsonl`, replacing the older one, whose events are dropped: a task keeps
//! about twice that at most, and a restarted daemon reads it back. Blocking throughout.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use cm_proto::TeamJobEvent;

/// Largest file before it is set aside for a new one.
pub(super) const SEGMENT_BYTES: u64 = 10 * 1024 * 1024;
/// Most bytes of events one page holds; the IPC frame is 16 MiB.
pub(super) const MAX_PAGE_BYTES: usize = 6 * 1024 * 1024;
/// How far from the end the last event is looked for.
const TAIL_BYTES: u64 = 1024 * 1024;

pub(super) fn current(folder: &Path, job: &str) -> PathBuf {
    folder.join(format!("{job}.events.jsonl"))
}

fn older(folder: &Path, job: &str) -> PathBuf {
    folder.join(format!("{job}.events.old.jsonl"))
}

/// Appends whole lines, setting the current file aside first when they would take it past
/// its size. Says whether it did.
pub(super) fn append(folder: &Path, job: &str, lines: &[u8]) -> io::Result<bool> {
    fs::create_dir_all(folder)?;
    let path = current(folder, job);
    let size = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(io::Error::other("the transcript is a symbolic link"));
        }
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    let is_rotated = size > 0 && size + lines.len() as u64 > SEGMENT_BYTES;
    if is_rotated {
        fs::rename(&path, older(folder, job))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&path)?;
    // A line a crash cut short must not swallow the next event.
    if !is_rotated && size > 0 {
        let mut last = [0_u8];
        file.seek(SeekFrom::Start(size - 1))?;
        file.read_exact(&mut last)?;
        if last[0] != b'\n' {
            file.write_all(b"\n")?;
        }
    }
    file.write_all(lines)?;
    Ok(is_rotated)
}

/// The first and the last `seq` kept, read from the edges of the files only.
pub(super) fn edges(folder: &Path, job: &str) -> (Option<u64>, Option<u64>) {
    let (older, current) = (older(folder, job), current(folder, job));
    let first = first_seq(&older).or_else(|| first_seq(&current));
    let last = last_seq(&current).or_else(|| last_seq(&older));
    (first, last)
}

/// Removes both files; nothing to do when they are not there.
pub(super) fn remove(folder: &Path, job: &str) {
    for path in [current(folder, job), older(folder, job)] {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(job, error = %crate::errors::Chain(&error), "could not remove a task transcript");
            }
        }
    }
}

/// Which events a page holds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Page {
    pub(super) after: Option<u64>,
    pub(super) before: Option<u64>,
    pub(super) limit: usize,
}

#[derive(Debug, Default)]
pub(super) struct Paged {
    pub(super) events: Vec<TeamJobEvent>,
    pub(super) has_earlier: bool,
    pub(super) has_later: bool,
}

/// The events `page` asks for, oldest first: the first ones after `after`, otherwise the
/// last ones (before `before`). Unreadable lines, such as one cut short by a crash, are
/// skipped.
pub(super) fn page(folder: &Path, job: &str, page: Page) -> io::Result<Paged> {
    let mut kept: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
    let (mut has_earlier, mut has_later) = (false, false);
    let mut bytes = 0_usize;
    'files: for path in [older(folder, job), current(folder, job)] {
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for line in BufReader::new(file).split(b'\n') {
            let line = line?;
            let Some(seq) = seq_of(&line) else {
                continue;
            };
            if page.after.is_some_and(|after| seq <= after) {
                has_earlier = true;
                continue;
            }
            if page.before.is_some_and(|before| seq >= before) {
                has_later = true;
                continue;
            }
            if page.after.is_some() {
                if kept.len() >= page.limit || bytes + line.len() > MAX_PAGE_BYTES {
                    has_later = true;
                    break 'files;
                }
                bytes += line.len();
                kept.push_back((seq, line));
            } else {
                bytes += line.len();
                kept.push_back((seq, line));
                while kept.len() > page.limit || (bytes > MAX_PAGE_BYTES && kept.len() > 1) {
                    if let Some((_, dropped)) = kept.pop_front() {
                        bytes -= dropped.len();
                    }
                    has_earlier = true;
                }
            }
        }
    }
    let events = kept
        .into_iter()
        .filter_map(|(_, line)| serde_json::from_slice(&line).ok())
        .collect();
    Ok(Paged {
        events,
        has_earlier,
        has_later,
    })
}

/// `{"seq":12,…`: events are written with their `seq` first, so it is read without parsing
/// the rest.
fn seq_of(line: &[u8]) -> Option<u64> {
    let rest = line.strip_prefix(b"{\"seq\":")?;
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits == 0 || digits > 19 {
        return None;
    }
    std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()
}

fn first_seq(path: &Path) -> Option<u64> {
    let file = File::open(path).ok()?;
    BufReader::new(file.take(TAIL_BYTES))
        .split(b'\n')
        .map_while(Result::ok)
        .find_map(|line| seq_of(&line))
}

fn last_seq(path: &Path) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    tail.split(|byte| *byte == b'\n')
        // A cut-short last line is not an event; `seq_of` alone would accept it.
        .filter(|line| serde_json::from_slice::<serde_json::Value>(line).is_ok())
        .filter_map(seq_of)
        .next_back()
}

#[cfg(test)]
mod tests {
    use cm_proto::{TeamJobItem, TeamOutputStream};

    use super::*;

    fn event(seq: u64, text: &str) -> Vec<u8> {
        let event = TeamJobEvent {
            seq,
            at: "2026-11-17T10:00:00Z".parse().unwrap(),
            item: TeamJobItem::Output {
                stream: TeamOutputStream::Stdout,
                text: text.to_owned(),
            },
        };
        let mut line = serde_json::to_vec(&event).unwrap();
        line.push(b'\n');
        line
    }

    fn seqs(paged: &Paged) -> Vec<u64> {
        paged.events.iter().map(|event| event.seq).collect()
    }

    #[test]
    fn pages_come_from_the_end_after_a_seq_or_before_one() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<u8> = (1..=10).flat_map(|seq| event(seq, "x")).collect();
        append(dir.path(), "t1", &lines).unwrap();
        let latest = page(
            dir.path(),
            "t1",
            Page {
                after: None,
                before: None,
                limit: 3,
            },
        )
        .unwrap();
        assert_eq!(seqs(&latest), [8, 9, 10]);
        assert!(latest.has_earlier && !latest.has_later);
        let after = page(
            dir.path(),
            "t1",
            Page {
                after: Some(4),
                before: None,
                limit: 3,
            },
        )
        .unwrap();
        assert_eq!(seqs(&after), [5, 6, 7]);
        assert!(after.has_earlier && after.has_later);
        let before = page(
            dir.path(),
            "t1",
            Page {
                after: None,
                before: Some(4),
                limit: 10,
            },
        )
        .unwrap();
        assert_eq!(seqs(&before), [1, 2, 3]);
        assert!(!before.has_earlier && before.has_later);
        assert_eq!(edges(dir.path(), "t1"), (Some(1), Some(10)));
    }

    #[test]
    fn a_full_file_is_set_aside_and_the_one_before_it_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let big = "y".repeat(200 * 1024);
        let mut rotations = 0;
        for seq in 1..=125 {
            if append(dir.path(), "t1", &event(seq, &big)).unwrap() {
                rotations += 1;
            }
        }
        assert_eq!(rotations, 2);
        let (first, last) = edges(dir.path(), "t1");
        assert_eq!(last, Some(125));
        assert!(first.unwrap() > 1, "the oldest events are gone: {first:?}");
        let total: u64 = [current(dir.path(), "t1"), older(dir.path(), "t1")]
            .iter()
            .map(|path| fs::metadata(path).unwrap().len())
            .sum();
        assert!(total <= 2 * SEGMENT_BYTES, "{total}");
        let all = page(
            dir.path(),
            "t1",
            Page {
                after: Some(0),
                before: None,
                limit: 1000,
            },
        )
        .unwrap();
        assert_eq!(all.events.first().map(|event| event.seq), first);
        assert!(all.has_later, "a page stops at its size");
        remove(dir.path(), "t1");
        assert_eq!(edges(dir.path(), "t1"), (None, None));
    }

    #[test]
    fn a_line_cut_short_by_a_crash_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let mut lines: Vec<u8> = (1..=3).flat_map(|seq| event(seq, "x")).collect();
        lines.extend_from_slice(b"{\"seq\":4,\"at\":\"2026-");
        append(dir.path(), "t1", &lines).unwrap();
        assert_eq!(edges(dir.path(), "t1"), (Some(1), Some(3)));
        let all = page(
            dir.path(),
            "t1",
            Page {
                after: None,
                before: None,
                limit: 10,
            },
        )
        .unwrap();
        assert_eq!(seqs(&all), [1, 2, 3]);
        // The next write starts on a line of its own.
        append(dir.path(), "t1", &event(4, "again")).unwrap();
        let all = page(
            dir.path(),
            "t1",
            Page {
                after: None,
                before: None,
                limit: 10,
            },
        )
        .unwrap();
        assert_eq!(seqs(&all), [1, 2, 3, 4]);
        assert_eq!(edges(dir.path(), "t1"), (Some(1), Some(4)));
    }
}
