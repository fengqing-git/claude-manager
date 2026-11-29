//! UDP between the guest and LAN destinations: one connected host socket per guest flow,
//! closed after a minute without traffic either way.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{Instant, sleep_until};
use tracing::debug;

use super::{LanConnector, Slot};
use crate::link::Frame;
use crate::packet::{self, L2};
use crate::stats::Stats;

pub(crate) const IDLE: Duration = Duration::from_secs(60);
/// Datagrams from the guest waiting for the host socket; more are dropped.
const QUEUE: usize = 64;
const RECV_BUFFER: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct UdpKey {
    pub(crate) guest: SocketAddrV4,
    pub(crate) remote: SocketAddrV4,
}

/// What a new flow's task needs.
pub(crate) struct UdpFlowParts {
    pub(crate) generation: u64,
    pub(crate) connector: Arc<dyn LanConnector>,
    pub(crate) l2: L2,
    pub(crate) to_guest: mpsc::Sender<Frame>,
    pub(crate) stats: Arc<Stats>,
    /// Largest payload one frame to the guest can carry; the gateway does not fragment.
    pub(crate) max_reply: usize,
}

struct UdpFlow {
    to_host: mpsc::Sender<Bytes>,
    generation: u64,
    task: AbortHandle,
    _slot: Slot,
}

/// The LAN UDP flows of one link. Dropping it ends them all.
#[derive(Default)]
pub(crate) struct UdpRelays {
    flows: HashMap<UdpKey, UdpFlow>,
    tasks: JoinSet<()>,
}

pub(crate) enum Forwarded {
    Sent,
    /// Dropped: the flow's queue is full.
    Dropped,
    /// No live flow for this key; the caller may open one.
    NoFlow(Bytes),
}

impl UdpRelays {
    /// Hands a guest datagram to its live flow.
    pub(crate) fn forward(&mut self, key: UdpKey, payload: Bytes) -> Forwarded {
        let Some(flow) = self.flows.get(&key) else {
            return Forwarded::NoFlow(payload);
        };
        match flow.to_host.try_send(payload) {
            Ok(()) => Forwarded::Sent,
            Err(mpsc::error::TrySendError::Full(_)) => Forwarded::Dropped,
            Err(mpsc::error::TrySendError::Closed(payload)) => {
                self.flows.remove(&key);
                Forwarded::NoFlow(payload)
            }
        }
    }

    pub(crate) fn open(&mut self, key: UdpKey, first: Bytes, slot: Slot, parts: UdpFlowParts) {
        let (to_host, from_guest) = mpsc::channel(QUEUE);
        // A fresh channel always has room for the first datagram.
        let _ = to_host.try_send(first);
        let generation = parts.generation;
        let task = self.tasks.spawn(run(key, from_guest, parts));
        self.flows.insert(
            key,
            UdpFlow {
                to_host,
                generation,
                task,
                _slot: slot,
            },
        );
    }

    /// Ends every flow opened before `generation`.
    pub(crate) fn reset_before(&mut self, generation: u64) {
        self.flows.retain(|_, flow| {
            let keep = flow.generation >= generation;
            if !keep {
                flow.task.abort();
            }
            keep
        });
    }

    /// Forgets flows whose task has ended.
    pub(crate) fn reap(&mut self) {
        while self.tasks.try_join_next().is_some() {}
        self.flows.retain(|_, flow| !flow.task.is_finished());
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.flows.is_empty()
    }
}

async fn run(key: UdpKey, mut from_guest: mpsc::Receiver<Bytes>, parts: UdpFlowParts) {
    let socket = match parts.connector.udp(key.remote).await {
        Ok(socket) => socket,
        Err(error) => {
            debug!(dst = %key.remote, %error, "LAN UDP socket failed");
            return;
        }
    };
    let stats = &parts.stats;
    let mut buf = vec![0; RECV_BUFFER];
    let mut idle_at = Instant::now() + IDLE;
    loop {
        tokio::select! {
            () = sleep_until(idle_at) => break,
            datagram = from_guest.recv() => {
                let Some(datagram) = datagram else { break };
                idle_at = Instant::now() + IDLE;
                match socket.send(&datagram).await {
                    Ok(sent) => stats.lan_bytes_up.add(sent as u64),
                    Err(error) => debug!(dst = %key.remote, %error, "LAN UDP send failed"),
                }
            }
            received = socket.recv(&mut buf) => match received {
                Ok(len) => {
                    idle_at = Instant::now() + IDLE;
                    if len > parts.max_reply {
                        stats.lan_udp_dropped.inc();
                        continue;
                    }
                    let frame = packet::udp(parts.l2, key.remote, key.guest, &buf[..len]);
                    if parts.to_guest.try_send(frame).is_ok() {
                        stats.lan_bytes_down.add(len as u64);
                    } else {
                        stats.tx_dropped.inc();
                    }
                }
                // An ICMP port unreachable for an earlier datagram; the flow goes on.
                Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {}
                Err(error) => {
                    debug!(dst = %key.remote, %error, "LAN UDP receive failed");
                    break;
                }
            },
        }
    }
}
