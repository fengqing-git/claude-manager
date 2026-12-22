//! What the clones of one service share: answers, whose turn it is to ask, and the pace of all
//! requests.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio::time::{Instant, sleep_until};

const CAPACITY: usize = 128;
const REQUEST_INTERVAL: Duration = Duration::from_secs(1);

/// Answers that are good for a while. The lock is never held while anything is waited for.
pub(super) struct Answers<K, V>(Mutex<State<K, V>>);

struct State<K, V> {
    kept: VecDeque<Kept<K, V>>,
    asking: Vec<Asking<K>>,
}

struct Kept<K, V> {
    key: K,
    value: V,
    since: Instant,
    until: Instant,
}

struct Asking<K> {
    key: K,
    proxy: [u8; 32],
    /// Gone once nobody has the turn or waits for it.
    turn: Weak<AsyncMutex<()>>,
}

pub(super) enum Answer<'a, K, V> {
    Kept(V),
    Wanted(Turn<'a, K, V>),
}

/// The right to ask for one answer through one proxy. Others who want the same wait until this
/// is dropped; then they find the answer kept, or the next of them has the turn.
pub(super) struct Turn<'a, K, V> {
    answers: &'a Answers<K, V>,
    key: K,
    _held: OwnedMutexGuard<()>,
}

/// Lets one request a second out, in the order they were wanted.
#[derive(Default)]
pub(super) struct Pace(AsyncMutex<Option<Instant>>);

impl<K, V> Default for Answers<K, V> {
    fn default() -> Self {
        Self(Mutex::new(State {
            kept: VecDeque::new(),
            asking: Vec::new(),
        }))
    }
}

impl<K: Clone + PartialEq, V: Clone> Answers<K, V> {
    pub(super) fn get(&self, key: &K) -> Option<V> {
        self.0.lock().get(key, None)
    }

    pub(super) fn keep(&self, key: K, value: V, ttl: Duration) {
        self.0.lock().keep(key, value, ttl);
    }

    /// The answer to `key`, or the turn to ask for it through `proxy`. With `refresh`, only an
    /// answer that someone else gets from now on will do.
    pub(super) async fn find(&self, key: K, proxy: [u8; 32], refresh: bool) -> Answer<'_, K, V> {
        let since = refresh.then(Instant::now);
        let turn = {
            let mut state = self.0.lock();
            if let Some(value) = state.get(&key, since) {
                return Answer::Kept(value);
            }
            state.turn(&key, proxy)
        };
        let held = turn.lock_owned().await;
        let kept = self.0.lock().get(&key, since);
        match kept {
            Some(value) => Answer::Kept(value),
            None => Answer::Wanted(Turn {
                answers: self,
                key,
                _held: held,
            }),
        }
    }
}

impl<K: Clone + PartialEq, V: Clone> State<K, V> {
    fn get(&mut self, key: &K, since: Option<Instant>) -> Option<V> {
        let now = Instant::now();
        self.kept.retain(|kept| kept.until > now);
        self.kept
            .iter()
            .find(|kept| kept.key == *key && since.is_none_or(|since| kept.since > since))
            .map(|kept| kept.value.clone())
    }

    fn keep(&mut self, key: K, value: V, ttl: Duration) {
        self.kept.retain(|kept| kept.key != key);
        if self.kept.len() == CAPACITY {
            self.kept.pop_front();
        }
        let since = Instant::now();
        self.kept.push_back(Kept {
            key,
            value,
            since,
            until: since + ttl,
        });
    }

    fn turn(&mut self, key: &K, proxy: [u8; 32]) -> Arc<AsyncMutex<()>> {
        self.asking.retain(|asking| asking.turn.strong_count() > 0);
        let current = self
            .asking
            .iter()
            .filter(|asking| asking.key == *key && asking.proxy == proxy)
            .find_map(|asking| asking.turn.upgrade());
        current.unwrap_or_else(|| {
            let turn = Arc::default();
            self.asking.push(Asking {
                key: key.clone(),
                proxy,
                turn: Arc::downgrade(&turn),
            });
            turn
        })
    }
}

impl<K: Clone + PartialEq, V: Clone> Turn<'_, K, V> {
    /// An answer from before, for a turn that a refresh was given.
    pub(super) fn kept(&self) -> Option<V> {
        self.answers.get(&self.key)
    }

    pub(super) fn keep(self, value: V, ttl: Duration) -> V {
        self.answers.keep(self.key, value.clone(), ttl);
        value
    }
}

impl Pace {
    /// Waits for the moment of the next request. One who gives up takes no moment from others.
    pub(super) async fn wait(&self) {
        let mut last = self.0.lock().await;
        if let Some(last) = *last {
            sleep_until(last + REQUEST_INTERVAL).await;
        }
        *last = Some(Instant::now());
    }
}
