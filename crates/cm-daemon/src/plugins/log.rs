//! Each plugin's own log: what it writes in log frames and on its standard error, kept in
//! memory for the app and `cm plugins logs`, never in the daemon's log. Each line has a number
//! that counts up for the log's whole life, so developer mode can follow it as it grows.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use cm_plugin_channel::LogLevel;
use cm_proto::{DevLogLine, DevLogs, PluginLogLevel};
use jiff::Timestamp;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::time::Instant;

/// Lines kept for each plugin.
pub(crate) const KEPT_LINES: usize = 1000;
/// Bytes of one line; longer ones are cut.
pub(crate) const MAX_LINE_BYTES: usize = 8 * 1024;
/// Lines a plugin may write at once, and then how many each second.
const BURST: u32 = 200;
const PER_SECOND: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LogEntry {
    pub(crate) at: Timestamp,
    pub(crate) level: LogLevel,
    pub(crate) message: String,
}

#[derive(Debug)]
struct Line {
    seq: u64,
    entry: LogEntry,
}

#[derive(Debug)]
struct Book {
    lines: VecDeque<Line>,
    /// The `seq` of the next line: they count up from 1.
    next_seq: u64,
    allowance: f64,
    refilled: Instant,
    /// Lines dropped since the last one kept or read, and when the latest went.
    dropped: u64,
    dropped_at: Option<Timestamp>,
}

/// One plugin's log.
#[derive(Debug)]
pub(crate) struct Log {
    book: Mutex<Book>,
}

impl Default for Log {
    fn default() -> Self {
        Self {
            book: Mutex::new(Book {
                lines: VecDeque::new(),
                next_seq: 1,
                allowance: f64::from(BURST),
                refilled: Instant::now(),
                dropped: 0,
                dropped_at: None,
            }),
        }
    }
}

impl Log {
    pub(crate) fn write(&self, level: LogLevel, message: &str) {
        let mut book = self.book.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(book.refilled);
        book.refilled = now;
        book.allowance =
            (book.allowance + elapsed.as_secs_f64() * f64::from(PER_SECOND)).min(f64::from(BURST));
        if book.allowance < 1.0 {
            book.dropped += 1;
            book.dropped_at = Some(Timestamp::now());
            return;
        }
        book.allowance -= 1.0;
        count_dropped(&mut book);
        push(&mut book, level, cut(message), Timestamp::now());
    }

    /// The newest `lines`, oldest first. Lines dropped since the plugin last wrote are counted
    /// here too, so a plugin that went quiet after a flood still shows it.
    pub(crate) fn tail(&self, lines: usize) -> Vec<LogEntry> {
        let mut book = self.book.lock().unwrap_or_else(PoisonError::into_inner);
        count_dropped(&mut book);
        let skip = book.lines.len().saturating_sub(lines);
        book.lines
            .iter()
            .skip(skip)
            .map(|line| line.entry.clone())
            .collect()
    }

    /// The lines numbered after `after` (from the first when `None`), oldest first: at most
    /// `max`, the newest when there are more.
    pub(crate) fn since(&self, after: Option<u64>, max: usize) -> DevLogs {
        let mut book = self.book.lock().unwrap_or_else(PoisonError::into_inner);
        count_dropped(&mut book);
        let after = after.unwrap_or(0);
        let newer = book.lines.partition_point(|line| line.seq <= after);
        let first = newer.max(book.lines.len().saturating_sub(max));
        let lines: Vec<DevLogLine> = book.lines.range(first..).map(dev_line).collect();
        DevLogs {
            // A gap after `after`: those lines are no longer kept, or did not fit.
            skipped: lines.first().is_some_and(|line| line.seq - 1 > after),
            last: book.next_seq - 1,
            lines,
        }
    }
}

fn dev_line(line: &Line) -> DevLogLine {
    let level = match line.entry.level {
        LogLevel::Debug => PluginLogLevel::Debug,
        LogLevel::Info => PluginLogLevel::Info,
        LogLevel::Warn => PluginLogLevel::Warn,
        LogLevel::Error => PluginLogLevel::Error,
    };
    DevLogLine {
        seq: line.seq,
        at: line.entry.at,
        level,
        message: line.entry.message.clone(),
    }
}

/// Says how many lines were dropped, as of when the latest went, if any were.
fn count_dropped(book: &mut Book) {
    let dropped = std::mem::take(&mut book.dropped);
    if let Some(at) = book.dropped_at.take().filter(|_| dropped > 0) {
        push(
            book,
            LogLevel::Warn,
            format!("{dropped} lines were dropped: the plugin wrote too fast"),
            at,
        );
    }
}

fn push(book: &mut Book, level: LogLevel, message: String, at: Timestamp) {
    if book.lines.len() == KEPT_LINES {
        book.lines.pop_front();
    }
    let seq = book.next_seq;
    book.next_seq += 1;
    book.lines.push_back(Line {
        seq,
        entry: LogEntry { at, level, message },
    });
}

fn cut(message: &str) -> String {
    if message.len() <= MAX_LINE_BYTES {
        return message.to_owned();
    }
    let mut end = MAX_LINE_BYTES;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &message[..end])
}

/// Writes each line of `stderr` to `log` as a warning until it ends.
pub(crate) async fn pump_stderr(stderr: impl AsyncRead + Unpin, log: &Log) {
    let mut lines = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        // A line without an end is cut where the limit is, and the rest read as further lines.
        match (&mut lines)
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)
            .await
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line);
                let text = text.trim_end_matches(['\n', '\r']);
                if !text.is_empty() {
                    log.write(LogLevel::Warn, text);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pretty_assertions::assert_eq;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_flood_is_cut_and_counted() {
        let log = Log::default();
        for n in 0..(BURST + 10) {
            log.write(LogLevel::Info, &format!("line {n}"));
        }
        tokio::time::advance(Duration::from_secs(1)).await;
        log.write(LogLevel::Info, "after");
        let tail = log.tail(usize::MAX);
        assert_eq!(tail.len(), BURST as usize + 2);
        assert_eq!(
            tail[BURST as usize].message,
            "10 lines were dropped: the plugin wrote too fast"
        );
        assert_eq!(tail[BURST as usize + 1].message, "after");
    }

    #[tokio::test(start_paused = true)]
    async fn a_flood_is_counted_even_when_the_plugin_goes_quiet() {
        let log = Log::default();
        for n in 0..(BURST + 7) {
            log.write(LogLevel::Info, &format!("line {n}"));
        }
        let tail = log.tail(2);
        assert_eq!(tail[0].message, format!("line {}", BURST - 1));
        assert_eq!(
            (tail[1].level, tail[1].message.as_str()),
            (
                LogLevel::Warn,
                "7 lines were dropped: the plugin wrote too fast"
            )
        );
        assert_eq!(log.tail(usize::MAX).len(), BURST as usize + 1);
        assert_eq!(log.tail(1), vec![tail[1].clone()], "counted once");

        tokio::time::advance(Duration::from_secs(1)).await;
        log.write(LogLevel::Info, "after");
        assert_eq!(log.tail(2)[1].message, "after");
    }

    fn numbered(logs: &DevLogs) -> Vec<(u64, &str)> {
        logs.lines
            .iter()
            .map(|line| (line.seq, line.message.as_str()))
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn lines_are_numbered_for_following_the_log() {
        let log = Log::default();
        let empty = log.since(None, 10);
        assert_eq!(
            (empty.lines.len(), empty.last, empty.skipped),
            (0, 0, false)
        );
        for n in 1..=3 {
            log.write(LogLevel::Warn, &format!("line {n}"));
        }
        let all = log.since(None, 10);
        assert_eq!(
            numbered(&all),
            [(1, "line 1"), (2, "line 2"), (3, "line 3")]
        );
        assert_eq!((all.last, all.skipped), (3, false));
        assert_eq!(all.lines[0].level, PluginLogLevel::Warn);
        assert_eq!(
            numbered(&log.since(Some(1), 10)),
            [(2, "line 2"), (3, "line 3")]
        );
        let caught_up = log.since(Some(3), 10);
        assert_eq!(
            (caught_up.lines.len(), caught_up.last, caught_up.skipped),
            (0, 3, false)
        );
        let newest = log.since(Some(0), 2);
        assert_eq!(numbered(&newest), [(2, "line 2"), (3, "line 3")]);
        assert!(newest.skipped, "the first line did not fit");
        assert_eq!(log.tail(1)[0].message, "line 3");
    }

    #[tokio::test(start_paused = true)]
    async fn lines_no_longer_kept_are_said_to_be_skipped() {
        let log = Log::default();
        let total = KEPT_LINES as u64 + 10;
        for n in 1..=total {
            log.write(LogLevel::Info, &format!("line {n}"));
            // Within the rate, so that every line is kept.
            if n % u64::from(PER_SECOND) == 0 {
                tokio::time::advance(Duration::from_secs(1)).await;
            }
        }
        let behind = log.since(Some(5), KEPT_LINES);
        assert_eq!(behind.lines.len(), KEPT_LINES);
        assert_eq!(behind.lines[0].seq, 11);
        assert_eq!((behind.last, behind.skipped), (total, true));
        assert!(log.since(None, KEPT_LINES).skipped);
        let just_kept = log.since(Some(10), KEPT_LINES);
        assert_eq!(
            (
                just_kept.lines[0].seq,
                just_kept.lines.len(),
                just_kept.skipped
            ),
            (11, KEPT_LINES, false)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_count_of_dropped_lines_is_numbered_too() {
        let log = Log::default();
        for n in 0..(BURST + 3) {
            log.write(LogLevel::Info, &format!("line {n}"));
        }
        let read = log.since(Some(u64::from(BURST)), 10);
        assert_eq!(
            numbered(&read),
            [(
                u64::from(BURST) + 1,
                "3 lines were dropped: the plugin wrote too fast"
            )]
        );
        assert_eq!(read.last, u64::from(BURST) + 1);
    }

    #[test]
    fn long_lines_are_cut_on_a_character() {
        let long = "字".repeat(MAX_LINE_BYTES);
        let message = cut(&long);
        assert!(message.len() <= MAX_LINE_BYTES + "…".len());
        assert!(message.ends_with('…'));
    }

    #[tokio::test]
    async fn standard_error_becomes_warnings() {
        let log = Log::default();
        pump_stderr(&b"first\r\n\nsecond"[..], &log).await;
        let lines: Vec<(LogLevel, String)> = log
            .tail(10)
            .into_iter()
            .map(|entry| (entry.level, entry.message))
            .collect();
        assert_eq!(
            lines,
            [
                (LogLevel::Warn, "first".to_owned()),
                (LogLevel::Warn, "second".to_owned())
            ]
        );
    }
}
