//! What a runner following a host's terminal and bridge reads back from their logs.

use cm_proto::ChatHostRole;

use super::super::host::Host;
use super::super::roles::{BridgeFile, RoleLog};
use super::super::screen::TerminalSize;
use super::super::terminal_log::ReplayItem;

/// What the terminal log holds after a position, for a runner following it.
pub(crate) enum TerminalRead {
    /// Size changes and output after the position asked for, in order.
    After(Vec<ReplayItem>),
    /// The position is no longer kept: the base screen's snapshot at this size, then what
    /// came after it, as items.
    Rebuilt {
        size: TerminalSize,
        snapshot: Vec<u8>,
        rest: Vec<ReplayItem>,
    },
}

impl Host {
    /// What the terminal of `generation` printed after `after`; `None` once it is another one's.
    pub(crate) fn terminal_since(
        &self,
        generation: u64,
        after: u64,
    ) -> Option<(TerminalRead, u64)> {
        let mut state = self.lock();
        let filled = state.session(ChatHostRole::Terminal, generation)?;
        let RoleLog::Terminal(log) = &filled.log else {
            return None;
        };
        let next = log.next();
        let read = if (log.first()..=next).contains(&after) {
            let mut items = log.replay(Some(after)).items;
            // The size at `after` comes first; the runner has it already.
            if matches!(items.first(), Some(ReplayItem::Resize(_))) {
                items.remove(0);
            }
            TerminalRead::After(items)
        } else {
            let replay = log.replay(None);
            let mut items = replay.items.into_iter();
            let size = match items.next() {
                Some(ReplayItem::Resize(size)) => size,
                _ => log.size(),
            };
            let mut snapshot = Vec::with_capacity(replay.snapshot);
            let mut rest = Vec::new();
            for item in items {
                match item {
                    ReplayItem::Output(bytes) if snapshot.len() < replay.snapshot => {
                        snapshot.extend_from_slice(&bytes);
                    }
                    other => rest.push(other),
                }
            }
            TerminalRead::Rebuilt {
                size,
                snapshot,
                rest,
            }
        };
        Some((read, next))
    }

    /// The bridge's line log while `generation` fills the role, to read what memory lost.
    pub(crate) fn bridge_file(&self, generation: u64) -> Option<BridgeFile> {
        let mut state = self.lock();
        match &state.session(ChatHostRole::Bridge, generation)?.log {
            RoleLog::Bridge { file, .. } => Some(file.clone()),
            _ => None,
        }
    }

    /// The terminal's size now, for a new `claude`.
    pub(crate) fn terminal_size(&self) -> Option<cm_proto::TtySize> {
        let state = self.lock();
        state.terminal.as_ref().and_then(|role| role.status().size)
    }
}
