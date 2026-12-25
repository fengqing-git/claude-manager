//! The relay socket's life: whether to have one, opening it in a task of its own, the relay's
//! hello and presence, and what each way of closing leads to.

use std::sync::Arc;

use cm_proto::{ApiError, ErrorCode, RemoteLinkReason, RemoteLinkState};
use cm_remote::{DeviceId, PayloadLimit};
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::{Actor, Internal, Secrets, Socket};
use crate::remote::link::{Next, after_close, after_refusal};
use crate::remote::relay::frame::{self, DeviceKind, ServerFrame};
use crate::remote::relay::{ConnectError, Outgoing, SocketEvent, pump};
use crate::remote::short;

#[derive(Debug, Clone, Copy)]
pub(in crate::remote) struct RelayHello {
    pub(in crate::remote) device: DeviceId,
    pub(in crate::remote) limit: PayloadLimit,
}

#[derive(Debug)]
pub(in crate::remote) enum Failure {
    /// No access token: nobody signed in, or the sign-in could not be renewed.
    Access(ApiError),
    Connect(ConnectError),
}

/// What the link should be, from the switch, the sign-in and the pairings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    Down(RemoteLinkState, Option<RemoteLinkReason>),
    Up,
}

impl Actor {
    fn want(&self) -> Want {
        use RemoteLinkState::{Idle, KeychainFailed, Off};
        if !self.is_enabled {
            return Want::Down(Off, None);
        }
        if !self.member.is_signed_in() {
            return Want::Down(Idle, Some(RemoteLinkReason::SignedOut));
        }
        if matches!(self.secrets, Secrets::Failed) {
            return Want::Down(KeychainFailed, None);
        }
        if !self.has_work() {
            return Want::Down(Idle, Some(RemoteLinkReason::NoPhones));
        }
        Want::Up
    }

    /// Whether the computer is connected to the server, as far as is known by now.
    pub(super) fn is_linked(&self) -> bool {
        let hello = self.socket.as_ref().and_then(|socket| socket.hello);
        hello.is_some()
    }

    /// Opens or closes the socket as [`Actor::want`] says, after anything that may change it.
    pub(in crate::remote) fn reconcile_link(&mut self) {
        match self.want() {
            Want::Down(state, reason) => {
                self.close_socket(1000);
                self.connecting = None;
                self.retry = None;
                self.link.set(state, None, reason);
            }
            Want::Up => {
                if self.socket.is_some() || self.connecting.is_some() {
                    return;
                }
                let is_paused = self.link.state == RemoteLinkState::Replaced;
                if is_paused || self.retry.is_some() {
                    return;
                }
                self.start_connect(false);
            }
        }
    }

    /// Connects again at once, as `remote.reconnect`, a wake or a returned network ask.
    pub(in crate::remote) fn connect_now(&mut self) {
        if self.socket.is_some() || self.connecting.is_some() {
            return;
        }
        self.backoff.reset();
        self.retry = None;
        if self.link.state == RemoteLinkState::Replaced {
            self.link.set(RemoteLinkState::Connecting, None, None);
        }
        if self.want() == Want::Up {
            self.start_connect(false);
        } else {
            self.reconcile_link();
        }
    }

    fn start_connect(&mut self, renew: bool) {
        self.generation += 1;
        let generation = self.generation;
        self.connecting = Some(generation);
        self.retry = None;
        self.link.set(RemoteLinkState::Connecting, None, None);
        let server = Arc::clone(&self.server);
        let transport = Arc::clone(&self.transport);
        let internal = self.internal.clone();
        let stale = if renew { self.last_token.clone() } else { None };
        tokio::spawn(async move {
            let result = super::connect::open(server.as_ref(), transport.as_ref(), stale).await;
            let _ = internal.send(Internal::Connected { generation, result });
        });
    }

    pub(super) fn on_connected(
        &mut self,
        generation: u64,
        result: Result<(pump::SocketHandle, Zeroizing<String>), Failure>,
    ) {
        if self.connecting != Some(generation) {
            return;
        }
        self.connecting = None;
        match result {
            Ok((handle, token)) => {
                tracing::info!("the phone relay socket is open");
                self.last_token = Some(token);
                self.socket = Some(Socket {
                    outgoing: handle.outgoing,
                    incoming: handle.incoming,
                    opened: Instant::now(),
                    hello: None,
                    has_presence: false,
                    sequence: 0,
                    sent: Default::default(),
                });
                if self.want() != Want::Up {
                    self.reconcile_link();
                }
            }
            Err(Failure::Access(error)) => {
                tracing::info!(code = %error.code, "no access token for the phone relay");
                if error.code == ErrorCode::AuthRequired {
                    self.member = self.server.member();
                }
                self.apply(Next::Backoff);
            }
            Err(Failure::Connect(error)) => {
                let next = after_refusal(&error, true);
                tracing::info!(error = %crate::errors::Chain(&error), ?next, "the phone relay socket did not open");
                self.apply(next);
            }
        }
    }

    pub(super) async fn on_socket_event(&mut self, event: Option<SocketEvent>) {
        match event {
            Some(SocketEvent::Frame(bytes)) => self.on_frame(&bytes).await,
            Some(SocketEvent::Flushed(token)) => self.on_flushed(token),
            Some(SocketEvent::Closed { code, why }) => self.on_closed(code, why),
            None => self.on_closed(None, "the socket task ended"),
        }
    }

    async fn on_frame(&mut self, bytes: &[u8]) {
        let parsed = match frame::parse(bytes) {
            Ok(parsed) => parsed,
            // A newer relay's frame type, or one this version cannot read: skipped.
            Err(error) => {
                tracing::debug!(%error, size = bytes.len(), "skipped a relay frame");
                return;
            }
        };
        let has_hello = self
            .socket
            .as_ref()
            .is_some_and(|socket| socket.hello.is_some());
        match parsed {
            ServerFrame::Hello {
                device,
                max_payload,
                idle_seconds,
                ..
            } => self.on_hello(device, max_payload, idle_seconds),
            _ if !has_hello => tracing::debug!("skipped a relay frame before its hello"),
            ServerFrame::Presence(entries) => self.on_presence(&entries),
            ServerFrame::Data { from, payload, .. } => self.on_payload(from, payload).await,
            ServerFrame::Undeliverable {
                to,
                sequence,
                reason,
            } => self.on_undeliverable(to, sequence, reason),
            ServerFrame::NewDevice { device, kind, name } => {
                self.on_new_device(device, kind, name);
            }
        }
    }

    fn on_hello(&mut self, device: DeviceId, max_payload: u32, idle_seconds: u16) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        let limit = match PayloadLimit::new(usize::try_from(max_payload).unwrap_or(usize::MAX)) {
            Ok(limit) => limit,
            Err(error) => {
                tracing::error!(%error, "the phone relay takes payloads too small to use");
                self.close_socket(1000);
                self.apply(Next::After(
                    crate::remote::link::PROGRAM_ERROR_WAIT,
                    RemoteLinkReason::Rejected,
                ));
                return;
            }
        };
        if self.server.device().is_some_and(|ours| ours != device) {
            tracing::warn!(device = %short(device), "the phone relay names another device");
        }
        tracing::info!(max_payload, idle_seconds, "the phone relay is connected");
        socket.hello = Some(RelayHello { device, limit });
        self.link.set(RemoteLinkState::Connected, None, None);
        self.reconcile_at = Some(Instant::now());
        // What kept the socket away may have kept notifications that are to ring back as well.
        self.live.alerts.try_now(Instant::now());
    }

    fn on_presence(&mut self, entries: &[frame::PresenceEntry]) {
        let is_snapshot = self
            .socket
            .as_mut()
            .is_some_and(|socket| !std::mem::replace(&mut socket.has_presence, true));
        let now = jiff::Timestamp::now();
        let mut online = if is_snapshot {
            std::collections::HashSet::new()
        } else {
            self.online.clone()
        };
        if is_snapshot {
            self.present.clear();
        }
        for entry in entries
            .iter()
            .filter(|entry| entry.kind == DeviceKind::Phone)
        {
            if entry.is_online {
                self.present.insert(entry.device);
            } else {
                self.present.remove(&entry.device);
            }
            let Some(phone) = self.phone_of(entry.device) else {
                continue;
            };
            if entry.is_online {
                online.insert(phone);
            } else {
                online.remove(&phone);
            }
        }
        let gone: Vec<_> = self.online.difference(&online).copied().collect();
        for phone in &gone {
            self.seen.insert(*phone, now);
            self.end_phone(*phone, "offline");
        }
        for phone in online.difference(&self.online) {
            tracing::debug!(phone = %short_phone(*phone), "a paired phone is online");
            self.seen.insert(*phone, now);
        }
        self.online = online;
    }

    fn on_closed(&mut self, code: Option<u16>, why: &'static str) {
        let Some(socket) = self.socket.take() else {
            return;
        };
        let lasted = socket.opened.elapsed();
        tracing::info!(
            code,
            why,
            seconds = lasted.as_secs(),
            "the phone relay socket closed"
        );
        if lasted >= crate::remote::relay::backoff::STABLE && socket.hello.is_some() {
            self.backoff.reset();
        }
        self.after_socket();
        self.apply(after_close(code));
    }

    /// Everything that needed the socket ends with it.
    pub(super) fn after_socket(&mut self) {
        let now = jiff::Timestamp::now();
        for phone in std::mem::take(&mut self.online) {
            self.seen.insert(phone, now);
        }
        self.present.clear();
        let phones: Vec<_> = self.peers.keys().copied().collect();
        for phone in phones {
            self.end_phone(phone, "the relay socket closed");
        }
        self.peers.clear();
        self.stash = None;
        self.control.clear();
        self.reconcile_at = None;
        for (_, _, waiter) in self.flush_waiters.drain(..) {
            let _ = waiter.send(());
        }
        if let Some(sleeping) = &mut self.sleeping {
            sleeping.flush = None;
            self.settle_sleep();
        }
    }

    /// Schedules the next attempt as `next` says, or pauses.
    pub(super) fn apply(&mut self, next: Next) {
        let now = Instant::now();
        let (state, retry) = match next {
            Next::Backoff => (
                RemoteLinkState::Retrying,
                Some((now + self.backoff.next_delay(), false)),
            ),
            Next::RenewNow | Next::Now => {
                // At once the first time; a relay that keeps closing gets backed off from.
                let is_first = self.backoff.failures() == 0;
                let delay = self.backoff.next_delay();
                let wait = if is_first {
                    std::time::Duration::ZERO
                } else {
                    delay
                };
                (
                    RemoteLinkState::Retrying,
                    Some((now + wait, next == Next::RenewNow)),
                )
            }
            Next::After(wait, _) => (RemoteLinkState::Retrying, Some((now + wait, false))),
            Next::Replaced => (RemoteLinkState::Replaced, None),
        };
        self.retry = retry;
        self.link.set(state, retry.map(|(at, _)| at), next.reason());
        if self.want() != Want::Up {
            self.reconcile_link();
        }
    }

    pub(super) fn tick_link(&mut self, now: Instant) {
        if let Some((at, renew)) = self.retry
            && at <= now
        {
            self.retry = None;
            if self.want() == Want::Up && self.socket.is_none() && self.connecting.is_none() {
                self.start_connect(renew);
            } else {
                self.reconcile_link();
            }
        }
        let is_hello_late = self.socket.as_ref().is_some_and(|socket| {
            socket.hello.is_none() && socket.opened + super::HELLO_TIMEOUT <= now
        });
        if is_hello_late {
            tracing::info!("the phone relay sent no hello");
            self.close_socket(1000);
            self.after_socket();
            self.apply(Next::Backoff);
        }
        if self.reconcile_at.is_some_and(|at| at <= now) {
            self.reconcile_at = Some(now + super::RECONCILE_EVERY);
            self.reconcile_devices();
        }
    }

    /// Closes the socket with `code` after what is queued, such as the refusal of a phone that
    /// asked to pair; nothing is reported back.
    pub(super) fn close_socket(&mut self, code: u16) {
        if self.socket.is_some() {
            self.transmit_with(super::transmit::Pace::Unpaced);
        }
        if let Some(socket) = self.socket.take() {
            let _ = socket.outgoing.try_send(Outgoing::Close(code));
            self.after_socket();
        }
    }

    pub(super) fn phone_of(&self, device: DeviceId) -> Option<crate::remote::secrets::PhoneId> {
        self.pairings()?.phone_by_device(device).map(|(id, _)| id)
    }
}

pub(in crate::remote) fn short_phone(phone: crate::remote::secrets::PhoneId) -> String {
    phone.simple().to_string()[..8].to_owned()
}
