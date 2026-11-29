//! Reading a page's files from an account's Linux. A small program runs there, as the daemon's
//! own exec session: it opens the given path without following a link at its end, and walks a
//! folder through directory handles, opening every entry without following links and without
//! waiting on a pipe. Inside the folder it skips every entry whose name starts with a dot (the
//! given path itself may be, or be inside, such a folder), refuses links and anything that is
//! not a regular file or folder, keeps to the limits, and writes the files out framed. Linux
//! resolves the given path itself, so nothing outside what that Linux already sees is reached.
//! The daemon enforces the same limits again on what arrives.

use std::time::Duration;

use super::rules::{
    self, MAX_DEPTH, MAX_ENTRIES, MAX_FILE_BYTES, MAX_FILES, MAX_PAGE_BYTES, MAX_PATH_CHARS,
};
use crate::mcp::{GuestProcess, Launcher, ToGuest};

/// How long reading a whole page may take.
const READ_LIMIT: Duration = Duration::from_secs(60);
const PYTHON: &str = "/usr/bin/python3";
/// The longest path record: Linux names are at most 255 bytes and the walk stops at 8 levels.
const MAX_PATH_RECORD: usize = 4096;
/// The reader sends a file's bytes 64 KiB at a time.
const MAX_DATA_RECORD: usize = 64 * 1024;
/// How much of a name from Linux a message quotes; cut before it is decoded.
const SHOWN_BYTES: usize = 512;
/// Dot-entries an answer names; the rest are only counted.
pub(crate) const SKIPPED_SHOWN: usize = 10;

/// Records are a tag, a 4-byte big-endian length and that many bytes: `K` what the path is
/// (`file` or `dir`), `F` a file's size (8 bytes, big-endian) and relative path, `D` its bytes
/// (never more than that size), `S` a skipped dot-entry, `X` a refusal (`<reason> <path>`)
/// that ends the walk, `Z` the end. A file is read up to the size it had when opened.
const READER: &str = r"
import errno, os, stat, sys
root = sys.argv[1]
max_files, max_file, max_total, max_depth, max_entries = (int(value) for value in sys.argv[2:7])
out = sys.stdout.buffer
FILE = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC | getattr(os, 'O_NOCTTY', 0)
FOLDER = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY | os.O_CLOEXEC
counts = {'files': 0, 'total': 0, 'entries': 0}

def record(tag, payload=b''):
    out.write(tag + len(payload).to_bytes(4, 'big') + payload)

def refuse(reason, path=b''):
    record(b'X', reason.encode() + b' ' + path)
    out.flush()
    sys.exit(0)

def opened(name, flags, folder, path):
    try:
        return os.open(name, flags, dir_fd=folder)
    except FileNotFoundError:
        refuse('missing', path)
    except OSError as error:
        if error.errno == errno.ELOOP:
            refuse('link', path)
        if error.errno in (errno.ENXIO, errno.ENOTDIR, errno.EISDIR):
            refuse('special', path)
        refuse('unreadable', path)

def send(fd, path):
    info = os.fstat(fd)
    if not stat.S_ISREG(info.st_mode):
        refuse('special', path)
    if info.st_size > max_file:
        refuse('size', path)
    counts['files'] += 1
    if counts['files'] > max_files:
        refuse('files', path)
    counts['total'] += info.st_size
    if counts['total'] > max_total:
        refuse('total', path)
    record(b'F', info.st_size.to_bytes(8, 'big') + path)
    left = info.st_size
    while left:
        try:
            chunk = os.read(fd, min(65536, left))
        except OSError:
            refuse('unreadable', path)
        if not chunk:
            break
        left -= len(chunk)
        record(b'D', chunk)
    os.close(fd)

def walk(folder, prefix, depth):
    try:
        entries = sorted(os.scandir(folder), key=lambda entry: entry.name)
    except OSError:
        refuse('unreadable', prefix.rstrip(b'/'))
    for entry in entries:
        name = os.fsencode(entry.name)
        path = prefix + name
        counts['entries'] += 1
        if counts['entries'] > max_entries:
            refuse('entries', path)
        if name.startswith(b'.'):
            record(b'S', path)
            continue
        if entry.is_symlink():
            refuse('link', path)
        if entry.is_dir(follow_symlinks=False):
            if depth + 1 >= max_depth:
                refuse('depth', path)
            inner = opened(entry.name, FOLDER, folder, path)
            walk(inner, path + b'/', depth + 1)
            os.close(inner)
        elif entry.is_file(follow_symlinks=False):
            send(opened(entry.name, FILE, folder, path), path)
        else:
            refuse('special', path)

try:
    top = os.open(root, FILE)
except FileNotFoundError:
    refuse('missing')
except OSError as error:
    refuse('link' if error.errno == errno.ELOOP else 'unreadable')
info = os.fstat(top)
if stat.S_ISDIR(info.st_mode):
    record(b'K', b'dir')
    walk(top, b'', 0)
elif stat.S_ISREG(info.st_mode):
    record(b'K', b'file')
    if not root.lower().endswith(('.html', '.htm')):
        refuse('notpage')
    send(top, b'index.html')
else:
    refuse('special')
record(b'Z')
out.flush()
";

/// One file of a page, by its path in the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) path: String,
    pub(crate) bytes: Vec<u8>,
}

/// What was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Collected {
    pub(crate) files: Vec<File>,
    /// The first dot-entries left out, by their path in the folder.
    pub(crate) skipped: Vec<String>,
    /// Every dot-entry left out.
    pub(crate) skipped_count: usize,
}

/// Why nothing could be published from a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unreadable {
    /// One entry, by its path in the folder (empty for the given path itself).
    Entry {
        path: String,
        reason: rules::Reason,
    },
    Missing,
    /// A file that is not an HTML page.
    NotPage,
    TooManyFiles,
    TooLarge,
    TooDeep(String),
    TooManyEntries,
    /// Linux refused to read it, or the reader failed.
    Failed(String),
    TimedOut,
}

/// Reads the page at `path` (an absolute Linux path).
pub(crate) async fn read(launcher: &dyn Launcher, path: &str) -> Result<Collected, Unreadable> {
    let argv = vec![
        PYTHON.to_owned(),
        "-I".to_owned(),
        "-c".to_owned(),
        READER.to_owned(),
        path.to_owned(),
        MAX_FILES.to_string(),
        MAX_FILE_BYTES.to_string(),
        MAX_PAGE_BYTES.to_string(),
        MAX_DEPTH.to_string(),
        MAX_ENTRIES.to_string(),
    ];
    let reading = async {
        let GuestProcess {
            input,
            mut output,
            close,
        } = launcher.spawn(argv).await.map_err(|error| {
            tracing::debug!(%error, "could not start reading a page in Linux");
            Unreadable::Failed(String::new())
        })?;
        let _ = input.send(ToGuest::Eof).await;
        let _closing = close.drop_guard();
        let mut frames = Frames::default();
        let mut code = None;
        while let Some(event) = output.recv().await {
            match event {
                cm_ssh::ProcessEvent::Stdout(chunk) => frames.push(&chunk)?,
                cm_ssh::ProcessEvent::Stderr(_) => {}
                cm_ssh::ProcessEvent::Exit(exit) => {
                    code = Some(exit);
                    break;
                }
            }
        }
        if !matches!(code, Some(cm_ssh::Exit::Code(0))) {
            return Err(Unreadable::Failed(String::new()));
        }
        frames.finish()
    };
    tokio::time::timeout(READ_LIMIT, reading)
        .await
        .map_err(|_| Unreadable::TimedOut)?
}

/// Parses the reader's records as they arrive, within the limits. Every record is refused
/// before it is buffered when it is longer than its kind may be, so what Linux sends costs at
/// most the files' declared sizes (reserved once, never grown) plus a record or two.
#[derive(Default)]
struct Frames {
    pending: Vec<u8>,
    read: Collected,
    /// Bytes the last file may still send.
    left: u64,
    /// Every file's declared size together.
    declared: u64,
    is_started: bool,
    is_done: bool,
}

/// The longest payload a record of `tag` may have.
fn longest(tag: u8) -> Option<usize> {
    Some(match tag {
        b'K' => 4,
        b'F' => 8 + MAX_PATH_RECORD,
        b'D' => MAX_DATA_RECORD,
        b'S' => MAX_PATH_RECORD,
        b'X' => 16 + MAX_PATH_RECORD,
        b'Z' => 0,
        _ => return None,
    })
}

impl Frames {
    fn push(&mut self, chunk: &[u8]) -> Result<(), Unreadable> {
        let mut pending = std::mem::take(&mut self.pending);
        pending.extend_from_slice(chunk);
        let used = self.parse(&pending)?;
        pending.drain(..used);
        self.pending = pending;
        Ok(())
    }

    /// Takes the whole records at the start of `bytes`; answers how many bytes they were.
    fn parse(&mut self, bytes: &[u8]) -> Result<usize, Unreadable> {
        let mut start = 0;
        while let Some(&[tag, a, b, c, d]) = bytes.get(start..start + 5) {
            let length = usize::try_from(u32::from_be_bytes([a, b, c, d])).map_err(|_| broken())?;
            if longest(tag).is_none_or(|longest| length > longest) {
                return Err(broken());
            }
            let Some(payload) = bytes.get(start + 5..start + 5 + length) else {
                break;
            };
            self.record(tag, payload)?;
            start += 5 + length;
        }
        Ok(start)
    }

    fn record(&mut self, tag: u8, payload: &[u8]) -> Result<(), Unreadable> {
        if self.is_done {
            return Err(broken());
        }
        match tag {
            b'K' if !self.is_started && matches!(payload, b"dir" | b"file") => {
                self.is_started = true;
            }
            b'F' if self.is_started => self.file(payload)?,
            b'D' if payload.len() as u64 <= self.left => {
                let file = self.read.files.last_mut().ok_or_else(broken)?;
                self.left -= payload.len() as u64;
                file.bytes.extend_from_slice(payload);
            }
            b'S' if self.is_started => {
                self.read.skipped_count += 1;
                if self.read.skipped_count > MAX_ENTRIES {
                    return Err(Unreadable::TooManyEntries);
                }
                if self.read.skipped.len() < SKIPPED_SHOWN {
                    self.read.skipped.push(lossy(payload));
                }
            }
            b'X' => return Err(refusal(payload)),
            b'Z' if self.is_started => self.is_done = true,
            _ => return Err(broken()),
        }
        Ok(())
    }

    /// A file starts: its size is checked against the limits and its room reserved at once.
    fn file(&mut self, payload: &[u8]) -> Result<(), Unreadable> {
        let (size, path) = payload.split_first_chunk::<8>().ok_or_else(broken)?;
        let size = u64::from_be_bytes(*size);
        if self.read.files.len() >= MAX_FILES {
            return Err(Unreadable::TooManyFiles);
        }
        let path = match std::str::from_utf8(path) {
            Ok(path) if path.len() <= MAX_PATH_CHARS => path.to_owned(),
            _ => {
                return Err(Unreadable::Entry {
                    path: lossy(path),
                    reason: rules::Reason::Name,
                });
            }
        };
        if size > MAX_FILE_BYTES {
            return Err(Unreadable::Entry {
                path,
                reason: rules::Reason::Size,
            });
        }
        self.declared += size;
        if self.declared > MAX_PAGE_BYTES {
            return Err(Unreadable::TooLarge);
        }
        let room = usize::try_from(size).map_err(|_| broken())?;
        self.read.files.push(File {
            path,
            bytes: Vec::with_capacity(room),
        });
        self.left = size;
        Ok(())
    }

    fn finish(self) -> Result<Collected, Unreadable> {
        if !self.is_done || !self.pending.is_empty() {
            return Err(broken());
        }
        Ok(self.read)
    }
}

/// Text from Linux as a message may quote it: cut first, then decoded.
fn lossy(bytes: &[u8]) -> String {
    let cut = bytes.get(..SHOWN_BYTES).unwrap_or(bytes);
    String::from_utf8_lossy(cut).into_owned()
}

fn broken() -> Unreadable {
    Unreadable::Failed("the reader's output was not understood".to_owned())
}

fn refusal(payload: &[u8]) -> Unreadable {
    let (reason, path) = match payload.iter().position(|byte| *byte == b' ') {
        Some(at) => (&payload[..at], lossy(&payload[at + 1..])),
        None => (payload, String::new()),
    };
    let entry = |reason| Unreadable::Entry {
        path: path.clone(),
        reason,
    };
    match reason {
        b"missing" if path.is_empty() => Unreadable::Missing,
        b"missing" | b"unreadable" => Unreadable::Failed(path),
        b"link" => entry(rules::Reason::Link),
        b"special" => entry(rules::Reason::Special),
        b"size" => entry(rules::Reason::Size),
        b"files" => Unreadable::TooManyFiles,
        b"total" => Unreadable::TooLarge,
        b"depth" => Unreadable::TooDeep(path),
        b"entries" => Unreadable::TooManyEntries,
        b"notpage" => Unreadable::NotPage,
        _ => broken(),
    }
}

#[cfg(test)]
#[cfg(all(unix, feature = "fake"))]
#[path = "collect_tests.rs"]
mod tests;
