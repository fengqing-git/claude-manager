//! What an account's Linux has left for more Claude Code sessions, for the crew's scheduler
//! (`docs/delegation.md`〈帳號暫不接單〉). Read only when it asks, from the
//! same reading as the usage meters, at most every [`CAPACITY_PERIOD`] per account; never
//! starts Linux or counts as its activity. Nothing polls it. A reading goes by when Linux
//! gave it, so one that stopped answering soon says nothing rather than its last answer; and
//! whoever asks waits at most [`CAPACITY_BUDGET`], the read going on behind it.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::InstanceState;
use tokio::time::Instant;

use super::Meters;
use crate::daemon::Daemon;

/// How old a reading may be when it is asked for again.
pub(crate) const CAPACITY_PERIOD: Duration = Duration::from_secs(15);
/// A reading older than this says nothing: nobody asked meanwhile, or Linux did not answer.
const CAPACITY_KEPT: Duration = Duration::from_secs(60);
/// The longest a caller waits for a reading: Linux gets 5 seconds to answer, and a scheduling
/// pass or `helpers` should not wait that long on it. The last reading stands meanwhile.
const CAPACITY_BUDGET: Duration = Duration::from_secs(1);
/// A Linux with this many programs wanting each of its processors is busy.
const BUSY_LOAD: u32 = 2;

/// An account's running Linux, as it last said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxCapacity {
    /// `MemAvailable`: free memory with what Linux can take back at once, most of its file
    /// cache included.
    pub(crate) memory_available: u64,
    pub(crate) memory_total: u64,
    /// The processors this boot was given.
    pub(crate) cpus: u32,
    /// Sessions open in it now: Claude Code runs (tasks, chat tabs, terminals) and shells.
    pub(crate) sessions: u32,
    /// Programs that ran, or waited for a processor or a disk, on average over the last minute.
    pub(crate) load: u32,
}

impl LinuxCapacity {
    /// Whether it has so much to do that a program takes several times as long to start.
    pub(crate) fn is_busy(&self) -> bool {
        self.load >= self.cpus.max(1).saturating_mul(BUSY_LOAD)
    }
}

/// The last reading of each account.
#[derive(Default)]
pub(crate) struct Capacities {
    read: Mutex<HashMap<InstanceId, (Instant, LinuxCapacity)>>,
}

impl Capacities {
    fn read(&self) -> MutexGuard<'_, HashMap<InstanceId, (Instant, LinuxCapacity)>> {
        // Each change is one insert or removal.
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what Linux said at `at`; nothing, when it said nothing.
    fn keep(&self, id: InstanceId, at: Instant, capacity: Option<LinuxCapacity>) {
        match capacity {
            Some(capacity) => self.read().insert(id, (at, capacity)),
            None => self.read().remove(&id),
        };
    }

    fn last(&self, id: InstanceId, now: Instant) -> Option<LinuxCapacity> {
        self.read()
            .get(&id)
            .filter(|(at, _)| now.saturating_duration_since(*at) <= CAPACITY_KEPT)
            .map(|(_, capacity)| *capacity)
    }
}

/// What `read` says within [`CAPACITY_BUDGET`], else what `last` says; `read` goes on behind
/// the caller and keeps its answer for the next.
pub(crate) async fn within_budget<R>(
    read: R,
    last: impl FnOnce() -> Option<LinuxCapacity>,
) -> Option<LinuxCapacity>
where
    R: Future<Output = Option<LinuxCapacity>> + Send + 'static,
{
    match tokio::time::timeout(CAPACITY_BUDGET, tokio::spawn(read)).await {
        Ok(Ok(read)) => read,
        _ => last(),
    }
}

impl Meters {
    /// The account's Linux now, read unless read in the last [`CAPACITY_PERIOD`]; `None` while
    /// it does not run or has not said.
    pub(crate) async fn capacity(&self, daemon: &Daemon, id: InstanceId) -> Option<LinuxCapacity> {
        let Some(handle) = daemon.instances.get(id) else {
            self.capacities.keep(id, Instant::now(), None);
            return None;
        };
        let (is_running, sessions) = handle.with_status(|status| {
            (
                matches!(status.state, InstanceState::Running),
                status.sessions,
            )
        });
        let account = handle
            .account()
            .and_then(crate::runtime::Account::real)
            .filter(|_| is_running);
        let read = match account {
            Some(account) => {
                let (linux, machine) = tokio::join!(
                    account.linux_usage(CAPACITY_PERIOD),
                    account.machine_usage()
                );
                match (linux, machine) {
                    (Ok(Some(linux)), Ok(machine)) => Some((
                        linux.read_at,
                        LinuxCapacity {
                            memory_available: linux.memory_total.saturating_sub(linux.memory_used),
                            memory_total: linux.memory_total,
                            cpus: machine.cpus,
                            sessions,
                            load: linux.load.round() as u32,
                        },
                    )),
                    (Err(error), _) | (_, Err(error)) => {
                        super::note_failure(&error);
                        None
                    }
                    (Ok(None), _) => None,
                }
            }
            None => None,
        };
        match read {
            Some((at, capacity)) => self.capacities.keep(id, at, Some(capacity)),
            None => self.capacities.keep(id, Instant::now(), None),
        }
        self.last_capacity(id)
    }

    /// The last reading of the account, while it is recent enough to act on.
    pub(crate) fn last_capacity(&self, id: InstanceId) -> Option<LinuxCapacity> {
        self.capacities.last(id, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_busy_once_each_processor_has_several_programs_waiting() {
        let is_busy = |cpus, load| {
            let capacity = LinuxCapacity {
                memory_available: 1 << 30,
                memory_total: 4 << 30,
                cpus,
                sessions: 1,
                load,
            };
            capacity.is_busy()
        };
        assert!(!is_busy(4, 0));
        assert!(!is_busy(4, 7), "a build keeps every processor at work");
        assert!(is_busy(4, 8));
        assert!(is_busy(4, 60));
        assert!(!is_busy(0, 1), "processors not known");
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_answer_leaves_the_last_reading_and_keeps_going() {
        let read = |available: u64| LinuxCapacity {
            memory_available: available,
            memory_total: 4 << 30,
            cpus: 4,
            sessions: 1,
            load: 0,
        };
        let quick = within_budget(async move { Some(read(2 << 30)) }, || None).await;
        assert_eq!(quick, Some(read(2 << 30)));
        let (done, finished) = tokio::sync::oneshot::channel();
        let slow = async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let _ = done.send(());
            Some(read(1 << 30))
        };
        let started = Instant::now();
        let answered = within_budget(slow, || Some(read(3 << 30))).await;
        assert_eq!(answered, Some(read(3 << 30)), "the last reading stands");
        assert_eq!(started.elapsed(), CAPACITY_BUDGET);
        assert!(finished.await.is_ok(), "the read went on");
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_linux_gave_long_ago_says_nothing_even_when_given_again() {
        let capacities = Capacities::default();
        let id = InstanceId::generate();
        let read = LinuxCapacity {
            memory_available: 100 << 20,
            memory_total: 4 << 30,
            cpus: 4,
            sessions: 6,
            load: 0,
        };
        let answered = Instant::now();
        tokio::time::advance(CAPACITY_KEPT + Duration::from_secs(1)).await;
        // The probe gave its last answer again: Linux did not answer since.
        capacities.keep(id, answered, Some(read));
        assert_eq!(
            capacities.last(id, Instant::now()),
            None,
            "too old to hold the account"
        );
        capacities.keep(id, Instant::now(), Some(read));
        assert_eq!(capacities.last(id, Instant::now()), Some(read));
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_is_forgotten_once_nobody_asked_for_a_minute() {
        let capacities = Capacities::default();
        let id = InstanceId::generate();
        let read = LinuxCapacity {
            memory_available: 1 << 30,
            memory_total: 4 << 30,
            cpus: 4,
            sessions: 2,
            load: 0,
        };
        capacities.keep(id, Instant::now(), Some(read));
        assert_eq!(capacities.last(id, Instant::now()), Some(read));
        tokio::time::advance(CAPACITY_KEPT + Duration::from_secs(1)).await;
        assert_eq!(capacities.last(id, Instant::now()), None);
        capacities.keep(id, Instant::now(), Some(read));
        capacities.keep(id, Instant::now(), None);
        assert_eq!(
            capacities.last(id, Instant::now()),
            None,
            "a Linux that stopped says nothing"
        );
    }
}
