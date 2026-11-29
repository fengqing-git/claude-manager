//! Socket I/O for the control channel: one task reads frames and hands each message (with its
//! descriptors) to whoever waits for it; another writes.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::sync::Arc;

use cm_vmhelper::protocol::{self, CONFIGURED_DESCRIPTORS, FrameDecoder, HelperMessage};
use parking_lot::Mutex;
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};

use super::channel::{Closed, Greeting, Reply, Shared};
use crate::hypervisor::VmEvent;
use crate::sys;

const READ_BUFFER: usize = 64 * 1024;
/// Descriptors waiting for their message; the helper never has more than a few in flight.
const MAX_QUEUED_FDS: usize = 8;

pub(super) struct Reader {
    stream: Arc<UnixStream>,
    shared: Arc<Mutex<Shared>>,
    events: mpsc::Sender<VmEvent>,
    greeting: Option<oneshot::Sender<Greeting>>,
    decoder: FrameDecoder,
    fds: VecDeque<OwnedFd>,
    /// Set once the helper has said how the VM ended; EOF afterwards is expected.
    has_final_event: bool,
}

impl Reader {
    pub(super) fn new(
        stream: Arc<UnixStream>,
        shared: Arc<Mutex<Shared>>,
        events: mpsc::Sender<VmEvent>,
        greeting: oneshot::Sender<Greeting>,
    ) -> Self {
        Self {
            stream,
            shared,
            events,
            greeting: Some(greeting),
            decoder: FrameDecoder::default(),
            fds: VecDeque::new(),
            has_final_event: false,
        }
    }

    pub(super) async fn run(mut self) {
        let closed = match self.read_messages().await {
            Ok(()) => Closed::HelperExited,
            Err(reason) => {
                tracing::warn!(%reason, "VM helper control channel failed");
                Closed::Broken(reason)
            }
        };
        let description = closed.describe();
        {
            let mut shared = self.shared.lock();
            shared.closed = Some(closed);
            shared.pending.clear();
            shared.configuring = None;
        }
        if !self.has_final_event {
            let _ = self.events.send(VmEvent::Crashed(description)).await;
        }
    }

    async fn read_messages(&mut self) -> Result<(), String> {
        let mut buffer = vec![0u8; READ_BUFFER];
        loop {
            let mut received = Vec::new();
            let count = self.receive(&mut buffer, &mut received).await?;
            if count == 0 {
                return Ok(());
            }
            self.fds.extend(received);
            if self.fds.len() > MAX_QUEUED_FDS {
                return Err("the helper sent descriptors without messages".into());
            }
            self.decoder.push(&buffer[..count]);
            while let Some(frame) = self
                .decoder
                .next_frame()
                .map_err(|error| error.to_string())?
            {
                let message: HelperMessage =
                    protocol::decode(&frame).map_err(|error| error.to_string())?;
                self.dispatch(message).await?;
            }
        }
    }

    async fn receive(&self, buffer: &mut [u8], fds: &mut Vec<OwnedFd>) -> Result<usize, String> {
        loop {
            self.stream
                .readable()
                .await
                .map_err(|error| format!("control socket failed: {error}"))?;
            let result = self.stream.try_io(Interest::READABLE, || {
                sys::recv_with_fds(self.stream.as_fd(), buffer, fds)
            });
            match result {
                Ok(count) => return Ok(count),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) => return Err(format!("control socket failed: {error}")),
            }
        }
    }

    async fn dispatch(&mut self, message: HelperMessage) -> Result<(), String> {
        if self.greeting.is_some() && !matches!(message, HelperMessage::Hello { .. }) {
            return Err("the helper did not start with hello".into());
        }
        match message {
            HelperMessage::Hello {
                protocol,
                helper_version,
                pid,
            } => {
                let greeting = self.greeting.take().ok_or("the helper said hello twice")?;
                let _ = greeting.send(Greeting {
                    protocol,
                    helper_version,
                    pid,
                });
            }
            HelperMessage::Configured => {
                let reply = Reply::Configured(self.configured_descriptors()?);
                self.complete_configure(reply);
            }
            HelperMessage::ConfigError { message } => {
                self.complete_configure(Reply::ConfigError(message));
            }
            HelperMessage::OpFailed { req, message } => {
                self.complete(req, Reply::Failed(message));
            }
            HelperMessage::SharesSet { req } => {
                self.complete(req, Reply::Done);
            }
            HelperMessage::Stopped { req } => {
                self.has_final_event = true;
                self.complete(req, Reply::Done);
            }
            HelperMessage::GuestStopped => {
                self.has_final_event = true;
                self.emit(VmEvent::GuestStopped).await;
            }
            HelperMessage::StoppedWithError { message } => {
                self.has_final_event = true;
                self.emit(VmEvent::Crashed(message)).await;
            }
        }
        Ok(())
    }

    fn configured_descriptors(&mut self) -> Result<[OwnedFd; CONFIGURED_DESCRIPTORS], String> {
        if self.fds.len() < CONFIGURED_DESCRIPTORS {
            return Err("configured arrived without its descriptors".into());
        }
        let mut next = || self.fds.pop_front().ok_or("missing descriptor");
        Ok([next()?, next()?, next()?])
    }

    fn complete(&self, req: u64, reply: Reply) {
        let waiter = self.shared.lock().pending.remove(&req);
        match waiter {
            Some(waiter) => {
                let _ = waiter.send(reply);
            }
            None => tracing::debug!(req, "reply for a request nobody waits for"),
        }
    }

    fn complete_configure(&self, reply: Reply) {
        let waiter = self.shared.lock().configuring.take();
        match waiter {
            Some(waiter) => {
                let _ = waiter.send(reply);
            }
            None => tracing::debug!(?reply, "configure reply nobody waits for"),
        }
    }

    async fn emit(&self, event: VmEvent) {
        // The owner may have stopped listening; the VM's fate does not depend on it.
        let _ = self.events.send(event).await;
    }
}

pub(super) async fn write_loop(
    stream: Arc<UnixStream>,
    mut outgoing: mpsc::UnboundedReceiver<Vec<u8>>,
) {
    while let Some(frame) = outgoing.recv().await {
        if let Err(error) = write_frame(&stream, &frame).await {
            // A vanished helper is reported by the reader; only odder failures deserve a warning.
            if matches!(
                error.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            ) {
                tracing::debug!(%error, "the VM helper is gone");
            } else {
                tracing::warn!(%error, "cannot write to the VM helper");
            }
            return;
        }
    }
    // Every sender is gone: the helper sees EOF and shuts its VM down.
    let _ = nix::sys::socket::shutdown(stream.as_raw_fd(), nix::sys::socket::Shutdown::Write);
}

async fn write_frame(stream: &UnixStream, mut frame: &[u8]) -> io::Result<()> {
    while !frame.is_empty() {
        stream.writable().await?;
        match stream.try_write(frame) {
            Ok(count) => frame = &frame[count..],
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
