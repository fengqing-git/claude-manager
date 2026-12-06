//! Each list phones read, kept as last built, and what changed in it told to the phones that
//! watch it: a list is built again when what it is made of changed, at most once every
//! [`limits::LIST_EVENT_INTERVAL`], and only while a phone watches it; changes that came together
//! go out as one batch. Nothing is read for a list nobody watches or asks for.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_chat_proto::InstanceId;
use cm_proto::ApiError;
use cm_remote::api::{ListChange, ListChanges, limits};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::Lists;
use super::build::{Asked, Built, build};
use super::diff::settle;
use super::names::ChatTitles;
use super::words::Language;

/// A list as a phone asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FeedKey {
    pub(crate) account: InstanceId,
    pub(crate) background: bool,
    pub(crate) language: Language,
}

/// What changed in one list.
#[derive(Debug)]
pub(crate) struct ListBatch {
    pub(crate) key: FeedKey,
    pub(crate) changes: ListChanges,
    /// Rows the list did not hold before, for the log.
    pub(crate) new_rows: usize,
}

/// Lists watched are read again this often even when nothing said they changed, which also
/// keeps the computer's index of them current.
const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// A list nobody watched or asked for since is forgotten.
const FORGET_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct Feed {
    last: tokio::sync::Mutex<Option<Arc<Built>>>,
    watchers: AtomicUsize,
    is_dirty: AtomicBool,
    built_at: Mutex<Option<Instant>>,
}

impl Feed {
    fn built_at(&self) -> MutexGuard<'_, Option<Instant>> {
        self.built_at.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_due(&self, now: Instant) -> bool {
        let built = *self.built_at();
        match built {
            None => true,
            Some(at) => {
                let since = now.saturating_duration_since(at);
                (self.is_dirty.load(Ordering::Acquire) && since >= limits::LIST_EVENT_INTERVAL)
                    || since >= REFRESH_EVERY
            }
        }
    }
}

pub(crate) struct ListFeeds {
    lists: Arc<dyn Lists>,
    titles: Arc<ChatTitles>,
    feeds: Mutex<HashMap<FeedKey, Arc<Feed>>>,
    revision: AtomicU64,
    sender: broadcast::Sender<Arc<ListBatch>>,
}

/// A phone watches a list while it holds this.
pub(crate) struct Watching {
    feeds: Weak<ListFeeds>,
    key: FeedKey,
}

impl Watching {
    pub(crate) fn key(&self) -> FeedKey {
        self.key
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(feeds) = self.feeds.upgrade() {
            let feed = feeds.feed(self.key);
            let _ = feed
                .watchers
                .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                    count.checked_sub(1)
                });
        }
    }
}

fn now_micros() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_microsecond()).unwrap_or(0)
}

impl ListFeeds {
    pub(crate) fn new(lists: Arc<dyn Lists>) -> Arc<Self> {
        Arc::new(Self {
            titles: ChatTitles::new(Arc::clone(&lists)),
            lists,
            feeds: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(0),
            sender: broadcast::channel(256).0,
        })
    }

    pub(crate) fn lists(&self) -> &Arc<dyn Lists> {
        &self.lists
    }

    /// The titles a phone sees outside the lists, the same as in them.
    pub(crate) fn titles(&self) -> &Arc<ChatTitles> {
        &self.titles
    }

    fn map(&self) -> MutexGuard<'_, HashMap<FeedKey, Arc<Feed>>> {
        self.feeds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn feed(&self, key: FeedKey) -> Arc<Feed> {
        Arc::clone(self.map().entry(key).or_default())
    }

    /// The next revision: above every earlier one, and above those of an earlier daemon as long
    /// as the clock does not go back.
    fn next_revision(&self) -> u64 {
        let now = now_micros();
        let mut previous = self.revision.load(Ordering::Acquire);
        loop {
            let next = previous.saturating_add(1).max(now);
            match self.revision.compare_exchange(
                previous,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return next,
                Err(seen) => previous = seen,
            }
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Arc<ListBatch>> {
        self.sender.subscribe()
    }

    pub(crate) fn watch(self: &Arc<Self>, key: FeedKey) -> Watching {
        let feed = self.feed(key);
        feed.watchers.fetch_add(1, Ordering::AcqRel);
        feed.is_dirty.store(true, Ordering::Release);
        Watching {
            feeds: Arc::downgrade(self),
            key,
        }
    }

    /// The list read now; what changed since it was last read goes to those who watch it.
    pub(crate) async fn fresh(&self, key: FeedKey) -> Result<Arc<Built>, ApiError> {
        self.refresh(key, true).await
    }

    /// The list as last built, or read now when it never was or the computer said it changed
    /// since: nobody may watch it to read it again.
    pub(crate) async fn latest(&self, key: FeedKey) -> Result<Arc<Built>, ApiError> {
        self.refresh(key, false).await
    }

    /// [`Self::latest`] when it `holds` what a phone asks about, else the list read now: a phone
    /// may show what the computer found after its last read, without anything saying so.
    pub(crate) async fn holding(
        &self,
        key: FeedKey,
        holds: impl Fn(&Built) -> bool,
    ) -> Result<Arc<Built>, ApiError> {
        let built = self.latest(key).await?;
        if holds(&built) {
            return Ok(built);
        }
        self.fresh(key).await
    }

    async fn refresh(&self, key: FeedKey, is_wanted_now: bool) -> Result<Arc<Built>, ApiError> {
        let feed = self.feed(key);
        let mut last = feed.last.lock().await;
        if let Some(built) = last.as_ref()
            && !is_wanted_now
            && !feed.is_dirty.load(Ordering::Acquire)
        {
            return Ok(Arc::clone(built));
        }
        feed.is_dirty.store(false, Ordering::Release);
        *feed.built_at() = Some(Instant::now());
        let parts = match self.lists.read(key.account).await {
            Ok(parts) => parts,
            Err(error) => {
                feed.is_dirty.store(true, Ordering::Release);
                return Err(error);
            }
        };
        let asked = Asked {
            account: key.account,
            background: key.background,
            words: key.language.words(),
        };
        let mut built = build(&parts, asked);
        let changes = settle(&mut built, last.as_deref(), self.next_revision());
        let built = Arc::new(built);
        // Told while still held, so batches go out in the order of their revisions.
        if !changes.is_empty() && feed.watchers.load(Ordering::Acquire) > 0 {
            let new_rows = last.as_ref().map_or(0, |last| {
                built
                    .rows
                    .iter()
                    .filter(|row| !last.by_session.contains_key(&row.chat.session))
                    .count()
            });
            self.tell(key, built.revision, changes, new_rows);
        }
        *last = Some(Arc::clone(&built));
        Ok(built)
    }

    fn tell(&self, key: FeedKey, revision: u64, changes: Vec<ListChange>, new_rows: usize) {
        let mut said = ListChanges {
            account: key.account,
            background: key.background,
            revision,
            changes,
        };
        let size = serde_json::to_vec(&said).map_or(usize::MAX, |bytes| bytes.len());
        if size > limits::LIST_BATCH_BYTES {
            said.changes = vec![ListChange::Reload];
        }
        let _ = self.sender.send(Arc::new(ListBatch {
            key,
            changes: said,
            new_rows,
        }));
    }

    /// Something of `account`'s lists may have changed: they are read again at the next turn.
    pub(crate) fn touch(&self, account: InstanceId) {
        for (key, feed) in self.map().iter() {
            if key.account == account {
                feed.is_dirty.store(true, Ordering::Release);
            }
        }
    }

    fn touch_all(&self) {
        for feed in self.map().values() {
            feed.is_dirty.store(true, Ordering::Release);
        }
    }

    /// The watched lists that are due, read again; those nobody wants are forgotten.
    async fn turn(&self, now: Instant) {
        let due: Vec<FeedKey> = {
            let mut map = self.map();
            map.retain(|_, feed| {
                feed.watchers.load(Ordering::Acquire) > 0
                    || feed
                        .built_at()
                        .is_some_and(|at| now.saturating_duration_since(at) < FORGET_AFTER)
            });
            map.iter()
                .filter(|(_, feed)| feed.watchers.load(Ordering::Acquire) > 0 && feed.is_due(now))
                .map(|(key, _)| *key)
                .collect()
        };
        for key in due {
            if let Err(error) = self.refresh(key, true).await {
                tracing::debug!(code = %error.code, "an account's list could not be read for the phones");
            }
        }
    }

    /// Follows what the lists are made of until `shutdown`.
    pub(crate) fn start(self: &Arc<Self>, shutdown: CancellationToken) {
        self.titles.start(shutdown.clone());
        let this = Arc::downgrade(self);
        let mut changes = self.lists.changes();
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(limits::LIST_EVENT_INTERVAL);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    change = changes.recv() => {
                        let Some(this) = this.upgrade() else { return };
                        match change {
                            Ok(account) => this.touch(account),
                            Err(broadcast::error::RecvError::Lagged(_)) => this.touch_all(),
                            Err(broadcast::error::RecvError::Closed) => return,
                        }
                    }
                    _ = ticks.tick() => {
                        let Some(this) = this.upgrade() else { return };
                        this.turn(Instant::now()).await;
                    }
                }
            }
        });
    }
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
