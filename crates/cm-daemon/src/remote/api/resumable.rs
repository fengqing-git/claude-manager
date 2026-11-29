//! A phone that shows a conversation nothing runs (`cannotSend: notRunning`) hears, without
//! asking, when whether it can take it up changes (`cannotResume`): the computer's engine turned
//! off or on, the server paused or gave it back, a folder or an account changed, or anything the
//! daemon hears of no other way (a folder moved on disk), looked at again every chat tick. The
//! status is said again as a `statusChanged` that takes no new number: its `seq` is the last one
//! the phone has (0 right after a snapshot), and `next` stays as it was.

use cm_chat_proto::{
    CannotResume, CannotSend, ChatEvent, ChatEventBatch, ChatEventBody, ChatOpened, ChatRef,
    ChatStatus, Timestamp,
};
use cm_proto::Event;
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;

use crate::chat::ChatService;

/// Where a phone's view of one conversation stands: the stream it is on and the last status it
/// was given, for saying it again.
#[derive(Debug, Default)]
pub(super) struct Standing {
    epoch: String,
    next: u64,
    /// The conversation the status was worked out for, and the status.
    status: Option<(ChatRef, ChatStatus)>,
    /// When the conversation last moved, as far as the phone was told.
    last_at: Option<Timestamp>,
}

impl Standing {
    /// What the phone was given on opening `chat` (or opening it again), `asked` the epoch it
    /// asked for.
    pub(super) fn opened(&mut self, chat: &ChatRef, asked: Option<&str>, opened: &ChatOpened) {
        match opened {
            ChatOpened::Snapshot(snapshot) => {
                self.epoch.clone_from(&snapshot.epoch);
                self.next = snapshot.next;
                self.status = Some((snapshot.chat.clone(), snapshot.status.clone()));
                self.last_at = snapshot.items.iter().map(|item| item.at).max();
            }
            ChatOpened::Events { events, next, .. } => {
                if let Some(asked) = asked {
                    asked.clone_into(&mut self.epoch);
                }
                self.next = *next;
                self.status = None;
                self.last_at = None;
                self.heard_events(chat, events);
            }
            ChatOpened::Unknown => *self = Self::default(),
        }
    }

    /// A batch the phone was sent.
    pub(super) fn heard(&mut self, chat: &ChatRef, batch: &ChatEventBatch) {
        self.epoch.clone_from(&batch.epoch);
        self.next = batch.next;
        self.heard_events(chat, &batch.events);
    }

    fn heard_events(&mut self, chat: &ChatRef, events: &[ChatEvent]) {
        for event in events {
            self.last_at = Some(self.last_at.map_or(event.at, |at| at.max(event.at)));
            if let ChatEventBody::StatusChanged { status } = &event.body {
                self.status = Some((chat.clone(), status.clone()));
            }
        }
    }

    /// The conversation went on as another: nothing is known of it until it is opened.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// The conversation to look at again: one the phone was told nothing runs.
    pub(super) fn waiting(&self) -> Option<&ChatRef> {
        self.status
            .as_ref()
            .filter(|(_, status)| {
                !status.is_live && status.cannot_send == Some(CannotSend::NotRunning)
            })
            .map(|(chat, _)| chat)
    }

    /// The batch that tells the phone it can now go on, or not, as `now` says; none when that
    /// is what it was told.
    pub(super) fn again(
        &mut self,
        chat: &ChatRef,
        now: Option<CannotResume>,
    ) -> Option<ChatEventBatch> {
        self.waiting()?;
        let (_, status) = self.status.as_mut()?;
        if status.cannot_resume == now {
            return None;
        }
        status.cannot_resume = now;
        Some(ChatEventBatch {
            chat: chat.clone(),
            epoch: self.epoch.clone(),
            events: vec![ChatEvent {
                seq: self.next.saturating_sub(1),
                at: self.last_at.unwrap_or_else(Timestamp::now),
                body: ChatEventBody::StatusChanged {
                    status: status.clone(),
                },
            }],
            next: self.next,
        })
    }
}

/// Counts whatever may change whether a conversation can go on: the engine switch (the
/// person's preference, the server's word) and the daemon's events about folders and accounts.
pub(crate) fn conditions(
    service: &ChatService,
    mut events: broadcast::Receiver<Event>,
    stop: CancellationToken,
) -> watch::Receiver<u64> {
    let (sender, receiver) = watch::channel(0_u64);
    let (mut preferences, mut server) = service.surroundings.switch.changes();
    tokio::spawn(async move {
        loop {
            let moved = tokio::select! {
                () = stop.cancelled() => return,
                changed = preferences.changed() => if changed.is_err() { return } else { true },
                changed = server.changed() => if changed.is_err() { return } else { true },
                event = events.recv() => match event {
                    Ok(event) => is_about_going_on(&event),
                    Err(broadcast::error::RecvError::Lagged(_)) => true,
                    Err(broadcast::error::RecvError::Closed) => return,
                },
            };
            if moved {
                sender.send_modify(|count| *count = count.wrapping_add(1));
            }
        }
    });
    receiver
}

fn is_about_going_on(event: &Event) -> bool {
    matches!(
        event,
        Event::FolderChanged(_)
            | Event::FolderRemoved(_)
            | Event::InstanceChanged(_)
            | Event::InstanceRemoved(_)
            | Event::InstanceStatus(_)
    )
}

#[cfg(test)]
#[path = "resumable_tests.rs"]
mod tests;
