//! When an account's lists are read: once it started, when its Claude Code or a sign-in of it is
//! another, once a list is twelve hours old, and behind the back of whoever looks at an old one.
//! An account reads one at a time; a reading that fails leaves the list as it was.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_instance::EnginePlace;
use cm_model::InstanceId;
use cm_proto::{ClaudeEngineStanding, Event, InstanceState, InstanceStatus, SetupState};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use super::{ClaudeLists, keep, read};
use crate::daemon::Daemon;

/// A list older than this is read again.
const OLD_AFTER: SignedDuration = SignedDuration::from_hours(12);
/// How often the lists' age is looked at.
const TICK: Duration = Duration::from_mins(10);
/// An account that just changed is let settle: its version and its sign-ins come one by one.
const SETTLE: Duration = Duration::from_secs(1);
/// After a reading, how long someone who looks at an old list starts no other.
const NOT_AGAIN: Duration = Duration::from_mins(1);

/// What a list depends on. An account that changes any of it reads its lists again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sight {
    version: Option<String>,
    own: Option<String>,
    /// Whom the second place is signed in as, while conversations can work there.
    second: Option<Option<String>>,
}

impl Sight {
    /// `None` while Claude Code cannot be asked: Linux does not run, or is being set up.
    fn of(status: &InstanceStatus) -> Option<Self> {
        let version = status
            .claude_code
            .as_ref()
            .and_then(|claude_code| claude_code.version.clone());
        let is_set_up = version.is_some() || matches!(status.setup, Some(SetupState::Done));
        if status.state != InstanceState::Running || !is_set_up {
            return None;
        }
        let second = status
            .engines
            .as_deref()
            .filter(|engines| !engines.is_one_sign_in)
            .map(|engines| &engines.desktop)
            .filter(|desktop| desktop.state == ClaudeEngineStanding::Ready)
            .map(|desktop| desktop.email.clone());
        Some(Self {
            version,
            own: status.signed_in_as.clone(),
            second,
        })
    }

    fn places(&self) -> impl Iterator<Item = EnginePlace> {
        let second = self.second.is_some().then_some(EnginePlace::Second);
        std::iter::once(EnginePlace::Own).chain(second)
    }
}

#[derive(Debug, Default)]
struct Reader {
    /// The account as it stands; `None` while it cannot be asked.
    now: Option<Sight>,
    /// As it stood when its lists were last read or tried to be, and when that was.
    read: Option<(Sight, Instant)>,
    /// Held while a reading runs.
    turn: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug, Default)]
pub(super) struct Readers(Mutex<HashMap<InstanceId, Reader>>);

impl Readers {
    fn all(&self) -> MutexGuard<'_, HashMap<InstanceId, Reader>> {
        // Plain values; whole after any panic.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The account stands as `sight` now: whether that is worth a reading.
    fn saw(&self, instance: InstanceId, sight: Option<Sight>) -> bool {
        let mut all = self.all();
        let reader = all.entry(instance).or_default();
        if sight.is_none() {
            // Its next start reads again.
            reader.read = None;
        }
        let is_new = sight.is_some() && reader.now != sight;
        reader.now = sight;
        is_new
    }

    fn stands_as(&self, instance: InstanceId, sight: &Sight) -> bool {
        self.all()
            .get(&instance)
            .is_some_and(|reader| reader.now.as_ref() == Some(sight))
    }

    pub(super) fn forget(&self, instance: InstanceId) {
        self.all().remove(&instance);
    }

    #[cfg(all(feature = "fake", unix))]
    pub(super) fn forget_tries(&self, instance: InstanceId) {
        if let Some(reader) = self.all().get_mut(&instance) {
            reader.read = None;
        }
    }
}

impl ClaudeLists {
    /// Whether a list the account needs as it stands is missing, old, or another version's.
    fn is_old(&self, instance: InstanceId, sight: &Sight, now: Timestamp) -> bool {
        let kept = self.kept();
        sight.places().any(|place| {
            kept.get(&(instance, place)).is_none_or(|kept| {
                kept.version != sight.version || now.duration_since(kept.read_at) >= OLD_AFTER
            })
        })
    }

    /// The accounts whose lists are old and were not read, or tried to be, in the last `rest`.
    fn due(&self, rest: Duration) -> Vec<InstanceId> {
        let now = Timestamp::now();
        let waiting: Vec<(InstanceId, Sight)> = self
            .readers
            .all()
            .iter()
            .filter(|(_, reader)| {
                let read = reader.read.as_ref();
                read.is_none_or(|(_, at)| at.elapsed() >= rest)
            })
            .filter_map(|(id, reader)| Some((*id, reader.now.clone()?)))
            .collect();
        waiting
            .into_iter()
            .filter(|(id, sight)| self.is_old(*id, sight, now))
            .map(|(id, _)| id)
            .collect()
    }
}

/// Reads the accounts' lists as they come due, until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    for (instance, handle) in daemon.instances.all_with_ids() {
        saw(daemon, instance, &handle.status());
    }
    let shutdown = daemon.shutdown.clone();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(TICK);
        loop {
            let event = tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => Some(event),
                _ = ticks.tick() => None,
            };
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            match event {
                Some(Ok(Event::InstanceStatus(changed))) => {
                    saw(&daemon, changed.instance, &changed.status);
                }
                Some(Ok(Event::InstanceRemoved(removed))) => {
                    daemon.claude_models.forget(removed.id);
                }
                Some(Ok(_)) => {}
                Some(Err(RecvError::Lagged(_))) => {
                    for (instance, handle) in daemon.instances.all_with_ids() {
                        saw(&daemon, instance, &handle.status());
                    }
                }
                Some(Err(RecvError::Closed)) => return,
                None => {
                    for instance in daemon.claude_models.due(TICK / 2) {
                        tokio::spawn(read_lists(Arc::clone(&daemon), instance));
                    }
                }
            }
        }
    });
}

fn saw(daemon: &Arc<Daemon>, instance: InstanceId, status: &InstanceStatus) {
    let sight = Sight::of(status);
    if !daemon.claude_models.readers.saw(instance, sight.clone()) {
        return;
    }
    let Some(sight) = sight else { return };
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        if let Some(daemon) = daemon.upgrade()
            && daemon.claude_models.readers.stands_as(instance, &sight)
        {
            read_lists(daemon, instance).await;
        }
    });
}

/// Someone looks at the account's list.
pub(super) fn looked_at(daemon: &Arc<Daemon>, instance: InstanceId) {
    if daemon.claude_models.due(NOT_AGAIN).contains(&instance) {
        tokio::spawn(read_lists(Arc::clone(daemon), instance));
    }
}

/// Reads the account's lists, after the reading that runs; not again when that one read all.
async fn read_lists(daemon: Arc<Daemon>, instance: InstanceId) {
    let lists = &daemon.claude_models;
    let turn = {
        let mut all = lists.readers.all();
        Arc::clone(&all.entry(instance).or_default().turn)
    };
    let _turn = turn.lock().await;
    let sight = {
        let mut all = lists.readers.all();
        let Some(reader) = all.get_mut(&instance) else {
            return;
        };
        let Some(now) = reader.now.clone() else {
            return;
        };
        let was_read = reader.read.as_ref().is_some_and(|(read, _)| *read == now);
        reader.read = Some((now.clone(), Instant::now()));
        (now, was_read)
    };
    let (sight, was_read) = sight;
    if was_read && !lists.is_old(instance, &sight, Timestamp::now()) {
        return;
    }
    let account = daemon
        .instances
        .get(instance)
        .and_then(|handle| handle.account().cloned());
    let Some(account) = account else { return };
    for place in sight.places() {
        match read::read(&account, place, &lists.own_runs).await {
            Ok(reading) => {
                keep(&daemon, (instance, place), reading, sight.version.clone()).await;
            }
            Err(why) => {
                tracing::warn!(%instance, ?place, why, "what an account's Claude Code offers could not be read");
            }
        }
    }
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
