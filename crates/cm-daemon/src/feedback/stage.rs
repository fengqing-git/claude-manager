//! Copies what could be attached into the draft's folder, cleaned: the part of each file worth
//! keeping, decoded and masked line by line. The person sees exactly these copies listed, and
//! only these copies are ever packed.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cm_model::redact::{self, Counts, Scrubber};
use cm_proto::{FeedbackItem, FeedbackItemKind};

use super::collect::{Encoding, Keep, Source};

/// An item copied into the draft.
#[derive(Debug, Clone)]
pub(super) struct Staged {
    pub(super) item: FeedbackItem,
    pub(super) path: PathBuf,
    pub(super) counts: Counts,
}

/// The cleaners for logs and for crash reports, whose long lines are kept.
pub(super) struct Cleaners {
    pub(super) logs: Scrubber,
    pub(super) reports: Scrubber,
}

/// Copies one source; `None` when it vanished or turned out unusable. Blocking.
pub(super) fn source(
    files: &Path,
    source: &Source,
    cleaners: &Cleaners,
) -> io::Result<Option<Staged>> {
    let Some((bytes, truncated)) = read_part(&source.path, source.keep)? else {
        return Ok(None);
    };
    let mut counts = Counts::default();
    let output = match source.encoding {
        Encoding::Binary => bytes,
        Encoding::Utf8 | Encoding::Utf16 => {
            let text = decode(&bytes, source.encoding);
            let text = if truncated {
                whole_lines(&text, source.keep)
            } else {
                &text
            };
            let cleaner = if source.kind == FeedbackItemKind::CrashReport {
                &cleaners.reports
            } else {
                &cleaners.logs
            };
            redact::text(cleaner, text, &mut counts).into_bytes()
        }
    };
    let path = write(files, &source.name, &output)?;
    Ok(Some(Staged {
        item: FeedbackItem {
            name: source.name.clone(),
            kind: source.kind,
            size: output.len() as u64,
            instance: source.instance,
            date: Some(local_date(source.modified)),
            process: source.process.clone(),
            truncated,
            redactions: counts.total(),
        },
        path,
        counts,
    }))
}

/// Cleans and copies text the daemon made itself (the summary, the system check). Blocking.
pub(super) fn generated(
    files: &Path,
    name: &str,
    kind: FeedbackItemKind,
    text: &str,
    cleaner: &Scrubber,
) -> io::Result<Staged> {
    let mut counts = Counts::default();
    let output = redact::text(cleaner, text, &mut counts);
    let path = write(files, name, output.as_bytes())?;
    Ok(Staged {
        item: FeedbackItem {
            name: name.to_owned(),
            kind,
            size: output.len() as u64,
            instance: None,
            date: None,
            process: None,
            truncated: false,
            redactions: counts.total(),
        },
        path,
        counts,
    })
}

/// The newest `limit` bytes of a UTF-8 log as whole lines, opened as `source` opens files (no
/// links, no FIFOs); `None` when it is gone. Blocking.
pub(super) fn log_tail(path: &Path, limit: u64) -> io::Result<Option<String>> {
    let keep = Keep::Tail(limit);
    let Some((bytes, truncated)) = read_part(path, keep)? else {
        return Ok(None);
    };
    let text = decode(&bytes, Encoding::Utf8);
    Ok(Some(if truncated {
        whole_lines(&text, keep).to_owned()
    } else {
        text
    }))
}

/// The bytes to keep and whether the file was longer; never follows a link.
fn read_part(path: &Path, keep: Keep) -> io::Result<Option<(Vec<u8>, bool)>> {
    let mut file = match open_plain(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Ok(None);
    }
    let length = metadata.len();
    let (start, limit) = match keep {
        // One byte more, to tell whether the kept part starts at a line's beginning.
        Keep::Tail(limit) if length > limit => (length - limit - 1, limit + 1),
        Keep::Tail(limit) => (0, limit),
        Keep::Head(limit) => (0, limit),
        Keep::Whole(limit) if length > limit => return Ok(None),
        Keep::Whole(limit) => (0, limit),
    };
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    let truncated = match keep {
        Keep::Tail(kept) | Keep::Head(kept) | Keep::Whole(kept) => length > kept,
    };
    Ok(Some((bytes, truncated)))
}

#[cfg(unix)]
fn open_plain(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(windows)]
fn open_plain(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a link"));
    }
    OpenOptions::new().read(true).open(path)
}

fn decode(bytes: &[u8], encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf16 => {
            let body = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
            let units: Vec<u16> = body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        }
        Encoding::Utf8 | Encoding::Binary => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Drops the line cut in half where the kept part begins (a tail, read from one byte
/// earlier) or ends (a head).
fn whole_lines(text: &str, keep: Keep) -> &str {
    match keep {
        Keep::Tail(_) => text.split_once('\n').map_or(text, |(_, rest)| rest),
        Keep::Head(_) => text.rsplit_once('\n').map_or(text, |(kept, _)| kept),
        Keep::Whole(_) => text,
    }
}

/// Writes a new file under `files` at the report path `name`, readable by this user only.
pub(super) fn write(files: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let path = files.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    file.write_all(bytes)?;
    Ok(path)
}

/// `YYYY-MM-DD` in this computer's time zone.
pub(super) fn local_date(time: SystemTime) -> String {
    jiff::Timestamp::try_from(time)
        .map(|timestamp| {
            timestamp
                .to_zoned(jiff::tz::TimeZone::system())
                .date()
                .to_string()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use cm_model::redact::{Known, LOG_LINE_CHARS, REPORT_LINE_CHARS};

    use super::*;

    fn cleaners() -> Cleaners {
        let known = Known {
            own_email: None,
            homes: vec![],
            hidden: vec!["corp-proxy.test".into()],
        };
        Cleaners {
            logs: Scrubber::new(&known, LOG_LINE_CHARS),
            reports: Scrubber::new(&known, REPORT_LINE_CHARS),
        }
    }

    fn source(path: PathBuf, keep: Keep, encoding: Encoding) -> Source {
        Source {
            name: "logs/daemon/daemon.2026-11-16.log".into(),
            kind: FeedbackItemKind::DaemonLog,
            path,
            instance: None,
            process: None,
            modified: SystemTime::now(),
            keep,
            encoding,
        }
    }

    #[test]
    fn keeps_whole_newest_lines_and_masks_them() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("in.log");
        fs::write(&log, "old line\nvia corp-proxy.test ok\nlast line\n").unwrap();
        let staged = super::source(
            &dir.path().join("files"),
            &source(log, Keep::Tail(33), Encoding::Utf8),
            &cleaners(),
        )
        .unwrap()
        .unwrap();
        let text = fs::read_to_string(&staged.path).unwrap();
        assert_eq!(text, "via <hidden-proxy> ok\nlast line\n");
        assert!(staged.item.truncated);
        assert_eq!(staged.item.redactions, 1);
        assert_eq!(staged.item.size, text.len() as u64);
    }

    #[test]
    fn reads_windows_reports_as_utf16() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("Report.wer");
        let mut bytes = vec![0xff, 0xfe];
        for unit in "AppPath=C:\\x\\corp-proxy.test\r\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&report, bytes).unwrap();
        let mut wer = source(report, Keep::Head(1024), Encoding::Utf16);
        wer.kind = FeedbackItemKind::CrashReport;
        wer.name = "crash/reports/AppCrash_cm-daemon.wer".into();
        let staged = super::source(&dir.path().join("files"), &wer, &cleaners())
            .unwrap()
            .unwrap();
        assert_eq!(
            fs::read_to_string(&staged.path).unwrap(),
            "AppPath=C:\\x\\<hidden-proxy>\r\n"
        );
        assert!(!staged.item.truncated);
    }

    #[test]
    fn missing_and_oversized_files_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        let missing = source(dir.path().join("gone.log"), Keep::Tail(10), Encoding::Utf8);
        assert!(
            super::source(&files, &missing, &cleaners())
                .unwrap()
                .is_none()
        );
        let dump = dir.path().join("a.dmp");
        fs::write(&dump, [0u8; 64]).unwrap();
        let big = source(dump.clone(), Keep::Whole(10), Encoding::Binary);
        assert!(super::source(&files, &big, &cleaners()).unwrap().is_none());
        let mut fits = source(dump, Keep::Whole(64), Encoding::Binary);
        fits.name = "crash/dumps/a.dmp".into();
        let staged = super::source(&files, &fits, &cleaners()).unwrap().unwrap();
        assert_eq!(fs::read(&staged.path).unwrap(), [0u8; 64]);
    }
}
