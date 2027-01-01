//! One phone's established session: its channel, keep-alive, the requests in progress, the
//! dispatcher with its streams, the handler, and the bytes in flight.

use std::time::Duration;

use cm_remote::api::{
    ApiError, ApiResponse, Dispatcher, EncodeError, EndedTerminal, Method, PartingReason,
    PhoneCapabilities, PhoneCapability, RateLimits, TerminalEndReason, limits,
};
use cm_remote::{
    Admission, Body, Channel, ChannelError, KeepAlive, KeepAliveAction, Message, Received,
    RemoteError, RotationId, Serving, SessionId,
};
use tokio::time::Instant;

use super::super::pace::Window;
use super::super::service::{Answer, Finished, PhoneSession, Served};

const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);
const KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(20);

/// What the subsystem must act on after a frame or a tick.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    /// The phone sent a request.
    pub(crate) has_request: bool,
    /// The session asked for the phone to be forgotten.
    pub(crate) is_forgotten: bool,
    /// The phone confirmed it keeps the push key of this offer.
    pub(crate) push_key_accepted: Option<RotationId>,
    /// The session is over; why, for the log.
    pub(crate) ended: Option<&'static str>,
}

pub(crate) struct Live {
    pub(crate) channel: Channel,
    keepalive: KeepAlive,
    serving: Serving,
    dispatcher: Dispatcher,
    session: Box<dyn PhoneSession>,
    window: Window,
    /// Its last word is queued: end the session once it is sent.
    is_parting: bool,
    /// Deferred requests the phone still waits for.
    waiting: std::collections::HashSet<cm_remote::RequestId>,
}

impl Live {
    pub(crate) fn new(
        channel: Channel,
        capabilities: PhoneCapabilities,
        session: Box<dyn PhoneSession>,
        now: Instant,
    ) -> Self {
        let mut session = session;
        session.allow(&capabilities);
        Self {
            channel,
            keepalive: KeepAlive::new(now.into_std(), KEEPALIVE_INTERVAL, KEEPALIVE_TIMEOUT),
            serving: Serving::new(limits::MAX_CONCURRENT_REQUESTS),
            dispatcher: Dispatcher::new(capabilities),
            session,
            window: Window::default(),
            is_parting: false,
            waiting: std::collections::HashSet::new(),
        }
    }

    pub(crate) fn session_id(&self) -> SessionId {
        self.channel.session_id()
    }

    pub(crate) fn receive(
        &mut self,
        frame: &[u8],
        limits: &mut RateLimits,
        now: Instant,
    ) -> Outcome {
        let received = match self.channel.receive(frame) {
            Ok(received) => received,
            Err(error) => return ended(why(&error)),
        };
        self.keepalive.heard(now.into_std());
        let mut outcome = Outcome::default();
        match received {
            Some(Received::Message(message)) => self.on_message(message, limits, now, &mut outcome),
            Some(Received::Pong(payload)) => {
                self.window.pong(&payload);
            }
            Some(Received::Established { .. } | Received::VersionMismatch { .. }) | None => {}
        }
        if outcome.ended.is_none() {
            self.collect_events();
        }
        outcome
    }

    fn on_message(
        &mut self,
        message: Message,
        limits: &mut RateLimits,
        now: Instant,
        outcome: &mut Outcome,
    ) {
        match message {
            Message::Request(request) => {
                outcome.has_request = true;
                match self.serving.admit(&request) {
                    Admission::Accepted => {
                        self.session.allow(self.dispatcher.capabilities());
                        let result = self.dispatcher.handle(
                            &mut Served(self.session.as_mut()),
                            limits,
                            &request,
                            now.into_std(),
                        );
                        if self.session.defer(request.id) {
                            self.waiting.insert(request.id);
                            tracing::debug!(method = %request.method, "a phone request waits");
                        } else {
                            tracing::debug!(
                                method = %request.method,
                                is_ok = result.is_ok(),
                                "served a phone request"
                            );
                            if result.is_err() {
                                self.session.refused(&request);
                            }
                            if let Some(answer) = self.serving.finish(request.id, result) {
                                self.send(&answer, outcome);
                            }
                        }
                        outcome.is_forgotten = self.session.is_forgotten();
                    }
                    Admission::Busy(answer) => self.send(&answer, outcome),
                    Admission::Duplicate => {}
                }
            }
            Message::Cancel(id) => {
                self.serving.cancel(id);
                self.waiting.remove(&id);
            }
            Message::PushKeyAccepted(rotation) => outcome.push_key_accepted = Some(rotation),
            // The phone answers nothing of the computer's, which sends no requests, and offers
            // it no keys.
            Message::Response(_) | Message::Event(_) | Message::PushKey(_) => {}
        }
    }

    fn send(&mut self, message: &Message, outcome: &mut Outcome) {
        if let Err(error) = self.channel.send(message) {
            outcome.ended = Some(why(&error));
        }
    }

    /// Queues the answers of deferred requests and the session's events; returns why the
    /// session ended, if it did.
    pub(crate) fn collect_events(&mut self) -> Option<&'static str> {
        for finished in self.session.take_finished() {
            let id = finished.id;
            let result = self.answer(finished);
            self.waiting.remove(&id);
            if let Some(answer) = self.serving.finish(id, result)
                && let Err(error) = self.channel.send(&answer)
            {
                return Some(why(&error));
            }
        }
        let queued = self.channel.queued_bytes();
        let events = self.session.take_events(self.dispatcher.streams(), queued);
        for event in events {
            if let Err(error) = self.channel.send(&event) {
                return Some(why(&error));
            }
        }
        None
    }

    /// What a deferred request answers, once the dispatcher's part of it is done too.
    fn answer(&mut self, finished: Finished) -> Result<Body, RemoteError> {
        let response = match finished.result {
            Ok(Answer::Ready(response)) => *response,
            Ok(Answer::Described(info)) => {
                let session = &self.session;
                let info = self
                    .dispatcher
                    .complete_description(info, |method| session.serves(method));
                self.session.granted(self.dispatcher.granted());
                ApiResponse::GetComputer(info)
            }
            Ok(Answer::Opened {
                chat,
                epoch,
                opened,
                feed,
            }) => {
                if !self
                    .dispatcher
                    .capabilities()
                    .contains(PhoneCapability::View)
                {
                    return Err(ApiError::NotAllowed {
                        capability: PhoneCapability::View,
                    }
                    .to_remote());
                }
                let streams = self.dispatcher.streams();
                let watch = streams
                    .open_chat(chat.clone(), opened)
                    .map_err(|error| error.to_remote())?;
                if self.serving_has(finished.id) {
                    self.session.attach(chat, epoch, feed);
                } else {
                    self.dispatcher.streams().close_chat(&chat);
                }
                ApiResponse::OpenChat(watch)
            }
            Ok(Answer::TerminalOpened {
                chat,
                opening,
                ready,
            }) => {
                // The switches may have gone off while it opened.
                self.dispatcher
                    .capabilities()
                    .require(Method::OpenChatTerminal.capabilities())
                    .map_err(|error| error.to_remote())?;
                let terminal = opening.terminal.clone();
                let opened = self
                    .dispatcher
                    .streams()
                    .open_terminal(chat, opening)
                    .map_err(|error| error.to_remote())?;
                if self.serving_has(finished.id) {
                    self.session.attach_terminal(*ready);
                } else {
                    self.dispatcher.streams().close_terminal(&terminal);
                }
                ApiResponse::OpenChatTerminal(opened)
            }
            Err(error) => {
                let known = self.dispatcher.granted().known();
                return Err(error.for_known(known).to_remote());
            }
        };
        response.encode().map_err(|error| {
            match error {
                EncodeError::TooLarge { limit, .. } => ApiError::TooLarge {
                    field: "response".to_owned(),
                    limit: u64::try_from(limit).unwrap_or(u64::MAX),
                },
                EncodeError::Json(_) => ApiError::Internal,
            }
            .to_remote()
        })
    }

    /// Whether the phone still waits for request `id`'s answer: it may have cancelled it.
    fn serving_has(&self, id: cm_remote::RequestId) -> bool {
        self.waiting.contains(&id)
    }

    /// Offers the phone a new push key, saved before.
    pub(crate) fn send_control(&mut self, message: &Message) -> bool {
        self.channel.send(message).is_ok()
    }

    /// The next payload to hand the relay, unless the phone has its fill in flight.
    pub(crate) fn poll_transmit(&mut self) -> Result<Option<Vec<u8>>, &'static str> {
        if !self.window.has_room() {
            return Ok(None);
        }
        let payload = self.channel.poll_transmit().map_err(|error| why(&error))?;
        if let Some(payload) = &payload
            && let Some(mark) = self.window.handed(payload.len())
        {
            self.channel.ping(&mark).map_err(|error| why(&error))?;
        }
        Ok(payload)
    }

    /// Whether everything of a parting session is out, so it can end.
    pub(crate) fn has_parted(&self) -> bool {
        self.is_parting && self.channel.queued_bytes() == 0
    }

    /// Queues the computer's last word; the session ends once it is sent. The terminals it
    /// follows end first: the computer goes to sleep, or the phone may no longer use them.
    pub(crate) fn part(&mut self, reason: PartingReason) {
        let ended = match reason {
            PartingReason::Asleep => TerminalEndReason::ComputerAsleep,
            _ => TerminalEndReason::SwitchOff,
        };
        match self.dispatcher.streams().end_terminals(ended) {
            Ok(terminals) => self.end_terminals(terminals),
            Err(error) => tracing::warn!(%error, "could not tell a phone its terminals ended"),
        }
        self.is_parting = true;
        match self.dispatcher.part(reason) {
            Ok(message) => {
                let _ = self.channel.send(&message);
            }
            Err(error) => tracing::warn!(%error, "could not word a phone's last message"),
        }
    }

    pub(crate) fn set_capabilities(&mut self, capabilities: PhoneCapabilities) {
        self.session.allow(&capabilities);
        match self.dispatcher.set_capabilities(capabilities) {
            Ok(applied) => {
                let _ = self.channel.send(&applied.event);
                self.end_terminals(applied.ended_terminals);
                self.session.release(applied.closed);
            }
            Err(error) => tracing::warn!(%error, "could not tell a phone its new switches"),
        }
    }

    /// Tells the phone each of `terminals` ended, and stops following them.
    fn end_terminals(&mut self, terminals: Vec<EndedTerminal>) {
        let mut stopped = Vec::with_capacity(terminals.len());
        for EndedTerminal { terminal, event } in terminals {
            let _ = self.channel.send(&event);
            stopped.push(terminal);
        }
        if !stopped.is_empty() {
            self.session.close_terminals(stopped);
        }
    }

    /// Pings a quiet phone; returns why the session ended when it stayed silent.
    pub(crate) fn tick(&mut self, now: Instant) -> Option<&'static str> {
        for upload in self.dispatcher.expire(now.into_std()) {
            drop(upload);
        }
        match self.keepalive.poll(now.into_std()) {
            KeepAliveAction::Wait => None,
            KeepAliveAction::Ping(payload) => self.channel.ping(&payload).err().map(|e| why(&e)),
            KeepAliveAction::Dead => Some("silent"),
        }
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        [
            self.keepalive.next_deadline(),
            self.dispatcher.next_deadline(),
        ]
        .into_iter()
        .flatten()
        .map(Instant::from_std)
        .min()
    }

    /// Ends the session: requests in progress are dropped and viewers released.
    pub(crate) fn end(mut self) {
        self.serving.abandon_all();
        self.waiting.clear();
        let terminals = self.dispatcher.open_terminals();
        self.session.close_terminals(terminals);
        let closed = self.dispatcher.end();
        self.session.release(closed);
    }
}

fn ended(why: &'static str) -> Outcome {
    Outcome {
        ended: Some(why),
        ..Outcome::default()
    }
}

fn why(error: &ChannelError) -> &'static str {
    match error {
        ChannelError::Crypto(_) => "a frame did not open",
        ChannelError::Format(_) => "a message was malformed",
        ChannelError::Protocol(_) => "the protocol was broken",
        ChannelError::NoCommonVersion { .. } => "no common version",
        ChannelError::Closed => "closed",
    }
}
