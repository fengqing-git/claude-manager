//! The bridge's lines in order, each once: the newest from the host's tap in memory, the rest
//! read back from the line log on disk off the async threads.

use bytes::Bytes;

use crate::chat_host::{BridgeFile, Host};

/// About this much of the log is read back at a time.
const PAGE_BYTES: usize = 1024 * 1024;

pub(crate) struct LineFollower {
    generation: u64,
    /// The next line to read, from 1.
    next: u64,
    /// Lines the log no longer had when they were read back.
    pub(crate) lost: u64,
}

impl LineFollower {
    pub(crate) fn new(generation: u64) -> Self {
        Self {
            generation,
            next: 1,
            lost: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    /// The lines before `until` not yet read, newline left out: some or all of them, none only
    /// when there is nothing to read.
    pub(crate) async fn read(&mut self, host: &Host, until: u64) -> Vec<(u64, Bytes)> {
        if self.next >= until {
            return Vec::new();
        }
        let lines = match host.tap.lines_after(self.generation, self.next - 1, until) {
            Some(lines) => lines,
            None => match host.bridge_file(self.generation) {
                Some(file) => self.read_back(file, until).await,
                None => Vec::new(),
            },
        };
        if let Some((last, _)) = lines.last() {
            self.next = last + 1;
        }
        lines
    }

    async fn read_back(&mut self, file: BridgeFile, until: u64) -> Vec<(u64, Bytes)> {
        let after = self.next - 1;
        let page = tokio::task::spawn_blocking(move || {
            let log = file.lock();
            log.as_ref().map(|log| log.read(after, PAGE_BYTES))
        })
        .await;
        let lines = match page {
            Ok(Some(Ok(page))) => page.lines,
            Ok(Some(Err(error))) => {
                tracing::warn!(error = %crate::errors::Chain(&error), "could not read a bridge log back");
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        if lines.from > self.next {
            self.lost += lines.from - self.next;
            self.next = lines.from;
        }
        split(lines.from, Bytes::from(lines.bytes))
            .into_iter()
            .take_while(|(number, _)| *number < until)
            .collect()
    }
}

/// Lines each ending with a newline, numbered from `from`, newlines left out.
fn split(from: u64, bytes: Bytes) -> Vec<(u64, Bytes)> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, _) in bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n') {
        lines.push((from + lines.len() as u64, bytes.slice(start..index)));
        start = index + 1;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_whole_lines_and_leaves_out_their_newlines() {
        let lines = split(7, Bytes::from_static(b"a\n\nccc\n"));
        assert_eq!(
            lines,
            [
                (7, Bytes::from_static(b"a")),
                (8, Bytes::from_static(b"")),
                (9, Bytes::from_static(b"ccc"))
            ]
        );
        assert!(split(1, Bytes::from_static(b"")).is_empty());
    }
}
