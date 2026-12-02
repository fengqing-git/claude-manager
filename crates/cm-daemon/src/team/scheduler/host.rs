//! This computer's own memory (`docs/crew.md`〈席位〉): agents on it and the
//! accounts' Linux all draw on it, and a Mac that runs out stalls whole. A pass starts an
//! agent's run, or a run that boots an account's Linux, only while what the computer can hand
//! out leaves room for it, for what the pass started before it, and for what started within
//! [`WARMUP`] and may not show in the reading yet, above a [`reserve`] the computer and the
//! person keep. What already runs goes on; a task held waits and starts by itself once memory
//! frees up. One agent's run may start while none runs on this computer, so agents never wait
//! for memory something else holds; a reading that failed holds nothing.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;

use super::plan::WorkerKey;

/// What one agent's run is taken to need at first: its program and the tools it runs.
pub(crate) const AGENT_MEMORY: u64 = 1 << 30;
/// What an account's Linux takes at first once booted, at most its own memory: later readings
/// see it grow as its sessions use more.
pub(crate) const LINUX_MEMORY: u64 = 2 << 30;
/// How long a run or a Linux that started may not show its memory in a reading yet.
pub(crate) const WARMUP: Duration = Duration::from_secs(60);
const MIN_RESERVE: u64 = 1 << 30;
const MAX_RESERVE: u64 = 3 << 30;
const UNKNOWN: u64 = u64::MAX;

/// What the computer keeps for itself and the person: a tenth of its memory, 1 to 3 GiB.
pub(crate) fn reserve(total: u64) -> u64 {
    (total / 10).clamp(MIN_RESERVE, MAX_RESERVE)
}

/// What booting a Linux of `memory_mib` takes at first.
pub(crate) fn linux_memory(memory_mib: u32) -> u64 {
    (u64::from(memory_mib) << 20).min(LINUX_MEMORY)
}

/// This computer's memory as read just before a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HostMemory {
    /// What it can hand out now without compressing or paging anything out.
    pub(crate) available: u64,
    pub(crate) total: u64,
}

impl HostMemory {
    /// `None` when either figure cannot be read.
    pub(crate) fn read() -> Option<Self> {
        #[cfg(all(feature = "fake", unix))]
        if crate::testing::is_memory_unknown() {
            return None;
        }
        let total = cm_platform::physical_memory_bytes().ok()?;
        let available = cm_platform::available_memory_bytes().ok()?;
        Some(Self { available, total })
    }
}

/// What a pass may still start on this computer, as it plans: shared by the pass's checks and
/// the starts it makes.
#[derive(Debug)]
pub(crate) struct HostRoom {
    /// Bytes left above the reserve, or [`UNKNOWN`].
    left: AtomicU64,
    /// Agents' runs on this computer, running or started by this pass.
    agents: AtomicUsize,
    /// Accounts whose Linux a run of this pass boots: counted once.
    booted: Mutex<HashSet<InstanceId>>,
}

impl Default for HostRoom {
    fn default() -> Self {
        Self::new(None, 0, 0)
    }
}

impl HostRoom {
    /// `memory` above its reserve, less `warming` (what started within [`WARMUP`]), with
    /// `agents` agents' runs going on.
    pub(crate) fn new(memory: Option<HostMemory>, warming: u64, agents: usize) -> Self {
        let left = memory.map_or(UNKNOWN, |memory| {
            memory
                .available
                .saturating_sub(reserve(memory.total))
                .saturating_sub(warming)
                .min(UNKNOWN - 1)
        });
        Self {
            left: AtomicU64::new(left),
            agents: AtomicUsize::new(agents),
            booted: Mutex::default(),
        }
    }

    fn fits(&self, cost: u64) -> bool {
        let left = self.left.load(Ordering::Relaxed);
        left == UNKNOWN || left >= cost
    }

    fn take(&self, cost: u64) {
        let _ = self
            .left
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                (left != UNKNOWN).then(|| left.saturating_sub(cost))
            });
    }

    fn is_booted(&self, account: InstanceId) -> bool {
        self.booted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&account)
    }

    /// Whether one more agent's run may start.
    pub(crate) fn admits_agent(&self) -> bool {
        self.agents.load(Ordering::Relaxed) == 0 || self.fits(AGENT_MEMORY)
    }

    /// Whether a run on `account` may start, when it boots a Linux taking `boot` (none while
    /// it runs or starts already).
    pub(crate) fn admits_account(&self, account: InstanceId, boot: u64) -> bool {
        boot == 0 || self.is_booted(account) || self.fits(boot)
    }

    /// The pass starts a run on `worker`, which boots a Linux taking `boot` for an account.
    pub(crate) fn took(&self, worker: &WorkerKey, boot: u64) {
        match worker {
            WorkerKey::Agent(_) => {
                self.agents.fetch_add(1, Ordering::Relaxed);
                self.take(AGENT_MEMORY);
            }
            WorkerKey::Account(account) if boot > 0 => {
                let is_new = self
                    .booted
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(*account);
                if is_new {
                    self.take(boot);
                }
            }
            WorkerKey::Account(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn room(available: u64, total: u64, warming: u64, agents: usize) -> HostRoom {
        HostRoom::new(Some(HostMemory { available, total }), warming, agents)
    }

    #[test]
    fn the_reserve_is_a_tenth_between_one_and_three_gib() {
        assert_eq!(reserve(8 * GIB), GIB);
        assert_eq!(reserve(18 * GIB), 18 * GIB / 10);
        assert_eq!(reserve(64 * GIB), 3 * GIB);
    }

    #[test]
    fn agents_start_while_memory_is_left_above_the_reserve() {
        // 18 GiB with 5 GiB available: 3.2 GiB above the reserve takes three agents.
        let room = room(5 * GIB, 18 * GIB, 0, 1);
        let agent = WorkerKey::Agent("codex".into());
        let mut started = 0;
        while room.admits_agent() {
            room.took(&agent, 0);
            started += 1;
        }
        assert_eq!(started, 3);
    }

    #[test]
    fn what_started_recently_counts_before_the_reading_shows_it() {
        let room = room(5 * GIB, 18 * GIB, 3 * GIB, 1);
        assert!(!room.admits_agent());
    }

    #[test]
    fn one_agent_starts_while_none_runs_even_when_memory_is_short() {
        let room = room(GIB / 2, 18 * GIB, 0, 0);
        assert!(room.admits_agent());
        room.took(&WorkerKey::Agent("codex".into()), 0);
        assert!(!room.admits_agent());
    }

    #[test]
    fn a_linux_booted_by_the_pass_counts_once() {
        let account = InstanceId::generate();
        let room = room(5 * GIB, 18 * GIB, 0, 1);
        let boot = linux_memory(4096);
        assert_eq!(boot, 2 * GIB);
        assert!(room.admits_account(account, boot));
        room.took(&WorkerKey::Account(account), boot);
        room.took(&WorkerKey::Account(account), boot);
        assert_eq!(
            room.left.load(Ordering::Relaxed),
            5 * GIB - reserve(18 * GIB) - 2 * GIB
        );
        assert!(room.admits_account(account, boot), "it boots already");
        let other = InstanceId::generate();
        assert!(!room.admits_account(other, boot));
        assert!(
            room.admits_account(other, 0),
            "a running Linux takes nothing new"
        );
    }

    #[test]
    fn an_unread_computer_holds_nothing() {
        let room = HostRoom::default();
        for _ in 0..100 {
            assert!(room.admits_agent());
            room.took(&WorkerKey::Agent("codex".into()), 0);
        }
        assert!(room.admits_account(InstanceId::generate(), 64 * GIB));
    }

    #[test]
    fn this_computer_can_be_read() {
        let memory = HostMemory::read().expect("read this computer's memory");
        assert!(memory.available <= memory.total);
    }
}
