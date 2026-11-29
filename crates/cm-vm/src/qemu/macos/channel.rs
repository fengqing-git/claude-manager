//! The daemon end of one helper's control socket: requests and the replies that answer them.
//! The socket I/O itself lives in `socket`.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cm_vmhelper::protocol::{self, DaemonMessage};
use parking_lot::Mutex;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};

use super::socket::{Reader, write_loop};
use crate::error::VmError;
use crate::hypervisor::VmEvent;

#[derive(Debug)]
pub(crate) enum Reply {
    /// Ethernet, management and QMP, in that order.
    Configured([OwnedFd; 3]),
    ConfigError(String),
    Failed(String),
    Done,
}

#[derive(Debug, Clone)]
pub(crate) struct Greeting {
    pub protocol: u32,
    pub helper_version: String,
    pub pid: u32,
}

/// Why the control channel stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Closed {
    HelperExited,
    Broken(String),
}

impl Closed {
    pub(super) fn describe(&self) -> String {
        match self {
            Self::HelperExited => "the VM helper exited".into(),
            Self::Broken(reason) => reason.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct Shared {
    pub(super) pending: HashMap<u64, oneshot::Sender<Reply>>,
    /// `configure` carries no request id.
    pub(super) configuring: Option<oneshot::Sender<Reply>>,
    pub(super) closed: Option<Closed>,
}

pub(crate) struct ControlChannel {
    outgoing: mpsc::UnboundedSender<Vec<u8>>,
    shared: Arc<Mutex<Shared>>,
    next_req: AtomicU64,
}

impl ControlChannel {
    /// Starts the reader and writer tasks. The greeting resolves with the helper's `hello`.
    pub(crate) fn spawn(
        stream: UnixStream,
        events: mpsc::Sender<VmEvent>,
    ) -> (Arc<Self>, oneshot::Receiver<Greeting>) {
        let stream = Arc::new(stream);
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (outgoing, outgoing_receiver) = mpsc::unbounded_channel();
        let (greeting_sender, greeting) = oneshot::channel();
        let reader = Reader::new(
            Arc::clone(&stream),
            Arc::clone(&shared),
            events,
            greeting_sender,
        );
        tokio::spawn(reader.run());
        tokio::spawn(write_loop(stream, outgoing_receiver));
        let channel = Arc::new(Self {
            outgoing,
            shared,
            next_req: AtomicU64::new(1),
        });
        (channel, greeting)
    }

    /// Sends a request that carries a `req` id and waits for its reply.
    pub(crate) async fn call(
        &self,
        operation: &'static str,
        timeout: Duration,
        build: impl FnOnce(u64) -> DaemonMessage,
    ) -> Result<Reply, VmError> {
        let req = self.next_req.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        {
            let mut shared = self.shared.lock();
            if shared.closed.is_some() {
                return Err(VmError::ChannelClosed);
            }
            shared.pending.insert(req, sender);
        }
        let _pending = PendingGuard {
            shared: &self.shared,
            req: Some(req),
        };
        self.send(&build(req))?;
        wait(operation, timeout, receiver).await
    }

    pub(crate) async fn configure(
        &self,
        timeout: Duration,
        request: DaemonMessage,
    ) -> Result<Reply, VmError> {
        let (sender, receiver) = oneshot::channel();
        {
            let mut shared = self.shared.lock();
            if shared.closed.is_some() {
                return Err(VmError::ChannelClosed);
            }
            if shared.configuring.is_some() {
                return Err(VmError::OperationFailed {
                    operation: "configure",
                    message: "another configure is in progress".into(),
                });
            }
            shared.configuring = Some(sender);
        }
        let _pending = PendingGuard {
            shared: &self.shared,
            req: None,
        };
        self.send(&request)?;
        wait("configure", timeout, receiver).await
    }

    /// Why the channel closed, once it has.
    pub(crate) fn close_reason(&self) -> Option<Closed> {
        self.shared.lock().closed.clone()
    }

    fn send(&self, request: &DaemonMessage) -> Result<(), VmError> {
        let frame =
            protocol::encode(request).map_err(|error| VmError::Protocol(error.to_string()))?;
        self.outgoing
            .send(frame)
            .map_err(|_| VmError::ChannelClosed)
    }
}

/// Forgets a pending request when its caller stops waiting (timeout or cancellation).
struct PendingGuard<'a> {
    shared: &'a Mutex<Shared>,
    req: Option<u64>,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        let mut shared = self.shared.lock();
        match self.req {
            Some(req) => {
                shared.pending.remove(&req);
            }
            None => shared.configuring = None,
        }
    }
}

async fn wait(
    operation: &'static str,
    timeout: Duration,
    receiver: oneshot::Receiver<Reply>,
) -> Result<Reply, VmError> {
    match tokio::time::timeout(timeout, receiver).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(_)) => Err(VmError::ChannelClosed),
        Err(_) => Err(VmError::Timeout { operation, timeout }),
    }
}
