//! Accounts that take no run for now, whatever their task limits (`docs/delegation.md`
//! 〈帳號暫不接單〉): Claude Code there was signed out (its sign-in ended), its Linux has too
//! little memory left for one more Claude Code session, or its conversations hold so many MCP
//! connections that one more session might not get its tools (`mcp::limits`). None is a rest:
//! a task handed to the account by name waits too, and none has a known end. Tasks wait
//! meanwhile; they never fail for it.

use std::collections::HashMap;
use std::sync::PoisonError;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{TeamJobState, TeamRestReason};
use tokio::time::Instant;

use super::super::Team;
use super::super::board::Board;
use super::super::linux::LinuxCapacity;
use super::plan::Account;
use crate::mcp::limits::{MAX_CONNECTIONS, MAX_CONVERSATION_CONNECTIONS};

/// The places one more session may take: the most one conversation may hold, so a session
/// started while they are free gets every one of its servers. A session uses about seven
/// (host, chrome-devtools, cm-feedback, cm-pages, ssh, task or team, and one of the user's),
/// but each server the user adds takes one more; the cap is the number the daemon enforces.
pub(in crate::team) const SESSION_ROOM: usize = MAX_CONVERSATION_CONNECTIONS;

/// How long a run that began may still be connecting its servers: Claude Code connects them
/// as it starts, and Linux gives up on a connection not taken within 30 seconds.
pub(in crate::team) const CONNECTING: Duration = Duration::from_secs(30);

/// What one more Claude Code session takes in its Linux, with its MCP programs: the user report
/// that asked for this had a 3.9 GiB Linux under 1 GiB available with 4–5 sessions
/// open, about 600 MiB each. An account takes a new run only while `MemAvailable` (which counts
/// the cache Linux gives up at once) leaves this much for it and for each run about to start.
pub(in crate::team) const SESSION_MEMORY: u64 = 600 << 20;

/// Whether `capacity` leaves too little memory for one more session after `pending` runs that
/// may not use theirs yet.
pub(in crate::team) fn is_memory_low(capacity: &LinuxCapacity, pending: usize) -> bool {
    let sessions = u64::try_from(pending).unwrap_or(u64::MAX).saturating_add(1);
    capacity.memory_available < SESSION_MEMORY.saturating_mul(sessions)
}

/// Why an account has no room for one more session after its `starting` runs, if it has none:
/// memory first, which the user can raise, then MCP connections. A Linux not read says nothing.
pub(in crate::team) fn room_hold(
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

/// Why the pass holds `account` back, if it does: its sign-in first, since only a person ends
/// that.
pub(in crate::team) fn hold_of(account: &Account, starting: usize) -> Option<TeamRestReason> {
    if account.is_sign_in_ended {
        return Some(TeamRestReason::SignInEnded);
    }
    room_hold(account.capacity, account.connections, starting)
}

/// How an account's MCP connections stand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::team) struct Connections {
    /// Held open now by the account's conversations, tasks and chats alike.
    pub(in crate::team) open: usize,
    /// Its runs that began within [`CONNECTING`], which may not hold theirs yet.
    pub(in crate::team) connecting: usize,
}

impl Connections {
    /// Whether one more session, after `starting` runs that have not opened theirs yet, could
    /// find the account without room for its connections.
    pub(in crate::team) fn is_full(self, starting: usize) -> bool {
        let sessions = self.connecting.saturating_add(starting).saturating_add(1);
        self.open
            .saturating_add(SESSION_ROOM.saturating_mul(sessions))
            > MAX_CONNECTIONS
    }
}

/// The account's runs that were handed to it and have not started their program yet.
pub(in crate::team) fn starting(board: &Board, account: InstanceId) -> usize {
    board
        .entries()
        .filter(|entry| {
            entry.job.helper == Some(account) && entry.job.state == TeamJobState::Starting
        })
        .count()
}

impl Team {
    /// How `account`'s MCP connections stand at `now`, with the board's runs on it.
    pub(in crate::team) fn connections(
        &self,
        board: &Board,
        account: InstanceId,
        now: Instant,
    ) -> Connections {
        let connecting = board
            .entries()
            .filter(|entry| {
                entry.job.helper == Some(account)
                    && matches!(
                        entry.job.state,
                        TeamJobState::Working | TeamJobState::Pausing
                    )
                    && entry
                        .running_since
                        .is_some_and(|since| now.saturating_duration_since(since) < CONNECTING)
            })
            .count();
        Connections {
            open: self.linux.mcp_connections(account),
            connecting,
        }
    }

    /// Why `account` takes no run now, if it does not: its sign-in first, since only a person
    /// ends that. Its memory as last read: nothing reads it here.
    pub(in crate::team) fn account_hold(&self, account: InstanceId) -> Option<TeamRestReason> {
        if self.linux.is_sign_in_ended(account) {
            return Some(TeamRestReason::SignInEnded);
        }
        let board = self.board();
        let connections = self.connections(&board, account, Instant::now());
        room_hold(
            self.linux.capacity(account),
            connections,
            starting(&board, account),
        )
    }

    /// Keeps `holds` as what the app was told; whether that changed what it was told before.
    pub(in crate::team) fn tell_holds(&self, holds: HashMap<InstanceId, TeamRestReason>) -> bool {
        let mut told = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        if *told == holds {
            return false;
        }
        *told = holds;
        true
    }

    /// Whether an account the app was told of is held otherwise now: a pass with no task
    /// waiting still lets the app know a hold ended.
    pub(in crate::team) fn have_holds_changed(&self) -> bool {
        let told = self
            .holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        told.iter()
            .any(|(account, reason)| self.account_hold(*account) != Some(*reason))
    }

    /// One of `account`'s MCP connections closed: a pass looks again if that may have made
    /// the room a waiting task needs.
    pub(crate) fn connection_closed(&self, account: InstanceId) {
        let was_full = self
            .holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&account)
            == Some(&TeamRestReason::ConnectionsFull);
        if was_full {
            self.kick();
        }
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
