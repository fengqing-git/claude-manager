//! What a held chat's bridge printed, on disk for a window that attaches later: its output
//! cut into whole lines numbered from 1, in `bridge.jsonl` in the folder the caller gives.
//! Past [`SEGMENT_BYTES`] that file becomes `bridge.old.jsonl`, replacing the older one, as
//! the team live store does: about twice that is kept. The files hold what the chat showed,
//! so they are the owner's alone and nothing of their contents is logged. Blocking
//! throughout.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Largest file before it is set aside for a new one.
pub(crate) const SEGMENT_BYTES: u64 = 16 * 1024 * 1024;
/// Longest line kept, the bridge's own `MAX_LINE`: a longer one becomes the notice the bridge
/// writes in its place.
pub(crate) const MAX_LINE_BYTES: usize = 1024 * 1024;

const CURRENT: &str = "bridge.jsonl";
const OLDER: &str = "bridge.old.jsonl";

#[derive(Debug, thiserror::Error)]
pub(crate) enum LineLogError {
    #[error("could not make the bridge log's folder")]
    Folder(#[source] cm_platform::PathsError),
    #[error("could not {action} the bridge log")]
    Io {
        action: &'static str,
        #[source]
        source: io::Error,
    },
}

fn failed(action: &'static str) -> impl FnOnce(io::Error) -> LineLogError {
    move |source| LineLogError::Io { action, source }
}

/// Lines a call added, or a page of lines read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lines {
    /// The number of the first line here.
    pub(crate) from: u64,
    pub(crate) count: u64,
    /// The lines, each ending with `\n`.
    pub(crate) bytes: Vec<u8>,
}

/// A page of [`LineLog::read`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinePage {
    /// From one past `after`, or from `first` when that is later.
    pub(crate) lines: Lines,
    /// The oldest line number still kept.
    pub(crate) first: u64,
    /// The number the next line will get.
    pub(crate) next: u64,
}

/// A line still waiting for its end.
#[derive(Debug)]
enum Partial {
    Kept(Vec<u8>),
    /// Past [`MAX_LINE_BYTES`]: only its length is counted.
    Dropped(usize),
}

pub(crate) struct LineLog {
    folder: PathBuf,
    segment_bytes: u64,
    /// The current file, once a line was written to it.
    file: Option<File>,
    current_bytes: u64,
    current_first: u64,
    older_first: Option<u64>,
    next: u64,
    partial: Partial,
}

impl LineLog {
    /// An empty log in `folder`, made owner-only; a log left there before is removed.
    pub(crate) fn create(folder: PathBuf) -> Result<Self, LineLogError> {
        Self::with_segment(folder, SEGMENT_BYTES)
    }

    fn with_segment(folder: PathBuf, segment_bytes: u64) -> Result<Self, LineLogError> {
        cm_platform::create_private_dir(&folder).map_err(LineLogError::Folder)?;
        remove_files(&folder)?;
        Ok(Self {
            folder,
            segment_bytes,
            file: None,
            current_bytes: 0,
            current_first: 1,
            older_first: None,
            next: 1,
            partial: Partial::Kept(Vec::new()),
        })
    }

    /// The oldest line number still kept.
    pub(crate) fn first(&self) -> u64 {
        self.older_first.unwrap_or(self.current_first)
    }

    /// The number the next line will get.
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    /// Adds the bridge's output, cut anywhere, and gives back the lines it finished. On an
    /// error those lines are lost, and the numbers go on as if they had not come.
    pub(crate) fn append(&mut self, bytes: &[u8]) -> Result<Lines, LineLogError> {
        let mut lines = Lines {
            from: self.next,
            count: 0,
            bytes: Vec::new(),
        };
        let mut pieces = bytes.split(|&byte| byte == b'\n');
        let last = pieces.next_back().unwrap_or_default();
        for piece in pieces {
            match std::mem::replace(&mut self.partial, Partial::Kept(Vec::new())) {
                Partial::Kept(start) if start.len() + piece.len() <= MAX_LINE_BYTES => {
                    lines.bytes.extend_from_slice(&start);
                    lines.bytes.extend_from_slice(piece);
                }
                Partial::Kept(start) => dropped(&mut lines.bytes, start.len() + piece.len()),
                Partial::Dropped(length) => dropped(&mut lines.bytes, length + piece.len()),
            }
            lines.bytes.push(b'\n');
            lines.count += 1;
        }
        self.partial = match std::mem::replace(&mut self.partial, Partial::Dropped(0)) {
            Partial::Kept(mut start) if start.len() + last.len() <= MAX_LINE_BYTES => {
                start.extend_from_slice(last);
                Partial::Kept(start)
            }
            Partial::Kept(start) => Partial::Dropped(start.len() + last.len()),
            Partial::Dropped(length) => Partial::Dropped(length + last.len()),
        };
        self.write(&lines)?;
        Ok(lines)
    }

    /// Lines after number `after`, oldest first, from `first` when `after` is older; about
    /// `max_bytes` of them, and at least one when there is one.
    pub(crate) fn read(&self, after: u64, max_bytes: usize) -> Result<LinePage, LineLogError> {
        let first = self.first();
        let from = after.saturating_add(1).max(first);
        let mut lines = Lines {
            from,
            count: 0,
            bytes: Vec::new(),
        };
        let segments = [
            self.older_first
                .map(|start| (OLDER, start, self.current_first)),
            Some((CURRENT, self.current_first, self.next)),
        ];
        for (name, start, end) in segments.into_iter().flatten() {
            let mut at = lines.from + lines.count;
            if at >= end {
                continue;
            }
            if at < start {
                // The older file lost lines: the page stops before the gap, or starts after it.
                if lines.count > 0 {
                    break;
                }
                lines.from = start;
                at = start;
            }
            let is_full = read_segment(
                &self.folder.join(name),
                at - start,
                end - at,
                max_bytes,
                &mut lines,
            )
            .map_err(failed("read"))?;
            if is_full {
                break;
            }
        }
        Ok(LinePage {
            lines,
            first,
            next: self.next,
        })
    }

    /// Removes the files, and the folder when nothing else is in it.
    pub(crate) fn remove(mut self) -> Result<(), LineLogError> {
        // Windows removes neither an open file's folder nor, at once, the file.
        self.file = None;
        remove_files(&self.folder)?;
        match fs::remove_dir(&self.folder) {
            Err(error)
                if !matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                ) =>
            {
                Err(failed("remove")(error))
            }
            _ => Ok(()),
        }
    }

    fn write(&mut self, lines: &Lines) -> Result<(), LineLogError> {
        if lines.count == 0 {
            return Ok(());
        }
        let length = lines.bytes.len() as u64;
        if self.current_bytes > 0 && self.current_bytes + length > self.segment_bytes {
            self.file = None;
            fs::rename(self.folder.join(CURRENT), self.folder.join(OLDER))
                .map_err(failed("set aside"))?;
            self.older_first = Some(self.current_first);
            self.current_first = self.next;
            self.current_bytes = 0;
        }
        let file = match &mut self.file {
            Some(file) => file,
            slot => {
                let path = self.folder.join(CURRENT);
                slot.insert(open_segment(&path, self.current_bytes).map_err(failed("open"))?)
            }
        };
        if let Err(error) = file.write_all(&lines.bytes) {
            // Cut a line written in part, so the numbers of the next ones stay right; when
            // that fails too, opening the file again does.
            if file.set_len(self.current_bytes).is_err() {
                self.file = None;
            }
            return Err(failed("write")(error));
        }
        self.current_bytes += length;
        self.next += lines.count;
        Ok(())
    }
}

/// The bridge's own notice for a line too long to send, `guest/claude-gui/bridge.py` `emit`.
fn dropped(bytes: &mut Vec<u8>, length: usize) {
    bytes.extend_from_slice(format!("{{\"type\": \"dropped\", \"bytes\": {length}}}").as_bytes());
}

/// Appends up to `count` lines of `path`, skipping the first `skip`, while they fit
/// `max_bytes`; says whether the page is full. A missing file has no lines.
fn read_segment(
    path: &Path,
    skip: u64,
    count: u64,
    max_bytes: usize,
    lines: &mut Lines,
) -> io::Result<bool> {
    let file = match cm_platform::open_without_links(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut index = 0;
    while index < skip + count {
        line.clear();
        // Lines were written at most this long; a longer one is not one of them.
        (&mut reader)
            .take(MAX_LINE_BYTES as u64 + 64)
            .read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Ok(false);
        }
        if index >= skip {
            if lines.count > 0 && lines.bytes.len() + line.len() > max_bytes {
                return Ok(true);
            }
            lines.bytes.extend_from_slice(&line);
            lines.count += 1;
        }
        index += 1;
    }
    Ok(false)
}

/// The current file, owner-only, cut to the `length` written to it and ready to write after.
/// Not opened to append: Windows does not let such a file be cut.
fn open_segment(path: &Path, length: u64) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: a link is opened, and refused below, not followed.
        options.custom_flags(0x0020_0000);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(windows)]
    cm_platform::protect_private_file(path, &file)?;
    cm_platform::check_private_file(&file)?;
    file.set_len(length)?;
    file.seek(SeekFrom::Start(length))?;
    Ok(file)
}

fn remove_files(folder: &Path) -> Result<(), LineLogError> {
    for name in [CURRENT, OLDER] {
        match fs::remove_file(folder.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(failed("remove")(error));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "line_log_tests.rs"]
mod tests;
