//! What a held chat's terminal printed, in memory for a window that attaches later: output and
//! size changes in order, at positions counted in bytes of output. Past [`LIMIT_BYTES`] the
//! oldest go into a vt100 base screen, and a replay then starts with its snapshot.
//!
//! Output is kept and handed on in whole UTF-8 characters: up to three bytes of one a read cut
//! short wait for the next read. Folding stops before an escape sequence that kept output
//! finishes, so a fresh terminal given the snapshot reads the rest as the base screen did.

use std::borrow::Cow;
use std::collections::VecDeque;

use cm_chat_screen::incomplete_utf8_tail;

use super::screen::{BaseScreen, MAX_CHUNK, TerminalSize, chunk_end, chunks};

/// Output kept as it came, hosting.md's 2 MiB.
pub(crate) const LIMIT_BYTES: usize = 2 * 1024 * 1024;
/// What an entry costs beyond its bytes, counted against the limit, so that many small pieces
/// or size changes cannot hold more memory than it allows.
const ENTRY_COST: usize = 64;

#[derive(Debug)]
enum Kind {
    Output(Vec<u8>),
    Resize(TerminalSize),
}

#[derive(Debug)]
struct Entry {
    /// Where the output starts, or how much output came before the size changed.
    at: u64,
    kind: Kind,
}

/// Output as it was recorded, from position `from`: whole characters, possibly none.
#[derive(Debug)]
pub(crate) struct Recorded<'a> {
    pub(crate) from: u64,
    pub(crate) bytes: Cow<'a, [u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReplayItem {
    /// At most [`MAX_CHUNK`] bytes, ending between characters.
    Output(Vec<u8>),
    /// The terminal's size from here on; a window applies it after what came before is drawn.
    Resize(TerminalSize),
}

/// What a window attaching now is given before live output.
#[derive(Debug)]
pub(crate) struct Replay {
    /// The position of the first output replayed: the `after` asked for while it is kept,
    /// otherwise the oldest kept. When it is not `after`, the window resets its terminal first.
    pub(crate) from: u64,
    /// Where live output goes on.
    pub(crate) next: u64,
    /// How many bytes at the start of the output are the base screen's snapshot, drawing what
    /// came before `from`; 0 when nothing was folded or `after` was kept.
    pub(crate) snapshot: usize,
    /// Always starts with the size at `from`.
    pub(crate) items: Vec<ReplayItem>,
}

pub(crate) struct TerminalLog {
    entries: VecDeque<Entry>,
    /// Bytes of output kept, plus [`ENTRY_COST`] for each entry.
    held: usize,
    limit: usize,
    /// New output joins the last entry until it is this long.
    entry_bytes: usize,
    /// The size at position 0.
    initial: TerminalSize,
    /// What the folded entries drew, once there are any.
    base: Option<BaseScreen>,
    size: TerminalSize,
    first: u64,
    next: u64,
    /// The start of a character the last output ended inside.
    unfinished: Vec<u8>,
}

impl TerminalLog {
    pub(crate) fn new(size: TerminalSize) -> Self {
        Self::with_limit(size, LIMIT_BYTES)
    }

    fn with_limit(size: TerminalSize, limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            held: 0,
            limit,
            entry_bytes: (limit / 32).clamp(16, MAX_CHUNK),
            initial: size,
            base: None,
            size,
            first: 0,
            next: 0,
            unfinished: Vec::new(),
        }
    }

    /// The oldest position a replay can start at without the snapshot.
    pub(crate) fn first(&self) -> u64 {
        self.first
    }

    /// The position the next output gets.
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    /// The terminal's size now.
    pub(crate) fn size(&self) -> TerminalSize {
        self.size
    }

    /// Records the program's output, as read, and gives back what was recorded: the part that
    /// ends between characters, after what an earlier read left unfinished. A live window
    /// gets exactly that.
    pub(crate) fn record_output<'a>(&mut self, bytes: &'a [u8]) -> Recorded<'a> {
        let from = self.next;
        let ready = if self.unfinished.is_empty() {
            let (ready, rest) = bytes.split_at(bytes.len() - incomplete_utf8_tail(bytes));
            self.unfinished.extend_from_slice(rest);
            Cow::Borrowed(ready)
        } else {
            let mut joined = std::mem::take(&mut self.unfinished);
            joined.extend_from_slice(bytes);
            self.unfinished = joined.split_off(joined.len() - incomplete_utf8_tail(&joined));
            Cow::Owned(joined)
        };
        self.append(&ready);
        Recorded { from, bytes: ready }
    }

    /// Records that the terminal changed size after the output so far; false when it already
    /// had that size. A character still unfinished goes after the change.
    pub(crate) fn record_resize(&mut self, size: TerminalSize) -> bool {
        if size == self.size {
            return false;
        }
        self.size = size;
        self.entries.push_back(Entry {
            at: self.next,
            kind: Kind::Resize(size),
        });
        self.held += ENTRY_COST;
        self.fold();
        true
    }

    /// What a window that has the output up to `after` needs to show the terminal as it is.
    /// Without `after`, or when it is older than what is kept or past `next`, the replay
    /// starts afresh: with everything recorded while nothing was folded, otherwise with the
    /// base screen's snapshot. Size changes recorded at `after` itself are given again.
    pub(crate) fn replay(&self, after: Option<u64>) -> Replay {
        let after = after.filter(|after| (self.first..=self.next).contains(after));
        let mut items = Vec::new();
        let (from, snapshot) = match (after, &self.base) {
            (Some(after), _) => {
                items.push(ReplayItem::Resize(self.size_at(after)));
                (after, 0)
            }
            (None, None) => {
                items.push(ReplayItem::Resize(self.initial));
                (self.first, 0)
            }
            (None, Some(base)) => {
                items.push(ReplayItem::Resize(base.size()));
                let snapshot = base.snapshot();
                push_output(&mut items, &snapshot);
                (self.first, snapshot.len())
            }
        };
        for entry in &self.entries {
            match &entry.kind {
                Kind::Resize(size) if entry.at >= from => items.push(ReplayItem::Resize(*size)),
                Kind::Resize(_) => {}
                Kind::Output(bytes) => {
                    let skip = usize::try_from(from.saturating_sub(entry.at))
                        .map_or(bytes.len(), |skip| skip.min(bytes.len()));
                    push_output(&mut items, &bytes[skip..]);
                }
            }
        }
        Replay {
            from,
            next: self.next,
            snapshot,
            items,
        }
    }

    fn append(&mut self, mut bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut at = self.next;
        self.next += bytes.len() as u64;
        if let Some(Entry {
            kind: Kind::Output(last),
            ..
        }) = self.entries.back_mut()
        {
            let end = chunk_end(bytes, self.entry_bytes.saturating_sub(last.len()));
            last.extend_from_slice(&bytes[..end]);
            self.held += end;
            at += end as u64;
            bytes = &bytes[end..];
        }
        for piece in chunks(bytes, self.entry_bytes) {
            self.entries.push_back(Entry {
                at,
                kind: Kind::Output(piece.to_vec()),
            });
            self.held += piece.len() + ENTRY_COST;
            at += piece.len() as u64;
        }
        self.fold();
    }

    /// Feeds the oldest entries to the base screen until the rest fit the limit.
    fn fold(&mut self) {
        while self.held > self.limit {
            let Some(entry) = self.entries.pop_front() else {
                break;
            };
            self.held -= ENTRY_COST;
            let initial = self.initial;
            let base = self.base.get_or_insert_with(|| BaseScreen::new(initial));
            let bytes = match entry.kind {
                Kind::Resize(size) => {
                    base.resize(size);
                    continue;
                }
                Kind::Output(bytes) => bytes,
            };
            // A sequence that starts at the very beginning and does not end in the entry is
            // longer than an entry; it is fed whole, and a window may show its rest as text.
            let end = match base.unfinished_sequence_start(&bytes) {
                Some(start) if start > 0 => start,
                _ => bytes.len(),
            };
            base.feed(&bytes[..end]);
            self.held -= end;
            if end < bytes.len() {
                let at = entry.at + end as u64;
                let rest = &bytes[end..];
                match self.entries.front_mut() {
                    Some(Entry {
                        at: next_at,
                        kind: Kind::Output(next),
                    }) => {
                        next.splice(0..0, rest.iter().copied());
                        *next_at = at;
                    }
                    _ => {
                        self.entries.push_front(Entry {
                            at,
                            kind: Kind::Output(rest.to_vec()),
                        });
                        self.held += ENTRY_COST;
                    }
                }
            }
        }
        self.first = self.entries.front().map_or(self.next, |entry| entry.at);
    }

    /// The size once everything recorded before position `at` is drawn.
    fn size_at(&self, at: u64) -> TerminalSize {
        let mut size = self.base.as_ref().map_or(self.initial, BaseScreen::size);
        for entry in self.entries.iter().take_while(|entry| entry.at < at) {
            if let Kind::Resize(resized) = entry.kind {
                size = resized;
            }
        }
        size
    }
}

fn push_output(items: &mut Vec<ReplayItem>, bytes: &[u8]) {
    items.extend(chunks(bytes, MAX_CHUNK).map(|piece| ReplayItem::Output(piece.to_vec())));
}

#[cfg(test)]
#[path = "terminal_log_tests.rs"]
mod tests;
