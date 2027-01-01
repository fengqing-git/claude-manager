//! A file of one JSON object a line, which lines are added to. One that was cut short, as by a
//! computer that went off, is no line and spoils none of the others.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use cm_chat::agy::AgySaid;
use cm_chat::agy::past::AgyTurn;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

/// A file of another format is not read, and is made anew.
const FORMAT: u32 = 1;
/// A longer file is none that this module wrote.
const MAX_READ: u64 = 512 * 1024 * 1024;
/// What may be added to a file, beside as much as it held, before it is made anew.
const ROOM: u64 = 1024 * 1024;
/// What the name of a file begins with that is still being made.
pub(super) const STAGED: &str = ".new-";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Line {
    Begin { format: u32 },
    Cwd(String),
    Said(Box<AgySaid>),
    Turn(AgyTurn),
}

impl From<AgySaid> for Line {
    fn from(said: AgySaid) -> Self {
        Self::Said(Box::new(said))
    }
}

/// The lines of the file at `path`; none where there is no file.
pub(super) fn read(path: &Path) -> io::Result<Vec<Line>> {
    let file = match cm_platform::open_without_links(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        file => file?,
    };
    let mut reader = BufReader::new(file.take(MAX_READ));
    let (mut lines, mut line) = (Vec::new(), Vec::new());
    while reader.read_until(b'\n', &mut line)? > 0 {
        let read = line.strip_suffix(b"\n").map(serde_json::from_slice);
        if let Some(Ok(read)) = read {
            lines.push(read);
        }
        line.clear();
    }
    let is_known = matches!(lines.first(), Some(Line::Begin { format: FORMAT }));
    Ok(if is_known { lines } else { Vec::new() })
}

/// Where a file stands that one writer has for itself.
#[derive(Default)]
pub(super) struct Lines {
    /// How long it is, and may get until it is made anew; none before the first write, and after
    /// one that failed.
    size: Option<(u64, u64)>,
}

impl Lines {
    /// Adds `lines`, or writes `whole`, which has them, where the file is to be made anew.
    pub(super) fn append(
        &mut self,
        path: &Path,
        lines: &[Line],
        whole: impl FnOnce() -> Vec<Line>,
    ) -> io::Result<()> {
        let Some((size, most)) = self.size.take() else {
            return self.replace(path, &whole());
        };
        let mut added = Vec::new();
        for line in lines {
            write(&mut added, line)?;
        }
        let next = size + added.len() as u64;
        if next > most {
            return self.replace(path, &whole());
        }
        let mut file = OpenOptions::new().write(true).open(path)?;
        // Nobody else writes it: what may stand behind that is from a write that failed.
        file.set_len(size)?;
        file.seek(SeekFrom::Start(size))?;
        file.write_all(&added)?;
        file.sync_data()?;
        self.size = Some((next, most));
        Ok(())
    }

    /// Makes the file anew of `lines` alone, in one step.
    pub(super) fn replace(&mut self, path: &Path, lines: &[Line]) -> io::Result<()> {
        self.size = None;
        let size = replace(path, |out| {
            write(out, &Line::Begin { format: FORMAT })?;
            lines.iter().try_for_each(|line| write(out, line))
        })
        .and_then(|()| Ok(std::fs::metadata(path)?.len()))?;
        self.size = Some((size, size * 2 + ROOM));
        Ok(())
    }
}

fn write(out: &mut (impl Write + ?Sized), line: &Line) -> io::Result<()> {
    serde_json::to_writer(&mut *out, line).map_err(io::Error::other)?;
    out.write_all(b"\n")
}

/// Makes the file anew of `lines` alone, in one step. It is there for whoever reads it next, and on
/// the disk when the system sees to that: it is written over and over.
pub(super) fn replace_soon(path: &Path, lines: &[Line]) -> io::Result<()> {
    stage(path, |out| {
        write(out, &Line::Begin { format: FORMAT })?;
        lines.iter().try_for_each(|line| write(out, line))
    })?
    .persist(path)
    .map_err(|error| error.error)?;
    Ok(())
}

/// Puts what `write` writes at `path` in one step, for the person alone, with its folder.
pub(super) fn replace(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let staged = stage(path, write)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    sync_folder(folder)
}

fn stage(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<NamedTempFile> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    cm_platform::create_private_dir_if_missing(folder).map_err(io::Error::other)?;
    let mut staged = tempfile::Builder::new()
        .prefix(STAGED)
        .tempfile_in(folder)?;
    #[cfg(windows)]
    cm_platform::protect_private_file(staged.path(), staged.as_file())?;
    cm_platform::check_private_file(staged.as_file())?;
    let mut out = BufWriter::new(staged.as_file_mut());
    write(&mut out)?;
    out.flush()?;
    drop(out);
    Ok(staged)
}

/// Or the new name may be lost with the power, though not what it stands for.
fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}
