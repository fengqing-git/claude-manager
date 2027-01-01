//! The app's own notice window (`deskNotice.*`; docs/daemon-chat/remote.md〈桌面的通知小窗〉):
//! which cards it is to show now. Everything that may need the person, ended or went wrong is
//! followed here ([`follow`]) whether or not phones are paired, by the rules the phones'
//! notifications go by (`crate::remote::push`); [`stack`] decides what of it shows. An answer
//! goes where the app's own pages send theirs, never through here.

mod allow;
mod card;
mod chats;
mod crew;
mod ends;
mod follow;
pub(crate) mod handlers;
mod kept;
mod moves;
mod news;
mod quiet;
#[cfg(test)]
mod samples;
mod sight;
mod stack;
mod stopped;
mod text;
mod words;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{Language, Preferences};
use cm_proto::{DeskNoticeEnd, DeskNoticePlace, DeskNotices, Event, SetDeskSight};
use jiff::Timestamp;
use tokio::sync::Notify;
use tokio::time::Instant;

pub(crate) use self::follow::follow;

use self::card::{Card, Owner};
use self::stack::{Moment, Stack};
use crate::connection::ConnectionId;
use crate::events::EventBus;

/// What the notice window is to show, for as long as the daemon runs.
pub(crate) struct NoticeWindow {
    stack: Mutex<Stack>,
    /// When it next changes by itself may be another moment now.
    is_changed: Notify,
    /// What the person put away is to be kept.
    is_put_away: Notify,
    events: EventBus,
}

impl NoticeWindow {
    pub(crate) fn new(
        events: EventBus,
        preferences: &Preferences,
        language: Language,
    ) -> Arc<Self> {
        Arc::new(Self {
            stack: Mutex::new(Stack::new(preferences.notices.clone(), language)),
            is_changed: Notify::new(),
            is_put_away: Notify::new(),
            events,
        })
    }

    fn stack(&self) -> MutexGuard<'_, Stack> {
        self.stack.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what is known, and tells the window when it is to show something else.
    fn change<T>(&self, edit: impl FnOnce(&mut Stack, Moment) -> T) -> T {
        let at = Moment::now();
        let (result, is_put_away) = {
            let mut stack = self.stack();
            let result = edit(&mut stack, at);
            // Told while it is held, so that lists go out in their order.
            if let Some(notices) = stack.update(at) {
                self.events
                    .publish(Event::DeskNoticesChanged(Box::new(notices)));
            }
            (result, stack.put_away.is_changed())
        };
        self.is_changed.notify_one();
        if is_put_away {
            self.is_put_away.notify_one();
        }
        result
    }

    /// `cards` are all that `owner` says stand now.
    fn set(&self, owner: &Owner, cards: Vec<Card>, why: impl Fn(&str) -> DeskNoticeEnd) {
        self.change(|stack, at| stack.set(owner, cards, why, at.now));
    }

    fn clear(&self, owner: &Owner, why: DeskNoticeEnd) {
        if self.has(owner) {
            self.set(owner, Vec::new(), |_| why);
        }
    }

    fn tell(&self, card: Card) {
        self.change(|stack, at| stack.tell(card, at.now));
    }

    fn has(&self, owner: &Owner) -> bool {
        self.stack().has(owner)
    }

    /// Whether anyone says that the card `id` stands.
    fn stands(&self, id: &str) -> bool {
        self.stack().stands(id)
    }

    fn standing(&self, owner: &Owner) -> Vec<(String, DeskNoticePlace)> {
        self.stack().standing(owner)
    }

    pub(crate) fn list(&self) -> DeskNotices {
        self.stack().list(Instant::now())
    }

    fn dismiss(&self, ids: &[String]) -> Vec<DeskNoticePlace> {
        self.change(|stack, at| stack.dismiss(ids, at.wall))
    }

    fn see(&self, connection: ConnectionId, sight: SetDeskSight) {
        self.change(|stack, _| stack.see(connection, sight));
    }

    /// The connection ended: what its windows showed is in sight no more.
    pub(crate) fn forget(&self, connection: ConnectionId) {
        let had_said = self.stack().forget_sight(connection);
        if had_said {
            self.change(|_, _| ());
        }
    }

    /// Until something changed, or time alone changes what shows: then it is looked at.
    async fn pass_time(&self) {
        let deadline = self.stack().next_deadline(Moment::now());
        let due = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = self.is_changed.notified() => {}
            () = due => self.change(|_, _| ()),
        }
    }

    /// Until when it was to be quiet, once that is past.
    fn quiet_past(&self, now: Timestamp) -> Option<Timestamp> {
        self.stack().quiet_past(now)
    }
}
