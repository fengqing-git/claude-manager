//! Writes a viewer's stream: `replay`, what the role kept, `live`, then its queue until the
//! last message or the client goes.

use std::sync::Arc;

use bytes::Bytes;
use cm_proto::{ChatHostDetachReason, ChatHostReplay, Frame, FrameError, StreamEvent};
use futures::SinkExt;
use tokio::sync::mpsc;

use super::outbox::{Item, Queued};
use super::roles::BridgeFile;
use super::terminal_log::{Replay, ReplayItem};
use super::watch::{Replaying, Sink};
use crate::streams::send;

/// About this much of the bridge's log is read at a time.
const PAGE_BYTES: usize = 256 * 1024;

pub(crate) async fn write(
    sink: &mut Sink,
    replay: Option<Replaying>,
    mut items: mpsc::UnboundedReceiver<Item>,
    queued: Arc<Queued>,
) {
    let replayed = match replay {
        None => Ok(()),
        Some(Replaying::Terminal(replay)) => replay_terminal(sink, replay).await,
        Some(Replaying::Bridge {
            file,
            after,
            first,
            until,
        }) => replay_bridge(sink, file, after, first, until).await,
    };
    if replayed.is_ok() {
        while let Some(item) = items.recv().await {
            let is_last = item.is_last();
            if deliver(sink, item, &queued).await.is_err() || is_last {
                break;
            }
        }
    }
    queued.close();
}

async fn deliver(sink: &mut Sink, item: Item, queued: &Queued) -> Result<(), FrameError> {
    match item {
        Item::Data(bytes) => {
            let length = bytes.len();
            let sent = sink.send(Frame::Data(bytes)).await;
            queued.sent(length);
            sent
        }
        Item::Stderr(bytes) => {
            let length = bytes.len();
            let sent = sink.send(Frame::Stderr(bytes)).await;
            queued.sent(length);
            sent
        }
        Item::Resize(size) => send(sink, &StreamEvent::Resize(size)).await,
        Item::Event(event) => send(sink, &event).await,
        Item::Exit(status) => send(sink, &StreamEvent::Exit(status)).await,
        Item::Error(error) => send(sink, &StreamEvent::Error(error)).await,
        Item::Detached(reason) => send(sink, &StreamEvent::Detached { reason }).await,
    }
}

async fn replay_terminal(sink: &mut Sink, replay: Replay) -> Result<(), FrameError> {
    let Replay {
        from,
        next,
        snapshot,
        items,
    } = replay;
    let header = ChatHostReplay {
        from,
        next,
        snapshot: u32::try_from(snapshot).unwrap_or(u32::MAX),
    };
    send(sink, &StreamEvent::Replay(header)).await?;
    for item in items {
        match item {
            ReplayItem::Resize(size) => send(sink, &StreamEvent::Resize(size.into())).await?,
            ReplayItem::Output(bytes) => sink.send(Frame::Data(Bytes::from(bytes))).await?,
        }
    }
    send(sink, &StreamEvent::Live { next }).await
}

/// Where a bridge replay starts: right after `after` while that is kept, otherwise afresh.
pub(crate) fn bridge_from(after: Option<u64>, first: u64, until: u64) -> u64 {
    match after {
        Some(after) if after.saturating_add(1) >= first && after < until => after + 1,
        _ => first,
    }
}

async fn replay_bridge(
    sink: &mut Sink,
    file: BridgeFile,
    after: Option<u64>,
    first: u64,
    until: u64,
) -> Result<(), FrameError> {
    let from = bridge_from(after, first, until);
    let header = ChatHostReplay {
        from,
        next: until,
        snapshot: 0,
    };
    send(sink, &StreamEvent::Replay(header)).await?;
    let mut at = from;
    while at < until {
        let file = file.clone();
        let page = tokio::task::spawn_blocking(move || {
            let log = file.lock();
            log.as_ref().map(|log| log.read(at - 1, PAGE_BYTES))
        })
        .await;
        let lines = match page {
            Ok(Some(Ok(page))) if page.lines.from == at && page.lines.count > 0 => page.lines,
            Ok(None) => break,
            outcome => {
                // Lines went missing while they were read, or could not be read at all.
                if let Ok(Some(Err(error))) = &outcome {
                    tracing::warn!(error = %crate::errors::Chain(error), "could not replay a bridge log");
                }
                let reason = ChatHostDetachReason::Lagged;
                send(sink, &StreamEvent::Detached { reason }).await?;
                return Err(FrameError::Io(std::io::Error::other(
                    "the replay broke off",
                )));
            }
        };
        let wanted = (until - at).min(lines.count);
        let bytes = first_lines(&lines.bytes, wanted);
        at += wanted;
        sink.send(Frame::Data(Bytes::copy_from_slice(bytes)))
            .await?;
    }
    send(sink, &StreamEvent::Live { next: until }).await
}

/// The first `count` lines of `bytes`, which are lines each ending with a newline.
fn first_lines(bytes: &[u8], count: u64) -> &[u8] {
    let end = bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .nth(
            usize::try_from(count)
                .unwrap_or(usize::MAX)
                .saturating_sub(1),
        )
        .map_or(bytes.len(), |(index, _)| index + 1);
    if count == 0 { &[] } else { &bytes[..end] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bridge_replay_goes_on_after_what_the_client_has() {
        assert_eq!(bridge_from(None, 1, 10), 1);
        assert_eq!(bridge_from(Some(0), 1, 10), 1);
        assert_eq!(bridge_from(Some(4), 1, 10), 5);
        assert_eq!(bridge_from(Some(9), 1, 10), 10, "it has everything");
        assert_eq!(bridge_from(Some(2), 5, 10), 5, "older than kept");
        assert_eq!(bridge_from(Some(10), 1, 10), 1, "more than there is");
    }

    #[test]
    fn whole_lines_are_cut_off() {
        let bytes = b"a\nbb\nccc\n";
        assert_eq!(first_lines(bytes, 0), b"");
        assert_eq!(first_lines(bytes, 1), b"a\n");
        assert_eq!(first_lines(bytes, 2), b"a\nbb\n");
        assert_eq!(first_lines(bytes, 3), bytes);
        assert_eq!(first_lines(bytes, 9), bytes);
    }
}
