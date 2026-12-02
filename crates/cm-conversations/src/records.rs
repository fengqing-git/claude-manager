//! Where the conversations of one library folder say they started: every record is listed, and
//! only the beginnings of new or changed ones are read.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use crate::{MAX_CWD, transcript_cwd};

/// Records of one folder judged; with more, not all are.
const MAX_RECORDS: usize = 1 << 14;
const BYTES_READ: u64 = 64 << 10;
/// Read of one that says nothing so far, as when it begins with a pasted picture, and of all
/// such in one reading.
const MORE_BYTES_READ: u64 = 16 << 20;
const MORE_BYTES_IN_ALL: u64 = 64 << 20;

/// What tells that a file or folder changed. Not to be forged by whoever may write it: what the
/// disk notes by itself (`changed`) counts beside the time of its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// The disk and the file on it.
    pub identity: (u64, u64),
    pub length: u64,
    /// Nanoseconds since 1970, or whichever time the disk gives.
    pub modified: i128,
    pub changed: i128,
}

impl Stamp {
    /// Of a file or folder on a Unix computer.
    #[cfg(unix)]
    pub fn of(metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt as _;

        Self {
            identity: (metadata.dev(), metadata.ino()),
            length: metadata.len(),
            modified: nanoseconds(metadata.mtime(), metadata.mtime_nsec()),
            changed: nanoseconds(metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

impl Stamp {
    fn is_same_file(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

/// A Unix time as a [`Stamp`] gives it.
pub fn nanoseconds(seconds: i64, rest: i64) -> i128 {
    i128::from(seconds) * 1_000_000_000 + i128::from(rest)
}

/// A library folder as a file server reaches it.
pub trait Source {
    /// Of the folder itself.
    fn stamp(&self) -> io::Result<Stamp>;
    /// Its records (see [`crate::is_protected`]) that are plain files; `None` when there are more
    /// than `limit`, or too many entries to look for them.
    fn records(&self, limit: usize) -> io::Result<Option<Vec<(String, Stamp)>>>;
    /// `None` when it is gone or no plain file any more.
    fn record(&self, name: &str) -> io::Result<Option<Stamp>>;
    /// Opened, with its stamp when opened. `None` as for [`Source::record`].
    fn open(&self, name: &str) -> io::Result<Option<(File, Stamp)>>;
}

/// What the conversations of a folder say of where they started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    /// Each working directory once.
    pub cwds: BTreeSet<Arc<str>>,
    /// One of them said nothing in what was read, and has more.
    pub has_unsaid: bool,
    /// All were read.
    pub is_complete: bool,
}

/// What one record says.
#[derive(Debug, Clone)]
enum Word {
    Cwd(Arc<str>),
    /// Nothing, to its end.
    Nothing,
    /// Nothing in what was read of it.
    Unsaid,
}

/// The records of one folder, as they were last read.
#[derive(Debug, Default)]
pub(crate) struct Records {
    known: HashMap<String, (Stamp, Word)>,
    /// Those of `known` that have not said where they started.
    silent: Vec<(String, Stamp)>,
}

impl Records {
    /// Reads what is new or has changed in `source`.
    pub(crate) fn read(&mut self, source: &impl Source) -> io::Result<Said> {
        let Some(listed) = source.records(MAX_RECORDS)? else {
            return Ok(Said::default());
        };
        let mut before = std::mem::take(&mut self.known);
        self.silent.clear();
        let mut more = MORE_BYTES_IN_ALL;
        let mut said = Said {
            is_complete: true,
            ..Said::default()
        };
        for (name, stamp) in listed {
            let found = match before.remove(&name) {
                Some(kept) if kept.0 == stamp => Some(kept),
                kept => match source.open(&name) {
                    Ok(Some((file, stamp))) => Some((stamp, word(&file, &stamp, &mut more))),
                    Ok(None) => None,
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        said.is_complete = false;
                        None
                    }
                    // What it said stands until it can be opened again.
                    Err(_)
                        if kept
                            .as_ref()
                            .is_some_and(|kept| kept.0.is_same_file(&stamp)) =>
                    {
                        kept
                    }
                    Err(error) => {
                        self.known.extend(before);
                        return Err(error);
                    }
                },
            };
            let Some((stamp, mut word)) = found else {
                continue;
            };
            match &mut word {
                Word::Cwd(cwd) => match said.cwds.get(cwd) {
                    Some(same) => *cwd = Arc::clone(same),
                    None => {
                        said.cwds.insert(Arc::clone(cwd));
                    }
                },
                Word::Unsaid | Word::Nothing => {
                    said.has_unsaid |= matches!(word, Word::Unsaid);
                    self.silent.push((name.clone(), stamp));
                }
            }
            self.known.insert(name, (stamp, word));
        }
        Ok(said)
    }

    pub(crate) fn len(&self) -> usize {
        self.known.len()
    }

    /// Whether a record that has said nothing yet may say something now.
    pub(crate) fn has_news(&self, source: &impl Source) -> io::Result<bool> {
        for (name, stamp) in &self.silent {
            if source.record(name)? != Some(*stamp) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn word(mut file: &File, stamp: &Stamp, more: &mut u64) -> Word {
    if let Some(cwd) = transcript_cwd(file, BYTES_READ) {
        return said(&cwd);
    }
    if stamp.length <= BYTES_READ {
        return Word::Nothing;
    }
    let limit = MORE_BYTES_READ.min(stamp.length);
    if limit > *more || file.seek(SeekFrom::Start(0)).is_err() {
        return Word::Unsaid;
    }
    *more -= limit;
    match transcript_cwd(file.by_ref(), limit) {
        Some(cwd) => said(&cwd),
        None if stamp.length <= limit => Word::Nothing,
        None => Word::Unsaid,
    }
}

/// One too long to be a folder's is kept as none, which is elsewhere.
fn said(cwd: &str) -> Word {
    Word::Cwd(if cwd.len() > MAX_CWD { "" } else { cwd }.into())
}
