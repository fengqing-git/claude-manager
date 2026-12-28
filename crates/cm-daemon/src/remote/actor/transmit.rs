//! Handing frames to the socket task at the relay's pace: the computer's own handshake
//! answers and status first, then every phone's sessions in turn.

use std::time::Duration;

use cm_remote::{DeviceId, SessionId};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use super::Actor;
use crate::remote::peer::Failed;
use crate::remote::relay::Outgoing;
use crate::remote::relay::frame;
use crate::remote::secrets::PhoneId;

/// The frames whose fate the relay may report, by their sequence.
const SENT_LOG: usize = 4096;
/// How soon to try again when the socket task's queue is full.
const QUEUE_RETRY: Duration = Duration::from_millis(20);

pub(crate) enum Queued {
    Data {
        device: DeviceId,
        payload: Vec<u8>,
        session: Option<(PhoneId, SessionId)>,
    },
    /// A frame for the relay itself, such as this computer's status.
    Relay(Vec<u8>),
}

impl Queued {
    fn len(&self) -> usize {
        match self {
            Self::Data { payload, .. } => frame::DATA_HEADER + payload.len(),
            Self::Relay(frame) => frame.len(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::remote) struct Sent {
    pub(in crate::remote) sequence: u32,
    pub(in crate::remote) phone: PhoneId,
    pub(in crate::remote) session: SessionId,
}

/// Whether pacing applies: a last word before the socket closes goes regardless.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pace {
    Relay,
    Unpaced,
}

impl Actor {
    pub(super) fn queue_to(&mut self, device: DeviceId, payload: Vec<u8>) {
        self.control.push_back(Queued::Data {
            device,
            payload,
            session: None,
        });
    }

    pub(super) fn transmit(&mut self) {
        self.transmit_with(Pace::Relay);
    }

    pub(super) fn transmit_with(&mut self, pace: Pace) {
        if self
            .socket
            .as_ref()
            .is_none_or(|socket| socket.hello.is_none())
        {
            return;
        }
        let now = Instant::now();
        loop {
            if self.stash.is_none() {
                self.stash = self.next_queued();
            }
            let Some(queued) = self.stash.take() else {
                break;
            };
            if pace == Pace::Relay && !self.budget.take(queued.len(), now) {
                self.transmit_at = Some(self.budget.ready_at(queued.len(), now));
                self.stash = Some(queued);
                break;
            }
            if let Err(queued) = self.hand_over(queued) {
                self.transmit_at = Some(now + QUEUE_RETRY);
                self.stash = Some(queued);
                break;
            }
        }
        self.end_parted();
    }

    /// Gives one frame to the socket task, or gives it back when its queue is full.
    fn hand_over(&mut self, queued: Queued) -> Result<(), Queued> {
        let Some(socket) = &mut self.socket else {
            return Ok(());
        };
        let (frame, sent) = match &queued {
            Queued::Data {
                device,
                payload,
                session,
            } => {
                // Sequence 0 is the relay's answer about this computer's status.
                let sequence = socket.sequence.wrapping_add(1).max(1);
                let sent = session.map(|(phone, session)| Sent {
                    sequence,
                    phone,
                    session,
                });
                (
                    frame::data(*device, sequence, payload),
                    Some((sequence, sent)),
                )
            }
            Queued::Relay(frame) => (frame.clone(), None),
        };
        match socket.outgoing.try_send(Outgoing::Frame(frame)) {
            Ok(()) => {
                if let Some((sequence, sent)) = sent {
                    socket.sequence = sequence;
                    if let Some(sent) = sent {
                        if socket.sent.len() >= SENT_LOG {
                            socket.sent.pop_front();
                        }
                        socket.sent.push_back(sent);
                    }
                }
                Ok(())
            }
            Err(mpsc::error::TrySendError::Full(_)) => Err(queued),
            // The socket task is gone; its end comes as an event.
            Err(mpsc::error::TrySendError::Closed(_)) => Ok(()),
        }
    }

    fn next_queued(&mut self) -> Option<Queued> {
        if let Some(queued) = self.control.pop_front() {
            return Some(queued);
        }
        let mut phones: Vec<PhoneId> = self.peers.keys().copied().collect();
        phones.sort_unstable();
        for offset in 0..phones.len() {
            let phone = phones[(self.cursor + offset) % phones.len()];
            let Some(peer) = self.peers.get_mut(&phone) else {
                continue;
            };
            match peer.poll_transmit() {
                Ok(Some((session, payload))) => {
                    self.cursor = (self.cursor + offset + 1) % phones.len();
                    return Some(Queued::Data {
                        device: peer.device,
                        payload,
                        session: Some((phone, session)),
                    });
                }
                Ok(None) | Err(Failed::Pending) => {}
                Err(Failed::Current(why)) => {
                    tracing::info!(why, "a phone's session failed while sending");
                    peer.end_current();
                }
            }
        }
        None
    }

    /// Ends the sessions whose last word went out.
    fn end_parted(&mut self) {
        for peer in self.peers.values_mut() {
            if peer
                .current
                .as_ref()
                .is_some_and(crate::remote::peer::Live::has_parted)
            {
                peer.end_current();
            }
        }
    }

    /// Asks the socket task to say when everything queued so far is written.
    pub(super) fn request_flush(&mut self) -> Option<u64> {
        let socket = self.socket.as_ref()?;
        self.flush_token += 1;
        socket
            .outgoing
            .try_send(Outgoing::Flush(self.flush_token))
            .ok()
            .map(|()| self.flush_token)
    }

    /// Answers `waiter` once what is queued now is written, or after `limit`.
    pub(super) fn flush_then(&mut self, limit: Duration, waiter: oneshot::Sender<()>) {
        match self.request_flush() {
            Some(token) => self
                .flush_waiters
                .push((token, Instant::now() + limit, waiter)),
            None => {
                let _ = waiter.send(());
            }
        }
    }

    pub(super) fn on_flushed(&mut self, token: u64) {
        let (done, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.flush_waiters)
            .into_iter()
            .partition(|(waiting, _, _)| *waiting <= token);
        self.flush_waiters = waiting;
        for (_, _, waiter) in done {
            let _ = waiter.send(());
        }
        if let Some(sleeping) = &mut self.sleeping
            && sleeping.flush.is_some_and(|waiting| waiting <= token)
        {
            sleeping.flush = None;
            self.settle_sleep();
        }
    }

    pub(super) fn tick_flushes(&mut self, now: Instant) {
        let (done, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.flush_waiters)
            .into_iter()
            .partition(|(_, deadline, _)| *deadline <= now);
        self.flush_waiters = waiting;
        for (_, _, waiter) in done {
            let _ = waiter.send(());
        }
    }

    /// Queues the events the sessions' handlers have ready.
    pub(super) fn collect_events(&mut self) {
        for peer in self.peers.values_mut() {
            if let Some(current) = &mut peer.current
                && let Some(why) = current.collect_events()
            {
                tracing::info!(why, "a phone's session failed while queuing events");
                peer.end_current();
            }
        }
    }
}
