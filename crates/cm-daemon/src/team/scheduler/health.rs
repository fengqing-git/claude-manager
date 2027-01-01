//! Accounts that take no run for now, whatever their seats: their Linux has too little memory
//! left for one more Claude Code session, or so many of the places for MCP connections and their
//! programs are taken that one more session might not get its tools (`mcp::limits`). None is a
//! rest, and none has a known end. Tasks wait meanwhile; they never fail for it.

use std::time::Duration;

use cm_proto::TeamRestReason;

use super::super::linux::LinuxCapacity;
use crate::mcp::limits::{MAX_CONNECTIONS, MAX_CONVERSATION_CONNECTIONS};

/// The places one more session may take: the most one conversation may hold, so a session
/// started while they are free gets every one of its servers. A session uses six (host, ssh,
/// cm-feedback, cm-pages, cm-plugins and task), and each server the user adds takes one more;
/// the cap is the number the daemon enforces.
pub(crate) const SESSION_ROOM: usize = MAX_CONVERSATION_CONNECTIONS;

/// How long a run that began may still be connecting its servers: Claude Code connects them
/// as it starts, and Linux gives up on a connection not taken within 30 seconds.
pub(crate) const CONNECTING: Duration = Duration::from_secs(30);

/// What one more Claude Code session takes in its Linux, with its MCP programs: the user report
/// that asked for this had a 3.9 GiB Linux under 1 GiB available with 4–5 sessions
/// open, about 600 MiB each. An account takes a new run only while `MemAvailable` (which counts
/// the cache Linux gives up at once) leaves this much for it and for each run about to start.
pub(crate) const SESSION_MEMORY: u64 = 600 << 20;

/// Whether `capacity` leaves too little memory for one more session after `pending` runs that
/// may not use theirs yet.
pub(crate) fn is_memory_low(capacity: &LinuxCapacity, pending: usize) -> bool {
    let sessions = u64::try_from(pending).unwrap_or(u64::MAX).saturating_add(1);
    capacity.memory_available < SESSION_MEMORY.saturating_mul(sessions)
}

/// Why an account has no room for one more session after its `starting` runs, if it has none:
/// memory first, which the user can raise, then MCP connections. A Linux not read says nothing.
pub(crate) fn room_hold(
    capacity: Option<LinuxCapacity>,
    connections: Connections,
    starting: usize,
) -> Option<TeamRestReason> {
    let pending = connections.connecting.saturating_add(starting);
    if capacity.is_some_and(|capacity| is_memory_low(&capacity, pending)) {
        return Some(TeamRestReason::MemoryLow);
    }
    connections
        .is_full(starting)
        .then_some(TeamRestReason::ConnectionsFull)
}

/// How an account's MCP connections stand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Connections {
    /// Taken now ([`crate::mcp::AccountBridge::taken_places`]), by tasks and chats alike.
    pub(crate) open: usize,
    /// Its runs that began within [`CONNECTING`], which may not hold theirs yet.
    pub(crate) connecting: usize,
}

impl Connections {
    /// Whether one more session, after `starting` runs that have not opened theirs yet, could
    /// find the account without room for its connections.
    pub(crate) fn is_full(self, starting: usize) -> bool {
        let sessions = self.connecting.saturating_add(starting).saturating_add(1);
        self.open
            .saturating_add(SESSION_ROOM.saturating_mul(sessions))
            > MAX_CONNECTIONS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_low_once_one_more_session_might_not_fit() {
        let at = |available: u64| LinuxCapacity {
            memory_available: available,
            memory_total: 4 << 30,
            cpus: 4,
            sessions: 4,
            load: 0,
        };
        assert!(
            !is_memory_low(&at(SESSION_MEMORY), 0),
            "room for exactly one more"
        );
        assert!(is_memory_low(&at(SESSION_MEMORY - 1), 0));
        assert!(
            is_memory_low(&at(SESSION_MEMORY * 2 - 1), 1),
            "runs about to start count as sessions"
        );
        assert!(!is_memory_low(&at(SESSION_MEMORY * 2), 1));
        assert!(
            is_memory_low(&at(u64::MAX - 1), usize::MAX),
            "never overflows"
        );
    }

    #[test]
    fn sixty_four_conversations_leave_room_for_one_more_session() {
        let open = |conversations: usize| Connections {
            open: conversations * 6,
            connecting: 0,
        };
        assert!(!open(64).is_full(0));
        assert!(!open(82).is_full(0));
        assert!(open(83).is_full(0));
    }

    #[test]
    fn an_account_is_full_once_one_more_session_might_not_fit() {
        let free = MAX_CONNECTIONS - SESSION_ROOM;
        let at = |open: usize, connecting: usize| Connections { open, connecting };
        assert!(!at(0, 0).is_full(0));
        assert!(!at(free, 0).is_full(0), "room for exactly one more");
        assert!(at(free + 1, 0).is_full(0));
        assert!(
            at(free - SESSION_ROOM, 0).is_full(2),
            "runs about to start count as sessions"
        );
        assert!(
            at(free - SESSION_ROOM, 1).is_full(1),
            "so do runs still connecting"
        );
        assert!(!at(free - SESSION_ROOM, 1).is_full(0));
        assert!(
            at(usize::MAX, usize::MAX).is_full(usize::MAX),
            "never overflows"
        );
    }
}
