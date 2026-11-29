//! A conversation between a phone and its computer inside one encrypted [`Session`].
//!
//! The phone's first message lists the protocol versions it speaks and the computer answers with
//! the one they will use. Until that hello has opened, the computer accepts nothing: the phone's
//! session request can be replayed, a frame cannot. Application messages go out in the order
//! they were queued; pings and pongs may pass a long one, so keep-alive works during it. No
//! payload is longer than the channel's [`PayloadLimit`].

mod fragment;
mod limit;
mod message;

use crate::error::{Error, FormatError};
use crate::session::Session;
use crate::version::ProtocolVersions;
use crate::wire::{SessionId, WireMessage};

use fragment::{Outbox, Reassembler};
use message::{Control, Decoded};

pub use fragment::MAX_MESSAGE_LEN;
pub use limit::PayloadLimit;
pub use message::MAX_PHONE_MESSAGE_LEN;
pub use message::{
    Body, ErrorCode, Event, MAX_ERROR_MESSAGE_LEN, MAX_METHOD_LEN, MAX_PING_LEN, Message,
    RemoteError, Request, RequestId, Response, SubscriptionId,
};

/// Pings beyond this many unsent control messages go unanswered.
const MAX_QUEUED_CONTROL: usize = 8;

/// Every error leaves the channel closed; start a new session.
#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    #[error("an encrypted frame was rejected")]
    Crypto(#[from] Error),
    #[error("a message was malformed")]
    Format(#[from] FormatError),
    #[error("the protocol was broken: {0}")]
    Protocol(&'static str),
    #[error("the computer speaks none of this phone's protocol versions")]
    NoCommonVersion { theirs: ProtocolVersions },
    #[error("the channel is closed")]
    Closed,
}

#[derive(Debug)]
pub enum Received {
    /// The versions are agreed. On the computer this is the first sign that the phone is really
    /// there, so only now may this session replace an older one with the same phone.
    Established {
        version: u16,
    },
    /// The phone speaks none of the computer's versions. Send what
    /// [`Channel::poll_transmit`] still returns, then end the session.
    VersionMismatch {
        theirs: ProtocolVersions,
    },
    Message(Message),
    Pong(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Phone,
    Computer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    AwaitingHello,
    AwaitingAgreement,
    Established(u16),
    /// Sending the computer's last word on a version mismatch.
    Closing,
    Closed,
    Failed,
}

pub struct Channel {
    role: Role,
    session: Session,
    id: SessionId,
    versions: ProtocolVersions,
    state: State,
    limit: PayloadLimit,
    outbox: Outbox,
    inbox: Reassembler,
}

impl Channel {
    /// The phone's end. Its hello is the first frame [`Channel::poll_transmit`] returns.
    pub fn phone(
        session: Session,
        id: SessionId,
        versions: ProtocolVersions,
    ) -> Result<Self, ChannelError> {
        let mut channel = Self::new(Role::Phone, session, id, versions, State::AwaitingAgreement);
        channel.queue_control(&Control::Hello(channel.versions.clone()))?;
        Ok(channel)
    }

    /// The computer's end, which waits for the phone's hello. It takes no message longer than
    /// [`MAX_PHONE_MESSAGE_LEN`], the longest a phone has a reason to send.
    pub fn computer(session: Session, id: SessionId, versions: ProtocolVersions) -> Self {
        let mut channel = Self::new(Role::Computer, session, id, versions, State::AwaitingHello);
        channel.inbox.set_limit(MAX_PHONE_MESSAGE_LEN);
        channel
    }

    fn new(
        role: Role,
        session: Session,
        id: SessionId,
        versions: ProtocolVersions,
        state: State,
    ) -> Self {
        Self {
            role,
            session,
            id,
            versions,
            state,
            limit: PayloadLimit::DEFAULT,
            outbox: Outbox::default(),
            inbox: Reassembler::default(),
        }
    }

    pub fn session_id(&self) -> SessionId {
        self.id
    }

    /// The agreed protocol version, once there is one.
    pub fn version(&self) -> Option<u16> {
        match self.state {
            State::Established(version) => Some(version),
            _ => None,
        }
    }

    pub fn is_established(&self) -> bool {
        self.version().is_some()
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.state, State::Closed | State::Failed)
    }

    /// Starts at [`PayloadLimit::DEFAULT`]; set it from the relay's hello. A change applies from
    /// the next payload on, even in the middle of a long message.
    pub fn set_payload_limit(&mut self, limit: PayloadLimit) {
        self.limit = limit;
    }

    pub fn payload_limit(&self) -> PayloadLimit {
        self.limit
    }

    /// The longest message this end takes from the other, header included, at most
    /// [`MAX_MESSAGE_LEN`]: the phone's end starts there, the computer's at
    /// [`MAX_PHONE_MESSAGE_LEN`]. A longer one ends the channel. It applies to messages that
    /// start from now on.
    pub fn set_message_limit(&mut self, max_message_len: usize) {
        self.inbox.set_limit(max_message_len);
    }

    /// Bytes of application messages still waiting to go out.
    pub fn queued_bytes(&self) -> usize {
        self.outbox.queued_bytes()
    }

    /// Queues a message. It waits for the version agreement if that has not finished.
    pub fn send(&mut self, message: &Message) -> Result<(), ChannelError> {
        self.check_open()?;
        if !may_send(self.role, message) {
            return Err(ChannelError::Protocol(
                "only the computer offers push keys and only the phone accepts them",
            ));
        }
        self.outbox.push(message.encode()?);
        Ok(())
    }

    /// Asks the peer to echo `payload`, at most [`MAX_PING_LEN`] bytes.
    pub fn ping(&mut self, payload: &[u8]) -> Result<(), ChannelError> {
        self.check_open()?;
        if !self.is_established() {
            return Err(ChannelError::Protocol(
                "a ping must wait for the version agreement",
            ));
        }
        self.queue_control(&Control::Ping(payload.to_vec()))
    }

    /// The next payload to hand the relay, if any, at most [`Channel::payload_limit`] long.
    pub fn poll_transmit(&mut self) -> Result<Option<Vec<u8>>, ChannelError> {
        let may_send_messages = match self.state {
            State::Failed => return Err(ChannelError::Closed),
            State::Closed => return Ok(None),
            State::Established(_) => true,
            State::AwaitingHello | State::AwaitingAgreement | State::Closing => false,
        };
        let Some(plaintext) = self
            .outbox
            .next_frame(may_send_messages, self.limit.frame_len())
        else {
            if self.state == State::Closing {
                self.state = State::Closed;
            }
            return Ok(None);
        };
        match self.session.seal(&plaintext) {
            Ok(frame) => Ok(Some(
                WireMessage::SessionFrame {
                    session: self.id,
                    frame: &frame,
                }
                .encode(),
            )),
            Err(error) => {
                self.state = State::Failed;
                Err(error.into())
            }
        }
    }

    /// Takes the frame of a [`WireMessage::SessionFrame`] whose session is this channel's.
    pub fn receive(&mut self, frame: &[u8]) -> Result<Option<Received>, ChannelError> {
        self.check_open()?;
        let received = self.receive_frame(frame);
        if received.is_err() {
            self.state = State::Failed;
        }
        received
    }

    fn receive_frame(&mut self, frame: &[u8]) -> Result<Option<Received>, ChannelError> {
        let plaintext = self.session.open(frame)?;
        // Nothing gets memory reserved for it before the versions are agreed.
        if !self.is_established() && !fragment::is_whole(&plaintext) {
            return Err(ChannelError::Protocol(
                "the version agreement must come in one frame",
            ));
        }
        let Some(message) = self.inbox.push(&plaintext)? else {
            return Ok(None);
        };
        let decoded = message::decode(&message)?;
        match self.state {
            State::AwaitingHello => self.on_hello(decoded).map(Some),
            State::AwaitingAgreement => self.on_agreement(decoded).map(Some),
            State::Established(_) => self.on_established(decoded),
            State::Closing | State::Closed | State::Failed => Err(ChannelError::Closed),
        }
    }

    fn on_hello(&mut self, decoded: Decoded) -> Result<Received, ChannelError> {
        let Decoded::Control(Control::Hello(theirs)) = decoded else {
            return Err(ChannelError::Protocol(
                "the phone's first message must be its hello",
            ));
        };
        let chosen = self.versions.highest_common(&theirs);
        self.queue_control(&Control::Agreement {
            supported: self.versions.clone(),
            chosen,
        })?;
        Ok(match chosen {
            Some(version) => {
                self.state = State::Established(version);
                Received::Established { version }
            }
            None => {
                self.state = State::Closing;
                Received::VersionMismatch { theirs }
            }
        })
    }

    fn on_agreement(&mut self, decoded: Decoded) -> Result<Received, ChannelError> {
        let Decoded::Control(Control::Agreement { supported, chosen }) = decoded else {
            return Err(ChannelError::Protocol(
                "the computer's first message must be its agreement",
            ));
        };
        match chosen {
            Some(version) if self.versions.contains(version) && supported.contains(version) => {
                self.state = State::Established(version);
                Ok(Received::Established { version })
            }
            Some(_) => Err(ChannelError::Protocol(
                "the computer chose a version the phone did not offer",
            )),
            None => Err(ChannelError::NoCommonVersion { theirs: supported }),
        }
    }

    fn on_established(&mut self, decoded: Decoded) -> Result<Option<Received>, ChannelError> {
        match decoded {
            Decoded::Control(Control::Ping(payload)) => {
                if self.outbox.control_len() < MAX_QUEUED_CONTROL {
                    self.queue_control(&Control::Pong(payload))?;
                }
                Ok(None)
            }
            Decoded::Control(Control::Pong(payload)) => Ok(Some(Received::Pong(payload))),
            Decoded::Control(Control::Hello(_) | Control::Agreement { .. }) => {
                Err(ChannelError::Protocol("the versions were already agreed"))
            }
            Decoded::Message(message) => {
                if !may_send(self.peer(), &message) {
                    return Err(ChannelError::Protocol(
                        "only the computer offers push keys and only the phone accepts them",
                    ));
                }
                Ok(Some(Received::Message(message)))
            }
            Decoded::Skipped => Ok(None),
        }
    }

    fn peer(&self) -> Role {
        match self.role {
            Role::Phone => Role::Computer,
            Role::Computer => Role::Phone,
        }
    }

    fn queue_control(&mut self, control: &Control) -> Result<(), ChannelError> {
        self.outbox.push_control(control.encode()?);
        Ok(())
    }

    fn check_open(&self) -> Result<(), ChannelError> {
        match self.state {
            State::Closing | State::Closed | State::Failed => Err(ChannelError::Closed),
            State::AwaitingHello | State::AwaitingAgreement | State::Established(_) => Ok(()),
        }
    }
}

fn may_send(sender: Role, message: &Message) -> bool {
    match message {
        Message::PushKey(_) => sender == Role::Computer,
        Message::PushKeyAccepted(_) => sender == Role::Phone,
        Message::Request(_) | Message::Response(_) | Message::Event(_) | Message::Cancel(_) => true,
    }
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
