//! How many programs of an account's conversations run at once: each takes a few hundred
//! megabytes of its Linux. A conversation that wants one where there is no room has the one that
//! was idle the longest give its own up; that one gets another as soon as something is said in it.
//! None is taken from a conversation that works, waits for the person, or left commands running.
//! One that had to give its own up may wait for another as long as it takes, in its turn.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use tokio::sync::Notify;
use tokio::time::Instant;

/// How long nothing may change among them for one that waits for a place: a program that starts
/// or ends takes a few seconds.
const PLACE_WAIT: Duration = Duration::from_secs(30);
/// How long one waits though all of them are needed: a turn that everybody saw end leaves its
/// program idle a moment later.
const FULL_WAIT: Duration = Duration::from_secs(1);

/// Whether a program could make room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Standing {
    /// It starts or ends, which is over soon.
    Moving,
    /// It works, waits for the person, or left commands running.
    Needed,
    Idle,
    /// It could not be ended in time, and has its place no more: its keeper ends it some day.
    Stuck,
}

#[derive(Default)]
pub(crate) struct Programs {
    accounts: Mutex<Accounts>,
    /// One ended, or stands otherwise than it did.
    changed: Notify,
}

#[derive(Default)]
struct Accounts {
    next: u64,
    running: HashMap<InstanceId, Vec<Running>>,
    /// The turns of those that wait, oldest first.
    waiting: HashMap<InstanceId, VecDeque<u64>>,
}

struct Running {
    id: u64,
    standing: Standing,
    /// It stands so since then.
    since: Instant,
    /// It is to make room.
    is_asked: bool,
    rest: Arc<Notify>,
}

/// One program's place among them, for as long as it runs.
pub(super) struct Slot {
    programs: Arc<Programs>,
    account: InstanceId,
    id: u64,
    rest: Arc<Notify>,
}

/// The turn of one that waits for a place: behind those that waited before, and before whoever
/// comes later. Given up as it is dropped.
pub(super) struct Turn {
    programs: Arc<Programs>,
    account: InstanceId,
    id: u64,
}

enum Try {
    Taken(Slot),
    /// Somebody makes room.
    Soon,
    Full,
}

impl Programs {
    fn lock(&self) -> MutexGuard<'_, Accounts> {
        // Every change leaves it whole.
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place among the `limit` there are; none while all of them are needed where they are.
    pub(super) async fn take(self: &Arc<Self>, account: InstanceId, limit: usize) -> Option<Slot> {
        loop {
            let mut changed = std::pin::pin!(self.changed.notified());
            changed.as_mut().enable();
            let wait = match self.try_take(account, limit, None) {
                Try::Taken(slot) => return Some(slot),
                Try::Full => FULL_WAIT,
                Try::Soon => PLACE_WAIT,
            };
            tokio::time::timeout(wait, changed).await.ok()?;
        }
    }

    /// A turn among those of `account` that wait for a place.
    pub(super) fn wait(self: &Arc<Self>, account: InstanceId) -> Turn {
        let mut accounts = self.lock();
        let id = accounts.next;
        accounts.next += 1;
        accounts.waiting.entry(account).or_default().push_back(id);
        Turn {
            programs: Arc::clone(self),
            account,
            id,
        }
    }

    /// Resolves once `account` runs none any more.
    pub(super) async fn until_none(&self, account: InstanceId) {
        self.until_gone(account, u64::MAX).await;
    }

    /// Resolves once none of those is left that `account` runs now, whatever it runs by then.
    pub(super) fn until_these_go(
        self: &Arc<Self>,
        account: InstanceId,
    ) -> impl Future<Output = ()> + Send + use<> {
        let programs = Arc::clone(self);
        let next = programs.lock().next;
        async move { programs.until_gone(account, next).await }
    }

    /// Those before the one of the id `next`.
    async fn until_gone(&self, account: InstanceId, next: u64) {
        loop {
            let mut changed = std::pin::pin!(self.changed.notified());
            changed.as_mut().enable();
            let has_any = |accounts: &Accounts| {
                let running = accounts.running.get(&account);
                running.is_some_and(|running| running.iter().any(|one| one.id < next))
            };
            if !has_any(&self.lock()) {
                return;
            }
            changed.await;
        }
    }

    fn try_take(self: &Arc<Self>, account: InstanceId, limit: usize, turn: Option<u64>) -> Try {
        let mut accounts = self.lock();
        let accounts = &mut *accounts;
        let id = accounts.next;
        let waiting = accounts.waiting.get(&account);
        let ahead = waiting.map_or(0, |waiting| {
            let own = waiting.iter().position(|one| Some(*one) == turn);
            own.unwrap_or(waiting.len())
        });
        let running = accounts.running.entry(account).or_default();
        let has_place = |one: &&Running| one.standing != Standing::Stuck;
        // Theirs is the next one.
        let taken = running.iter().filter(has_place).count() + ahead;
        if taken < limit {
            let rest = Arc::new(Notify::new());
            running.push(Running {
                id,
                standing: Standing::Moving,
                since: Instant::now(),
                is_asked: false,
                rest: Arc::clone(&rest),
            });
            accounts.next += 1;
            return Try::Taken(Slot {
                programs: Arc::clone(self),
                account,
                id,
                rest,
            });
        }
        // More than one where the limit was lowered meanwhile.
        let wanted = taken + 1 - limit.max(1);
        let mut asked = running.iter().filter(|one| one.is_asked).count();
        while asked < wanted {
            let idle = running
                .iter_mut()
                .filter(|one| one.standing == Standing::Idle && !one.is_asked);
            let Some(oldest) = idle.min_by_key(|one| one.since) else {
                break;
            };
            oldest.is_asked = true;
            oldest.rest.notify_one();
            asked += 1;
        }
        let is_moving = |one: &&Running| one.standing == Standing::Moving && !one.is_asked;
        if limit > 0 && asked + running.iter().filter(is_moving).count() >= wanted {
            Try::Soon
        } else {
            Try::Full
        }
    }
}

impl Slot {
    fn change(&self, change: impl FnOnce(&mut Running) -> bool) {
        let mut accounts = self.programs.lock();
        let running = accounts.running.get_mut(&self.account);
        let own = running.and_then(|running| running.iter_mut().find(|one| one.id == self.id));
        if own.is_some_and(change) {
            drop(accounts);
            self.programs.changed.notify_waiters();
        }
    }

    /// Says how its program stands now.
    pub(super) fn stands(&self, standing: Standing) {
        self.change(|own| {
            if own.standing == standing {
                return false;
            }
            own.standing = standing;
            own.since = Instant::now();
            // One that moves after it was asked is on its way out.
            own.is_asked &= standing == Standing::Moving;
            true
        });
    }

    /// Resolves once the program is to make room.
    pub(super) async fn is_wanted(&self) {
        while !self.is_asked() {
            self.rest.notified().await;
        }
    }

    fn is_asked(&self) -> bool {
        let accounts = self.programs.lock();
        let running = accounts.running.get(&self.account);
        running.is_some_and(|running| running.iter().any(|one| one.id == self.id && one.is_asked))
    }
}

impl Turn {
    /// Resolves with a place among the `limit` there are, however long that takes.
    pub(super) async fn comes(&self, limit: usize) -> Slot {
        loop {
            let mut changed = std::pin::pin!(self.programs.changed.notified());
            changed.as_mut().enable();
            let tried = self.programs.try_take(self.account, limit, Some(self.id));
            if let Try::Taken(slot) = tried {
                return slot;
            }
            changed.await;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut accounts = self.programs.lock();
        if let Some(waiting) = accounts.waiting.get_mut(&self.account) {
            waiting.retain(|one| *one != self.id);
            if waiting.is_empty() {
                accounts.waiting.remove(&self.account);
            }
        }
        drop(accounts);
        self.programs.changed.notify_waiters();
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut accounts = self.programs.lock();
        if let Some(running) = accounts.running.get_mut(&self.account) {
            running.retain(|one| one.id != self.id);
            if running.is_empty() {
                accounts.running.remove(&self.account);
            }
        }
        drop(accounts);
        self.programs.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::{sleep, timeout};

    use super::*;

    async fn take(programs: &Arc<Programs>, account: InstanceId) -> Slot {
        let slot = programs.take(account, 2).await.expect("there is room");
        slot.stands(Standing::Needed);
        slot
    }

    /// Longer than anybody waits for a place: the clock runs ahead while nothing happens.
    const PATIENCE: Duration = Duration::from_secs(600);

    async fn comes_to_be_wanted(slot: &Slot, which: &str) {
        if timeout(PATIENCE, slot.is_wanted()).await.is_err() {
            panic!("nobody ever asked the {which} to make room");
        }
    }

    async fn is_wanted(slot: &Slot) -> bool {
        timeout(Duration::from_millis(1), slot.is_wanted())
            .await
            .is_ok()
    }

    #[tokio::test(start_paused = true)]
    async fn the_one_idle_the_longest_makes_room() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let (first, second) = (
            take(&programs, account).await,
            take(&programs, account).await,
        );
        assert!(programs.take(account, 2).await.is_none(), "both work");
        // Another account's do not count.
        let _others = take(&programs, InstanceId::generate()).await;
        second.stands(Standing::Idle);
        sleep(Duration::from_secs(1)).await;
        first.stands(Standing::Idle);
        second.stands(Standing::Idle);
        let next = {
            let programs = Arc::clone(&programs);
            tokio::spawn(async move { programs.take(account, 2).await })
        };
        comes_to_be_wanted(&second, "second").await;
        assert!(!is_wanted(&first).await);
        assert!(!next.is_finished(), "it runs still");
        drop(second);
        assert!(next.await.unwrap().is_some());
    }

    /// As where the app opens all the tabs it had at once.
    #[tokio::test(start_paused = true)]
    async fn one_that_starts_or_ends_is_waited_for() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let first = programs.take(account, 1).await.unwrap();
        let next = || {
            let programs = Arc::clone(&programs);
            tokio::spawn(async move { programs.take(account, 1).await })
        };
        let waiting = next();
        sleep(Duration::from_secs(20)).await;
        first.stands(Standing::Idle);
        comes_to_be_wanted(&first, "first").await;
        first.stands(Standing::Moving);
        sleep(Duration::from_secs(20)).await;
        assert!(!waiting.is_finished(), "each may take its time");
        drop(first);
        let second = waiting.await.unwrap().expect("the first made room");
        let waiting = next();
        sleep(Duration::from_secs(1)).await;
        second.stands(Standing::Needed);
        assert!(waiting.await.unwrap().is_none(), "it works after all");
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_works_again_is_left_alone_and_the_next_is_asked() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let (first, second) = (
            take(&programs, account).await,
            take(&programs, account).await,
        );
        first.stands(Standing::Idle);
        let next = {
            let programs = Arc::clone(&programs);
            tokio::spawn(async move { programs.take(account, 2).await.is_some() })
        };
        comes_to_be_wanted(&first, "first").await;
        second.stands(Standing::Idle);
        first.stands(Standing::Needed);
        comes_to_be_wanted(&second, "second").await;
        second.stands(Standing::Needed);
        assert!(!next.await.unwrap(), "nobody can make room");
        assert!(!is_wanted(&first).await);
    }

    #[tokio::test(start_paused = true)]
    async fn one_on_its_way_out_is_enough() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let (first, second) = (
            take(&programs, account).await,
            take(&programs, account).await,
        );
        first.stands(Standing::Idle);
        sleep(Duration::from_secs(1)).await;
        second.stands(Standing::Idle);
        let next = {
            let programs = Arc::clone(&programs);
            tokio::spawn(async move { programs.take(account, 2).await.is_some() })
        };
        comes_to_be_wanted(&first, "first").await;
        first.stands(Standing::Moving);
        sleep(Duration::from_millis(10)).await;
        assert!(!is_wanted(&second).await, "one place is all it needs");
        drop(first);
        assert!(next.await.unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_is_through_a_moment_later_makes_room() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let first = programs.take(account, 1).await.unwrap();
        first.stands(Standing::Needed);
        let next = {
            let programs = Arc::clone(&programs);
            tokio::spawn(async move { programs.take(account, 1).await.is_some() })
        };
        sleep(Duration::from_millis(100)).await;
        first.stands(Standing::Idle);
        comes_to_be_wanted(&first, "first").await;
        drop(first);
        assert!(next.await.unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_does_not_end_is_not_waited_for_without_end() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let first = programs.take(account, 1).await.unwrap();
        first.stands(Standing::Idle);
        assert!(programs.take(account, 1).await.is_none());
        assert!(programs.take(account, 0).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn those_that_wait_get_a_place_in_turn_and_before_whoever_comes_later() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let (first, second) = (
            take(&programs, account).await,
            take(&programs, account).await,
        );
        let turns: Vec<_> = (0..3).map(|_| programs.wait(account)).collect();
        let is_next = async |turn: &Turn| {
            let slot = timeout(Duration::from_millis(1), turn.comes(2)).await;
            slot.ok()
        };
        assert!(is_next(&turns[0]).await.is_none());
        drop(first);
        assert!(is_next(&turns[1]).await.is_none(), "one is before it");
        assert!(programs.take(account, 2).await.is_none(), "three are");
        let third = is_next(&turns[0]).await.expect("it is its turn");
        let mut turns = turns.into_iter();
        // It has its place; the next one gives up.
        drop((turns.next(), turns.next()));
        let last = turns.next().unwrap();
        assert!(is_next(&last).await.is_none());
        drop(second);
        let fourth = is_next(&last).await.expect("nobody is before it any more");
        drop((last, third, fourth));
        assert!(programs.take(account, 2).await.is_some());
    }

    /// One that waits has the idle ones make room, as whoever opens a new conversation does.
    #[tokio::test(start_paused = true)]
    async fn one_that_waits_asks_for_room() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let first = programs.take(account, 1).await.unwrap();
        first.stands(Standing::Needed);
        let turn = programs.wait(account);
        let waiting = tokio::spawn(async move { turn.comes(1).await });
        sleep(Duration::from_secs(600)).await;
        assert!(!waiting.is_finished() && !is_wanted(&first).await);
        first.stands(Standing::Idle);
        comes_to_be_wanted(&first, "first").await;
        drop(first);
        let got_one = timeout(PATIENCE, waiting).await;
        got_one.expect("it never got the place").unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_lower_limit_is_reached_by_the_next_that_is_opened() {
        let programs = Arc::new(Programs::default());
        let account = InstanceId::generate();
        let (first, second) = (
            take(&programs, account).await,
            take(&programs, account).await,
        );
        first.stands(Standing::Idle);
        second.stands(Standing::Idle);
        let next = {
            let programs = Arc::clone(&programs);
            tokio::spawn(async move { programs.take(account, 1).await.is_some() })
        };
        comes_to_be_wanted(&first, "first").await;
        comes_to_be_wanted(&second, "second").await;
        drop(first);
        sleep(Duration::from_millis(10)).await;
        assert!(!next.is_finished());
        drop(second);
        assert!(next.await.unwrap());
    }
}
