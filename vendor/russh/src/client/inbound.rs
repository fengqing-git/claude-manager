//! Claude Manager patch (CM-PATCH.md): data from the server never waits for the application.
//!
//! Upstream re-opens a channel's window as soon as data arrives and then waits for room in the
//! channel's queue, so one channel nobody reads stops the whole session: every other channel,
//! window adjustments and keepalives. Here a message that does not fit in the queue waits in a
//! per-channel backlog, and the window only re-opens as the application takes data, so the
//! server pauses that one channel instead.
//!
//! The backlog stays small whatever the server sends: data between two other messages is
//! joined into one segment (bounded by the window), and other messages are capped.

use std::collections::VecDeque;

use bytes::BytesMut;
use log::error;
use tokio::sync::mpsc::error::TrySendError;

use super::Session;
use crate::ChannelId;
use crate::channels::{ChannelMsg, ChannelRef};

/// Largest data message handed over from the backlog.
const CHUNK: usize = 64 * 1024;
/// Messages other than data a channel may queue. A well-behaved server sends a handful per
/// channel (replies, EOF, exit status, close); more is treated as an attack.
const MAX_OTHERS: usize = 64;
/// Extended data streams per segment; SSH defines only stderr.
const MAX_EXTENDED_KINDS: usize = 4;

#[derive(Debug, Default)]
pub(crate) struct Inbound {
    backlog: VecDeque<Queued>,
    /// A message the queue had no room for, handed over first.
    retry: Option<ChannelMsg>,
    others: usize,
    /// Received and not yet taken by the application.
    unconsumed: u32,
    /// The server closed the channel; anything it sends later is dropped, and the channel is
    /// forgotten once the backlog is delivered.
    is_closed: bool,
}

#[derive(Debug)]
enum Queued {
    Output(Output),
    Other(ChannelMsg),
}

/// Data and extended data that arrived between two other messages. They are separate
/// streams, so within a segment the data is handed over before the extended data.
#[derive(Debug, Default)]
struct Output {
    data: BytesMut,
    extended: Vec<(u32, BytesMut)>,
}

impl Inbound {
    fn is_idle(&self) -> bool {
        self.retry.is_none() && self.backlog.is_empty()
    }

    /// Hands `msg` to the application, or queues it behind what already waits. Returns
    /// `Ok(false)` if the application is gone and the message was dropped.
    fn deliver(&mut self, channel: &ChannelRef, msg: ChannelMsg) -> Result<bool, crate::Error> {
        if !self.is_idle() {
            self.push(msg)?;
            return Ok(true);
        }
        match channel.try_send(msg) {
            Ok(()) => Ok(true),
            Err(TrySendError::Full(msg)) => {
                self.push(msg)?;
                Ok(true)
            }
            Err(TrySendError::Closed(_)) => Ok(false),
        }
    }

    /// Moves queued messages into the channel while it has room. Once the application is
    /// gone, everything it had not taken is discarded, so the window can open again.
    fn flush(&mut self, channel: &ChannelRef) {
        if channel.is_closed() {
            self.discard();
            return;
        }
        while let Some(msg) = self.next() {
            match channel.try_send(msg) {
                Ok(()) => {}
                Err(TrySendError::Full(msg)) => {
                    self.retry = Some(msg);
                    return;
                }
                Err(TrySendError::Closed(_)) => {
                    self.discard();
                    return;
                }
            }
        }
    }

    fn discard(&mut self) {
        self.backlog.clear();
        self.retry = None;
        self.others = 0;
        self.unconsumed = 0;
    }

    fn push(&mut self, msg: ChannelMsg) -> Result<(), crate::Error> {
        match msg {
            ChannelMsg::Data { data } => {
                if !data.is_empty() {
                    self.output().data.extend_from_slice(&data);
                }
            }
            ChannelMsg::ExtendedData { data, ext } => {
                if data.is_empty() {
                    return Ok(());
                }
                let output = self.output();
                let kinds = output.extended.len();
                match output.extended.iter_mut().find(|(kind, _)| *kind == ext) {
                    Some((_, joined)) => joined.extend_from_slice(&data),
                    None if kinds < MAX_EXTENDED_KINDS => {
                        output.extended.push((ext, BytesMut::from(&data[..])));
                    }
                    None => {
                        error!("the peer used too many extended data streams on one channel");
                        return Err(crate::Error::Inconsistent);
                    }
                }
            }
            other => {
                if self.others >= MAX_OTHERS {
                    error!("the peer queued too many messages on a channel nobody reads");
                    return Err(crate::Error::Inconsistent);
                }
                self.others += 1;
                self.backlog.push_back(Queued::Other(other));
            }
        }
        Ok(())
    }

    fn output(&mut self) -> &mut Output {
        if !matches!(self.backlog.back(), Some(Queued::Output(_))) {
            self.backlog.push_back(Queued::Output(Output::default()));
        }
        match self.backlog.back_mut() {
            Some(Queued::Output(output)) => output,
            _ => unreachable!("an output segment was just pushed"),
        }
    }

    /// The next message to hand over, in order.
    fn next(&mut self) -> Option<ChannelMsg> {
        if let Some(msg) = self.retry.take() {
            return Some(msg);
        }
        loop {
            match self.backlog.front_mut()? {
                Queued::Other(_) => {
                    if let Some(Queued::Other(msg)) = self.backlog.pop_front() {
                        self.others -= 1;
                        return Some(msg);
                    }
                }
                Queued::Output(output) => {
                    if !output.data.is_empty() {
                        let count = output.data.len().min(CHUNK);
                        let data = output.data.split_to(count).freeze();
                        return Some(ChannelMsg::Data { data });
                    }
                    if let Some((ext, joined)) = output.extended.first_mut() {
                        let ext = *ext;
                        let count = joined.len().min(CHUNK);
                        let data = joined.split_to(count).freeze();
                        if joined.is_empty() {
                            output.extended.remove(0);
                        }
                        return Some(ChannelMsg::ExtendedData { data, ext });
                    }
                    self.backlog.pop_front();
                }
            }
        }
    }
}

impl Session {
    /// Data or extended data the server sent on `id`, `len` bytes of it.
    pub(crate) fn receive_data(
        &mut self,
        id: ChannelId,
        msg: ChannelMsg,
        len: usize,
    ) -> Result<(), crate::Error> {
        if let Some(enc) = self.common.encrypted.as_mut() {
            enc.take_window(id, len)?;
        }
        let len = u32::try_from(len).map_err(|_| crate::Error::Inconsistent)?;
        let delivered = match self.channels.get(&id) {
            Some(channel) => {
                let inbound = self.inbound.entry(id).or_default();
                if inbound.is_closed {
                    return Ok(());
                }
                inbound.unconsumed = inbound.unconsumed.saturating_add(len);
                inbound.deliver(channel, msg)?
            }
            None => false,
        };
        if !delivered {
            // Nobody reads this channel: discard, as upstream does, and keep it flowing.
            self.taken(id, len)?;
        }
        Ok(())
    }

    /// Any other message for the application on `id`, in order with its data.
    pub(crate) fn deliver(&mut self, id: ChannelId, msg: ChannelMsg) -> Result<(), crate::Error> {
        if let Some(channel) = self.channels.get(&id) {
            let inbound = self.inbound.entry(id).or_default();
            if !inbound.is_closed {
                inbound.deliver(channel, msg)?;
            }
        }
        Ok(())
    }

    /// The application took `bytes` of data from `id` (0 for any other message, or when it
    /// stopped reading): deliver what waits and re-open the window for what it read. Returns
    /// whether the window was re-opened.
    pub(crate) fn taken(&mut self, id: ChannelId, bytes: u32) -> Result<bool, crate::Error> {
        let mut unconsumed = 0;
        if let Some(inbound) = self.inbound.get_mut(&id) {
            inbound.unconsumed = inbound.unconsumed.saturating_sub(bytes);
            if let Some(channel) = self.channels.get(&id) {
                inbound.flush(channel);
            }
            unconsumed = inbound.unconsumed;
            if inbound.is_closed && inbound.is_idle() {
                self.inbound.remove(&id);
                self.channels.remove(&id);
            }
        }
        let target = self.common.config.window_size;
        match self.common.encrypted.as_mut() {
            Some(enc) => enc.reopen_window(id, unconsumed, target),
            None => Ok(false),
        }
    }

    /// The server closed `id`: the close follows anything still queued, then the channel is
    /// forgotten.
    pub(crate) fn close_inbound(&mut self, id: ChannelId) -> Result<(), crate::Error> {
        self.deliver(id, ChannelMsg::Close)?;
        match self.inbound.get_mut(&id) {
            Some(inbound) if !inbound.is_idle() => inbound.is_closed = true,
            _ => {
                self.inbound.remove(&id);
                self.channels.remove(&id);
            }
        }
        Ok(())
    }

    /// The session is over: what the application has not taken yet still reaches it, as it
    /// would have upstream, where nothing more was read until it had.
    pub(crate) fn hand_over_backlogs(&mut self) {
        for (id, mut inbound) in self.inbound.drain() {
            let Some(channel) = self.channels.remove(&id) else {
                continue;
            };
            let mut messages = Vec::new();
            while let Some(msg) = inbound.next() {
                messages.push(msg);
            }
            if messages.is_empty() {
                continue;
            }
            russh_util::runtime::spawn(async move {
                for msg in messages {
                    if channel.send(msg).await.is_err() {
                        return;
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;

    fn data(bytes: &'static [u8]) -> ChannelMsg {
        ChannelMsg::Data {
            data: Bytes::from_static(bytes),
        }
    }

    fn stderr(bytes: &'static [u8]) -> ChannelMsg {
        ChannelMsg::ExtendedData {
            data: Bytes::from_static(bytes),
            ext: 1,
        }
    }

    fn taken_all(
        inbound: &mut Inbound,
        channel: &ChannelRef,
        receiver: &mut tokio::sync::mpsc::Receiver<ChannelMsg>,
    ) -> Vec<ChannelMsg> {
        let mut seen = Vec::new();
        while let Ok(msg) = receiver.try_recv() {
            seen.push(msg);
            inbound.flush(channel);
        }
        seen
    }

    #[tokio::test]
    async fn keeps_order_around_other_messages_while_the_queue_is_full() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let channel = ChannelRef::new(sender);
        let mut inbound = Inbound::default();
        for msg in [data(b"a"), data(b"b"), stderr(b"!"), data(b"c")] {
            assert!(inbound.deliver(&channel, msg).unwrap());
        }
        assert!(inbound.deliver(&channel, ChannelMsg::Eof).unwrap());
        assert!(inbound.deliver(&channel, data(b"late")).unwrap());
        let seen = taken_all(&mut inbound, &channel, &mut receiver);
        assert!(matches!(&seen[0], ChannelMsg::Data { data } if &data[..] == b"a"));
        assert!(matches!(&seen[1], ChannelMsg::Data { data } if &data[..] == b"bc"));
        assert!(matches!(&seen[2], ChannelMsg::ExtendedData { data, ext: 1 } if &data[..] == b"!"));
        assert!(matches!(seen[3], ChannelMsg::Eof));
        assert!(matches!(&seen[4], ChannelMsg::Data { data } if &data[..] == b"late"));
        assert!(inbound.is_idle());
    }

    #[tokio::test]
    async fn interleaved_tiny_packets_stay_one_segment() {
        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        let channel = ChannelRef::new(sender);
        let mut inbound = Inbound::default();
        for _ in 0..100_000 {
            inbound.deliver(&channel, data(b"x")).unwrap();
            inbound.deliver(&channel, stderr(b"y")).unwrap();
            inbound.deliver(&channel, data(b"")).unwrap();
        }
        assert_eq!(inbound.backlog.len(), 1);
    }

    #[tokio::test]
    async fn too_many_other_messages_end_the_session() {
        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        let channel = ChannelRef::new(sender);
        let mut inbound = Inbound::default();
        inbound.deliver(&channel, data(b"fills the queue")).unwrap();
        for _ in 0..MAX_OTHERS {
            inbound.deliver(&channel, ChannelMsg::Success).unwrap();
        }
        assert!(inbound.deliver(&channel, ChannelMsg::Success).is_err());
    }

    #[tokio::test]
    async fn forgets_the_backlog_once_the_application_is_gone() {
        let (sender, receiver) = tokio::sync::mpsc::channel(1);
        let channel = ChannelRef::new(sender);
        let mut inbound = Inbound::default();
        inbound.unconsumed = 2;
        assert!(inbound.deliver(&channel, data(b"a")).unwrap());
        assert!(inbound.deliver(&channel, data(b"b")).unwrap());
        drop(receiver);
        inbound.flush(&channel);
        assert!(inbound.is_idle());
        assert_eq!(inbound.unconsumed, 0);
        assert!(!inbound.deliver(&channel, data(b"c")).unwrap());
    }

    #[tokio::test]
    async fn splits_large_segments_into_chunks() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let channel = ChannelRef::new(sender);
        let mut inbound = Inbound::default();
        inbound.deliver(&channel, data(b"first")).unwrap();
        let big = Bytes::from(vec![7; CHUNK * 2 + 1]);
        inbound
            .deliver(&channel, ChannelMsg::Data { data: big })
            .unwrap();
        let sizes: Vec<usize> = taken_all(&mut inbound, &channel, &mut receiver)
            .iter()
            .map(|msg| match msg {
                ChannelMsg::Data { data } => data.len(),
                _ => 0,
            })
            .collect();
        assert_eq!(sizes, [5, CHUNK, CHUNK, 1]);
    }
}
