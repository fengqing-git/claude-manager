//! Watching a conversation the daemon runs (`chat.watch`): one window place as one viewer. The
//! watch yields the conversation's snapshot (or the events it missed), then what it adds; it
//! watches again by itself after the daemon says the viewer fell behind or a batch skips events,
//! and follows the conversation on after a `/clear`. Commands go on a request connection
//! ([`crate::Client::call`] with `chat.command`), naming [`ChatWatch::viewer`].

use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use cm_proto::chat::{ChatAppRequest, ChatDesktop, ChatEventBatch, ChatOpened, ChatRef};
use cm_proto::method::ChatWatch as ChatWatchMethod;
use cm_proto::{ApiError, ChatWatchEvent, ErrorCode, WatchChat};
use futures::Stream;
use tokio::sync::mpsc;

use crate::options::ConnectOptions;
use crate::stream::SessionControl;
use crate::wire::{Incoming, open};

/// Watching again this many times in a row, with no events in between, gives up.
const MAX_REWATCHES: u32 = 5;
const ITEM_DEPTH: usize = 32;

/// What a [`ChatWatch`] yields, in the daemon's order.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatWatchItem {
    /// First; again after each time the watch caught up by itself, and after `Followed`. A
    /// snapshot replaces what the viewer shows; events continue it.
    Opened(ChatOpened),
    Events(ChatEventBatch),
    /// What only the desktop shows, whole.
    Desktop(Box<ChatDesktop>),
    AppRequest(ChatAppRequest),
    /// `/clear`: the conversation went on as `chat`, whose snapshot comes next.
    Followed {
        previous: ChatRef,
        chat: ChatRef,
    },
    /// The daemon's error, or the connection lost, or catching up failed. Last.
    Failed(ApiError),
}

/// One frame of the stream underneath, or its end.
enum Frame {
    Event(ChatWatchEvent),
    Failed(ApiError),
}

impl Incoming for Frame {
    type Message = ChatWatchEvent;

    fn output(_: Bytes) -> Self {
        Self::Failed(ApiError::internal("a chat watch carries no output"))
    }

    fn errors(bytes: Bytes) -> Self {
        Self::output(bytes)
    }

    fn message(event: ChatWatchEvent) -> Option<Self> {
        Some(Self::Event(event))
    }

    fn failed(error: ApiError) -> Self {
        Self::Failed(error)
    }

    fn is_last(&self) -> bool {
        matches!(
            self,
            Self::Failed(_) | Self::Event(ChatWatchEvent::Lagged { .. } | ChatWatchEvent::Error(_))
        )
    }
}

/// Where the viewer stands: what to watch again from.
struct Position {
    params: WatchChat,
    /// The `seq` the next event gets, once known.
    next: Option<u64>,
}

/// What to do with a batch.
enum Take {
    Forward,
    /// A late one of the conversation before a `/clear`.
    Skip,
    /// Events are missing, or the log started over: watch again.
    Rewatch,
}

impl Position {
    fn opened(&mut self, opened: &ChatOpened) {
        match opened {
            ChatOpened::Snapshot(snapshot) => {
                self.params.chat = snapshot.chat.clone();
                self.params.epoch = Some(snapshot.epoch.clone());
                self.next = Some(snapshot.next);
            }
            ChatOpened::Events { next, .. } => self.next = Some(*next),
            ChatOpened::Unknown => self.forget(),
        }
    }

    fn take(&mut self, batch: &ChatEventBatch) -> Take {
        if batch.chat != self.params.chat {
            return Take::Skip;
        }
        if self
            .params
            .epoch
            .as_deref()
            .is_some_and(|epoch| epoch != batch.epoch)
        {
            self.forget();
            return Take::Rewatch;
        }
        let first = batch.events.first().map_or(batch.next, |event| event.seq);
        if self.next.is_some_and(|next| first > next) {
            return Take::Rewatch;
        }
        self.params.epoch = Some(batch.epoch.clone());
        self.next = Some(self.next.map_or(batch.next, |next| next.max(batch.next)));
        Take::Forward
    }

    fn follow(&mut self, chat: ChatRef) -> ChatRef {
        self.forget();
        std::mem::replace(&mut self.params.chat, chat)
    }

    fn forget(&mut self) {
        self.params.epoch = None;
        self.next = None;
    }

    /// The request that picks up right after the last event the viewer has.
    fn again(&self) -> WatchChat {
        let after = match (&self.params.epoch, self.next) {
            (Some(_), Some(next)) => Some(next.saturating_sub(1)),
            _ => None,
        };
        WatchChat {
            after,
            epoch: after.and(self.params.epoch.clone()),
            ..self.params.clone()
        }
    }
}

/// A conversation watched by one viewer. Dropping it stops watching; the viewer leaves.
pub struct ChatWatch {
    viewer: String,
    items: mpsc::Receiver<ChatWatchItem>,
}

impl ChatWatch {
    /// The daemon's id for this viewer, the same each time this window place watches: what
    /// `chat.command`'s `viewer` names, and how a card's answer says it was this viewer's.
    pub fn viewer(&self) -> &str {
        &self.viewer
    }

    /// The next item; `None` after [`ChatWatchItem::Failed`]. Cancel-safe.
    pub async fn next_item(&mut self) -> Option<ChatWatchItem> {
        self.items.recv().await
    }
}

impl Stream for ChatWatch {
    type Item = ChatWatchItem;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<ChatWatchItem>> {
        self.items.poll_recv(cx)
    }
}

/// Watches a conversation. Refusals before the stream starts (`not_found`, `invalid_request`)
/// come back here; later failures as [`ChatWatchItem::Failed`].
pub async fn watch_chat(
    options: &ConnectOptions,
    params: WatchChat,
) -> Result<ChatWatch, ApiError> {
    let (watching, _, control, frames) =
        open::<ChatWatchMethod, Frame>(options, params.clone()).await?;
    let (items, receiver) = mpsc::channel(ITEM_DEPTH);
    let position = Position { params, next: None };
    tokio::spawn(follow(options.clone(), position, control, frames, items));
    Ok(ChatWatch {
        viewer: watching.viewer,
        items: receiver,
    })
}

/// What became of one frame.
enum Step {
    Yield(ChatWatchItem),
    Rewatch,
    Skip,
}

fn step(position: &mut Position, frame: Option<Frame>, rewatches: &mut u32) -> Step {
    let event = match frame {
        None => return Step::Yield(ChatWatchItem::Failed(ApiError::disconnected())),
        Some(Frame::Failed(error)) => return Step::Yield(ChatWatchItem::Failed(error)),
        Some(Frame::Event(event)) => event,
    };
    Step::Yield(match event {
        ChatWatchEvent::Opened(opened) => {
            position.opened(&opened);
            ChatWatchItem::Opened(opened)
        }
        ChatWatchEvent::Events(batch) => match position.take(&batch) {
            Take::Forward => {
                *rewatches = 0;
                ChatWatchItem::Events(batch)
            }
            Take::Skip => return Step::Skip,
            Take::Rewatch => return Step::Rewatch,
        },
        ChatWatchEvent::Desktop(desktop) => ChatWatchItem::Desktop(desktop),
        ChatWatchEvent::AppRequest(request) => ChatWatchItem::AppRequest(request),
        ChatWatchEvent::Followed { chat } => {
            let previous = position.follow(chat.clone());
            ChatWatchItem::Followed { previous, chat }
        }
        ChatWatchEvent::Lagged { .. } => return Step::Rewatch,
        ChatWatchEvent::Error(error) => ChatWatchItem::Failed(error),
    })
}

/// Hands the stream's frames on, watching again whenever the viewer would otherwise miss
/// events, until the stream fails or the caller lets go.
async fn follow(
    options: ConnectOptions,
    mut position: Position,
    mut control: SessionControl,
    mut frames: mpsc::Receiver<Frame>,
    items: mpsc::Sender<ChatWatchItem>,
) {
    let mut rewatches = 0;
    loop {
        let frame = tokio::select! {
            frame = frames.recv() => frame,
            () = items.closed() => {
                // Best effort: the daemon also lets the viewer go when the connection ends.
                let _ = control.close().await;
                return;
            }
        };
        let item = match step(&mut position, frame, &mut rewatches) {
            Step::Yield(item) => item,
            Step::Skip => continue,
            Step::Rewatch => {
                // Leave first, so that the daemon never holds this viewer twice.
                let _ = control.close().await;
                frames.close();
                match rewatch(&options, &position, &mut rewatches).await {
                    Ok((again, stream)) => {
                        (control, frames) = (again, stream);
                        continue;
                    }
                    Err(error) => ChatWatchItem::Failed(error),
                }
            }
        };
        let is_last = matches!(item, ChatWatchItem::Failed(_));
        if items.send(item).await.is_err() || is_last {
            return;
        }
    }
}

async fn rewatch(
    options: &ConnectOptions,
    position: &Position,
    rewatches: &mut u32,
) -> Result<(SessionControl, mpsc::Receiver<Frame>), ApiError> {
    *rewatches += 1;
    if *rewatches > MAX_REWATCHES {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "the conversation kept outrunning this viewer",
        ));
    }
    let (_, _, control, frames) = open::<ChatWatchMethod, Frame>(options, position.again()).await?;
    Ok((control, frames))
}

#[cfg(test)]
mod tests {
    use cm_proto::DesktopViewer;
    use cm_proto::ViewerPlace;
    use cm_proto::chat::{ChatEvent, ChatEventBody};

    use super::*;

    const SESSION: &str = "33333333-2222-4333-8444-555555555555";

    fn chat(session: &str) -> ChatRef {
        ChatRef {
            instance: "0194e3a0-0000-7000-8000-000000000001"
                .parse()
                .expect("an id"),
            session: session.to_owned(),
        }
    }

    fn position() -> Position {
        Position {
            params: WatchChat {
                chat: chat(SESSION),
                epoch: Some("e1".into()),
                after: None,
                viewer: DesktopViewer {
                    window: "main".into(),
                    place: ViewerPlace::Tab,
                },
            },
            next: Some(5),
        }
    }

    fn batch(epoch: &str, seqs: &[u64], next: u64) -> ChatEventBatch {
        ChatEventBatch {
            chat: chat(SESSION),
            epoch: epoch.into(),
            events: seqs
                .iter()
                .map(|seq| ChatEvent {
                    seq: *seq,
                    at: "2026-11-21T08:00:00Z".parse().expect("a time"),
                    body: ChatEventBody::Unknown,
                })
                .collect(),
            next,
        }
    }

    #[test]
    fn goes_on_from_the_last_event_it_has() {
        let mut position = position();
        assert!(matches!(
            position.take(&batch("e1", &[5, 6], 7)),
            Take::Forward
        ));
        let again = position.again();
        assert_eq!((again.epoch.as_deref(), again.after), (Some("e1"), Some(6)));
        // A repeat is harmless: the viewer drops what it has.
        assert!(matches!(
            position.take(&batch("e1", &[6], 7)),
            Take::Forward
        ));
        assert_eq!(position.next, Some(7));
    }

    #[test]
    fn watches_again_when_events_are_missing_or_the_log_started_over() {
        let mut gap = position();
        assert!(matches!(gap.take(&batch("e1", &[8], 9)), Take::Rewatch));
        assert_eq!(gap.again().after, Some(4));
        let mut too_large = position();
        assert!(matches!(
            too_large.take(&batch("e1", &[], 12)),
            Take::Rewatch
        ));
        let mut restarted = position();
        assert!(matches!(
            restarted.take(&batch("e2", &[1], 2)),
            Take::Rewatch
        ));
        let fresh = restarted.again();
        assert_eq!((fresh.epoch, fresh.after), (None, None));
    }

    #[test]
    fn follows_the_conversation_on_after_a_clear() {
        let mut position = position();
        let next = chat("44444444-2222-4333-8444-555555555555");
        let previous = position.follow(next.clone());
        assert_eq!(previous, chat(SESSION));
        assert!(matches!(position.take(&batch("e1", &[5], 6)), Take::Skip));
        let again = position.again();
        assert_eq!((again.chat, again.after), (next, None));
    }
}
