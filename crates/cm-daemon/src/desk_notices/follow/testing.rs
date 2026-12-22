//! A notice window whose clock runs, as the followers' tests watch it.

use std::sync::Arc;
use std::time::Duration;

use cm_model::{Language, Preferences};
use cm_proto::{DeskNotice, DeskNoticeEnd, DeskNotices, Event};
use tokio::sync::broadcast::Receiver;
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::desk_notices::NoticeWindow;
use crate::events::EventBus;

pub(super) struct Watched {
    pub(super) window: Arc<NoticeWindow>,
    pub(super) shutdown: CancellationToken,
    events: Receiver<Event>,
    _ends: DropGuard,
}

impl Watched {
    pub(super) fn new() -> Self {
        let bus = EventBus::new();
        let events = bus.subscribe();
        let window = NoticeWindow::new(bus, &Preferences::default(), Language::En);
        let shutdown = CancellationToken::new();
        let (clock, stop) = (Arc::clone(&window), shutdown.clone());
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = stop.cancelled() => return,
                    () = clock.pass_time() => {}
                }
            }
        });
        Self {
            window,
            events,
            _ends: shutdown.clone().drop_guard(),
            shutdown,
        }
    }

    /// The list once `time` passed.
    pub(super) async fn after(&self, time: Duration) -> DeskNotices {
        tokio::time::sleep(time).await;
        self.window.list()
    }

    /// The list once everyone had their turn.
    pub(super) async fn now(&self) -> DeskNotices {
        self.after(Duration::from_millis(1)).await
    }

    /// The lists told since the last time.
    pub(super) fn told(&mut self) -> Vec<DeskNotices> {
        let mut told = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            if let Event::DeskNoticesChanged(notices) = event {
                told.push(*notices);
            }
        }
        told
    }
}

pub(super) fn ids(list: &DeskNotices) -> Vec<&str> {
    list.notices
        .iter()
        .map(|notice| notice.id.as_str())
        .collect()
}

pub(super) fn only(list: &DeskNotices) -> &DeskNotice {
    assert_eq!(list.notices.len(), 1, "{:?}", ids(list));
    &list.notices[0]
}

/// Why the card that left last did.
pub(super) fn last_left(list: &DeskNotices) -> Option<DeskNoticeEnd> {
    list.left.last().map(|left| left.why)
}
