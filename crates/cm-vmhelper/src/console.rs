//! Serial output and QEMU's stderr go to one bounded log: only recorded, never parsed.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// A guest can flood its console as root; the log stays at about twice this.
const ROTATE_AT: u64 = 4 << 20;
const TAIL_BYTES: usize = 2048;

pub(crate) struct Log {
    state: Mutex<State>,
}

struct State {
    path: PathBuf,
    rotated: PathBuf,
    file: Option<File>,
    written: u64,
    limit: u64,
}

impl Log {
    pub(crate) fn open(path: &Path) -> io::Result<Arc<Self>> {
        Self::with_limit(path, ROTATE_AT)
    }

    fn with_limit(path: &Path, limit: u64) -> io::Result<Arc<Self>> {
        let file = open_append(path)?;
        let written = file.metadata()?.len();
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        Ok(Arc::new(Self {
            state: Mutex::new(State {
                path: path.to_owned(),
                rotated: PathBuf::from(rotated),
                file: Some(file),
                written,
                limit,
            }),
        }))
    }

    fn append(&self, bytes: &[u8]) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.written.saturating_add(bytes.len() as u64) > state.limit {
            state.file = None;
            let State { path, rotated, .. } = &*state;
            let _ = std::fs::rename(path, rotated);
            state.file = open_append(&state.path).ok();
            state.written = 0;
        }
        // A full disk costs log lines, never the VM.
        if let Some(file) = state.file.as_mut()
            && file.write_all(bytes).is_ok()
        {
            state.written = state.written.saturating_add(bytes.len() as u64);
        }
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// The last bytes of QEMU's stderr, so its reason for failing reaches the daemon.
#[derive(Default)]
pub(crate) struct Tail(Mutex<VecDeque<u8>>);

impl Tail {
    fn push(&self, bytes: &[u8]) {
        let mut tail = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        tail.extend(bytes);
        let excess = tail.len().saturating_sub(TAIL_BYTES);
        tail.drain(..excess);
    }

    /// One line without control characters. It comes from QEMU, which a guest can influence.
    pub(crate) fn text(&self) -> String {
        let tail = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes: Vec<u8> = tail.iter().copied().collect();
        let text = String::from_utf8_lossy(&bytes);
        let line: String = text
            .chars()
            .map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect();
        line.trim().to_owned()
    }
}

/// Reads until end of stream. Always drains, so the guest never blocks on its console.
pub(crate) fn pump(mut input: impl Read, log: &Log, tail: Option<&Tail>) {
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => {
                log.append(&buffer[..count]);
                if let Some(tail) = tail {
                    tail.push(&buffer[..count]);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_log_rotates_and_stays_bounded() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("console.log");
        let log = Log::with_limit(&path, 10).unwrap();
        for _ in 0..7 {
            log.append(b"abcd");
        }
        let current = std::fs::metadata(&path).unwrap().len();
        let rotated = std::fs::metadata(directory.path().join("console.log.1"))
            .unwrap()
            .len();
        assert!(current <= 10, "{current}");
        assert!(rotated <= 10, "{rotated}");
    }

    #[test]
    fn the_tail_keeps_the_end_on_one_clean_line() {
        let tail = Tail::default();
        tail.push(&vec![b'x'; TAIL_BYTES]);
        tail.push(b"\x1b[31mfailed\nto start\n");
        let text = tail.text();
        assert!(text.len() <= TAIL_BYTES);
        assert!(text.ends_with("failed to start"), "{text}");
        assert!(!text.contains('\u{1b}'));
    }

    #[test]
    fn pump_stops_at_end_of_stream() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("console.log");
        let log = Log::open(&path).unwrap();
        pump(&b"boot messages"[..], &log, None);
        assert_eq!(std::fs::read(&path).unwrap(), b"boot messages");
    }
}
