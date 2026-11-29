//! The ends of log files, read without following links and without reading whole files.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use cm_platform::open_without_links;

/// The last lines come from at most this much of the end of a file.
const TAIL_BYTES: u64 = 512 * 1024;

/// The last `count` whole lines of `path`.
pub(super) fn last_lines(path: &Path, count: usize) -> io::Result<String> {
    let mut file = open_without_links(path)?;
    let length = file.metadata()?.len();
    let start = length.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    // The first line read from the middle of the file is only part of one.
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let kept = &lines[lines.len().saturating_sub(count)..];
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

/// The latest `daemon.YYYY-MM-DD.log` in `dir`: the names sort by date.
pub(super) fn newest_daemon_log(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("daemon.")
                && name.ends_with(".log")
                && entry.file_type().is_ok_and(|kind| kind.is_file())
        })
        .map(|entry| entry.path())
        .max()
}
