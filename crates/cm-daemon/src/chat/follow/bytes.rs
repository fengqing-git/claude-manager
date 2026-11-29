//! The terminal's output by position, into the runner's own screen watcher: its own screen,
//! since the base screen of the terminal log moves only when that log is full. Size changes
//! come in order with the output. When the log no longer keeps where the runner stood, the
//! watcher starts over from the base screen's snapshot and what the log kept after it.

use std::time::Instant;

use cm_chat::conversation::Observation;
use cm_proto::TtySize;

use super::watcher::{Interest, ScreenWatcher};
use crate::chat_host::{Host, ReplayItem, TerminalRead};

/// More output than this at once is fed to the screen on a blocking thread.
const INLINE_BYTES: usize = 64 * 1024;

#[derive(Default)]
pub(crate) struct ByteFollower {
    /// The terminal session followed, and where its next output starts.
    at: Option<(u64, u64)>,
    watcher: Option<ScreenWatcher>,
    interest: Interest,
    /// How often the watcher started over from a snapshot.
    pub(crate) rebuilds: u64,
}

impl ByteFollower {
    /// A new terminal session, at its first size.
    pub(crate) fn begin(&mut self, now: Instant, generation: u64, size: TtySize) {
        self.at = Some((generation, 0));
        self.watcher = match ScreenWatcher::new(size.cols, size.rows) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                tracing::warn!(error = %error, "the chat's screen cannot follow the terminal");
                None
            }
        };
        if let Some(watcher) = &mut self.watcher {
            watcher.set_interest(now, self.interest);
        }
    }

    #[cfg(test)]
    pub(crate) fn next(&self) -> Option<u64> {
        self.at.map(|(_, next)| next)
    }

    /// Feeds the watcher what the terminal printed since the last time; a lot of it off the
    /// async threads, so that a flood never holds up the keepers of the host's programs.
    pub(crate) async fn follow(&mut self, host: &Host, now: Instant) {
        let Some((generation, after)) = self.at else {
            return;
        };
        let Some((read, next)) = host.terminal_since(generation, after) else {
            return;
        };
        self.at = Some((generation, next));
        let Some(mut watcher) = self.watcher.take() else {
            return;
        };
        if matches!(read, TerminalRead::Rebuilt { .. }) {
            self.rebuilds += 1;
        }
        if read_bytes(&read) <= INLINE_BYTES {
            replay(&mut watcher, now, read);
        } else {
            let fed = tokio::task::spawn_blocking(move || {
                replay(&mut watcher, now, read);
                watcher
            })
            .await;
            match fed {
                Ok(fed) => watcher = fed,
                Err(error) => {
                    tracing::warn!(error = %error, "the chat's screen stopped following the terminal");
                    return;
                }
            }
        }
        self.watcher = Some(watcher);
    }

    pub(crate) fn set_interest(&mut self, now: Instant, interest: Interest) {
        self.interest = interest;
        if let Some(watcher) = &mut self.watcher {
            watcher.set_interest(now, interest);
        }
    }

    pub(crate) fn next_poll(&self) -> Option<Instant> {
        self.watcher.as_ref()?.next_poll()
    }

    pub(crate) fn poll(&mut self, now: Instant) -> Vec<Observation> {
        self.watcher
            .as_mut()
            .map_or_else(Vec::new, |watcher| watcher.poll(now))
    }

    /// The bottom `rows` of the screen as far as they can be trusted now.
    pub(crate) fn read_tail(
        &self,
        rows: usize,
        is_fresh_enough: fn(&str) -> bool,
    ) -> Option<String> {
        self.watcher.as_ref()?.trusted_tail(rows, is_fresh_enough)
    }

    /// When the CLI last printed something.
    pub(crate) fn last_output(&self) -> Option<Instant> {
        self.watcher.as_ref()?.last_output()
    }

    pub(crate) fn untrusted_reads(&self) -> u64 {
        self.watcher
            .as_ref()
            .map_or(0, ScreenWatcher::untrusted_reads)
    }
}

fn read_bytes(read: &TerminalRead) -> usize {
    let (snapshot, items) = match read {
        TerminalRead::After(items) => (0, items),
        TerminalRead::Rebuilt { snapshot, rest, .. } => (snapshot.len(), rest),
    };
    snapshot
        + items
            .iter()
            .map(|item| match item {
                ReplayItem::Output(bytes) => bytes.len(),
                ReplayItem::Resize(_) => 0,
            })
            .sum::<usize>()
}

/// Brings `watcher` up to date with what the terminal log gave out, in order.
fn replay(watcher: &mut ScreenWatcher, now: Instant, read: TerminalRead) {
    let items = match read {
        TerminalRead::After(items) => items,
        TerminalRead::Rebuilt {
            size,
            snapshot,
            rest,
        } => {
            if let Err(error) = watcher.rebuild(now, size.cols(), size.rows(), &snapshot) {
                tracing::debug!(error = %error, "the chat's screen could not start over");
            }
            rest
        }
    };
    for item in items {
        match item {
            ReplayItem::Output(bytes) => watcher.feed(now, &bytes),
            ReplayItem::Resize(size) => {
                if let Err(error) = watcher.resize(now, size.cols(), size.rows()) {
                    tracing::debug!(error = %error, "the chat's screen cannot take a size");
                }
            }
        }
    }
}
