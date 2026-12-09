//! One viewer's feed of a live conversation: the rest of what it opened with, then every event
//! in batches, the desktop's own state and Claude's requests of the app (desktop viewers only),
//! and after a `/clear` or a fork's naming the conversation that goes on, on the same feed. A
//! runner that is rebuilt (`chat/supervisor.rs`) goes on on the same feed too, from the new
//! runner's snapshot: its log has another `epoch`, and Claude's requests of the app the old one
//! had are withdrawn. It ends when the viewer leaves, falls behind (`lagged`), or the
//! conversation's last runner ends.

use std::collections::HashMap;
use std::sync::Arc;

use cm_proto::chat::limits::batch_limit;
use cm_proto::chat::{Capability, ChatAppRequest, ChatOpened, ChatRef, OpenChat};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use super::desktop::DesktopFeed;
use super::queue::{BATCH_EVERY, Batcher, ChatPush, Outbox};
use super::runners::{Opened, RunnerEvent};
use super::service::{ChatService, Live};
use super::viewers::{Viewer, Watching};

pub(super) struct Feed {
    service: Arc<ChatService>,
    viewer: Viewer,
    live: Arc<Live>,
    chat: ChatRef,
    /// The page it opened with said more follow.
    more_after: Option<u64>,
    batcher: Batcher,
    events: broadcast::Receiver<RunnerEvent>,
    outbox: Outbox,
    watching: Watching,
    desktop: DesktopFeed,
    flush_at: Option<Instant>,
    /// Claude's requests of the app this viewer was given and that were not withdrawn, so that
    /// none reaches it twice.
    requests: HashMap<String, ChatAppRequest>,
}

/// Where a log stands after what a viewer opened with.
fn position(opened: &ChatOpened, request: &OpenChat) -> (ChatRef, String, u64, Option<u64>) {
    match opened {
        ChatOpened::Snapshot(snapshot) => (
            snapshot.chat.clone(),
            snapshot.epoch.clone(),
            snapshot.next,
            None,
        ),
        ChatOpened::Events {
            next, has_later, ..
        } => (
            request.chat.clone(),
            request.epoch.clone().unwrap_or_default(),
            *next,
            has_later.then_some(*next),
        ),
        ChatOpened::Unknown => (request.chat.clone(), String::new(), 1, None),
    }
}

impl Feed {
    pub(super) fn new(
        service: &Arc<ChatService>,
        viewer: Viewer,
        live: Arc<Live>,
        opened: Opened,
        request: &OpenChat,
        outbox: Outbox,
    ) -> Self {
        let (chat, epoch, next, more_after) = position(&opened.opened, request);
        let limit = batch_limit(viewer.kind());
        let wants_desktop = viewer.is_desktop()
            && (viewer.has(Capability::DesktopControls) || viewer.has(Capability::Tasks));
        Self {
            service: Arc::clone(service),
            watching: Watching::new(
                &service.watchers,
                chat.clone(),
                Some(&live.host),
                viewer.kind(),
            ),
            batcher: Batcher::new(chat.clone(), epoch, next, limit),
            desktop: DesktopFeed::new(wants_desktop),
            viewer,
            live,
            chat,
            more_after,
            events: opened.events,
            outbox,
            flush_at: None,
            requests: HashMap::new(),
        }
    }

    /// None does any more: the daemon's sub-session rules answer every request
    /// (`super::sub_sessions`), and a start is a card in the conversation.
    fn wants_app_requests(&self) -> bool {
        false
    }

    /// A desktop that starts watching gets every request not yet answered, once.
    async fn opened_here(&mut self) {
        self.desktop.changed(Instant::now());
        if self.wants_app_requests()
            && let Ok(pending) = self.live.runner.app_requests().await
        {
            for request in pending {
                self.app_request(request);
            }
        }
    }

    fn app_request(&mut self, request: ChatAppRequest) {
        if request.is_withdrawn {
            self.requests.remove(&request.id);
        } else if self
            .requests
            .insert(request.id.clone(), request.clone())
            .is_some()
        {
            return;
        }
        self.outbox.send(ChatPush::AppRequest(request));
    }

    /// The `claude` that asked them is gone: every request it left is withdrawn.
    fn withdraw_requests(&mut self) {
        for (_, mut request) in std::mem::take(&mut self.requests) {
            request.is_withdrawn = true;
            self.outbox.send(ChatPush::AppRequest(request));
        }
    }

    pub(super) async fn run(mut self) {
        if !self.rest_of_page().await {
            return;
        }
        self.opened_here().await;
        let runner = Arc::clone(&self.live.runner);
        loop {
            let flush_at = self.flush_at;
            let desktop_at = self.desktop.due();
            let keep_on = tokio::select! {
                () = self.outbox.closed() => false,
                () = runner.finished() => {
                    self.flush();
                    false
                }
                received = self.events.recv() => self.heard(received).await,
                () = sleep_or_never(flush_at) => {
                    self.flush();
                    true
                }
                () = sleep_or_never(desktop_at) => {
                    self.desktop.push(&self.live, &self.outbox).await;
                    true
                }
            };
            if !keep_on || self.outbox.is_closed() {
                return;
            }
            if self.outbox.is_behind() {
                self.lagged();
                return;
            }
        }
    }

    /// The pages after one that said more follow, each with its own subscription.
    async fn rest_of_page(&mut self) -> bool {
        while let Some(next) = self.more_after.take() {
            let request = OpenChat {
                chat: self.chat.clone(),
                epoch: Some(self.batcher.epoch().to_owned()),
                after: Some(next.saturating_sub(1)),
            };
            let Ok(opened) = self.live.runner.open(request.clone()).await else {
                return false;
            };
            match &opened.opened {
                ChatOpened::Events {
                    events,
                    next,
                    has_later,
                } => {
                    if self.batcher.push(events).is_err() {
                        self.lagged();
                        return false;
                    }
                    self.flush();
                    self.more_after = has_later.then_some(*next);
                }
                other => {
                    let (chat, epoch, next, _) = position(other, &request);
                    self.batcher = Batcher::new(chat, epoch, next, batch_limit(self.viewer.kind()));
                    self.outbox.send(ChatPush::Opened(other.clone()));
                }
            }
            self.events = opened.events;
        }
        true
    }

    async fn heard(&mut self, received: Result<RunnerEvent, RecvError>) -> bool {
        match received {
            Ok(RunnerEvent::Events { chat, events }) => {
                if chat != self.chat {
                    return true;
                }
                if self.batcher.push(&events).is_err() {
                    self.lagged();
                    return false;
                }
                if self.flush_at.is_none() && !self.batcher.is_empty() {
                    self.flush_at = Some(Instant::now() + BATCH_EVERY);
                }
                true
            }
            Ok(RunnerEvent::Succeeded { previous, next }) if previous.chat() == &self.chat => {
                self.follow(next).await
            }
            Ok(RunnerEvent::Succeeded { .. }) => true,
            Ok(RunnerEvent::Named { stand_in, chat }) if stand_in == self.chat => {
                self.follow(chat).await
            }
            Ok(RunnerEvent::Named { .. }) => true,
            Ok(RunnerEvent::DesktopChanged) => {
                self.desktop.changed(Instant::now());
                true
            }
            Ok(RunnerEvent::AppRequest(request)) => {
                if self.wants_app_requests() {
                    self.app_request(request);
                }
                true
            }
            Err(RecvError::Lagged(_)) => {
                self.lagged();
                false
            }
            Err(RecvError::Closed) => {
                self.flush();
                self.rebuilt().await
            }
        }
    }

    /// The runner it followed ended: the one rebuilt after it goes on here, from its snapshot.
    /// False once none follows.
    async fn rebuilt(&mut self) -> bool {
        let request = OpenChat {
            chat: self.chat.clone(),
            epoch: Some(self.batcher.epoch().to_owned()),
            after: Some(self.batcher.next().saturating_sub(1)),
        };
        let Ok(mut opened) = self.live.runner.open(request.clone()).await else {
            return false;
        };
        self.service
            .lead_into_record(&self.live, &mut opened.opened)
            .await;
        let (chat, epoch, seq, more_after) = position(&opened.opened, &request);
        tracing::debug!(viewer = %self.viewer.id, "a chat viewer goes on with a rebuilt runner");
        if chat != self.chat && !self.outbox.send(ChatPush::Followed { chat: chat.clone() }) {
            return false;
        }
        if !self.outbox.send(ChatPush::Opened(opened.opened)) {
            return false;
        }
        if chat != self.chat {
            self.watching = Watching::new(
                &self.service.watchers,
                chat.clone(),
                Some(&self.live.host),
                self.viewer.kind(),
            );
        }
        self.batcher = Batcher::new(chat.clone(), epoch, seq, batch_limit(self.viewer.kind()));
        self.chat = chat;
        self.events = opened.events;
        self.more_after = more_after;
        self.flush_at = None;
        if !self.rest_of_page().await {
            return false;
        }
        self.withdraw_requests();
        self.opened_here().await;
        true
    }

    /// `/clear`, or a fork named: the same feed goes on with the conversation `next`, from its
    /// snapshot.
    async fn follow(&mut self, next: ChatRef) -> bool {
        self.flush();
        if !self.outbox.send(ChatPush::Followed { chat: next.clone() }) {
            return false;
        }
        let request = OpenChat {
            chat: next,
            epoch: None,
            after: None,
        };
        let Ok(mut opened) = self.live.runner.open(request.clone()).await else {
            return false;
        };
        // A fork once named has its own record, which holds the past it was forked with.
        self.service
            .lead_into_record(&self.live, &mut opened.opened)
            .await;
        let (chat, epoch, seq, more_after) = position(&opened.opened, &request);
        if !self.outbox.send(ChatPush::Opened(opened.opened)) {
            return false;
        }
        self.watching = Watching::new(
            &self.service.watchers,
            chat.clone(),
            Some(&self.live.host),
            self.viewer.kind(),
        );
        self.batcher = Batcher::new(chat.clone(), epoch, seq, batch_limit(self.viewer.kind()));
        self.chat = chat;
        self.events = opened.events;
        self.more_after = more_after;
        self.flush_at = None;
        if !self.rest_of_page().await {
            return false;
        }
        self.desktop.changed(Instant::now());
        true
    }

    fn flush(&mut self) {
        self.flush_at = None;
        for batch in self.batcher.take() {
            if !self.outbox.send(ChatPush::Events(batch)) {
                return;
            }
        }
    }

    fn lagged(&mut self) {
        self.flush_at = None;
        let next = self.batcher.next();
        tracing::debug!(viewer = %self.viewer.id, "a chat viewer fell behind");
        self.outbox.send(ChatPush::Lagged { next });
    }
}

async fn sleep_or_never(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
