//! The task behind each flow: CONNECT through the proxy, then relay bytes.

use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use socket2::SockRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional_with_sizes};
use tokio::net::TcpStream;
use tokio::sync::{Notify, Semaphore};
use tokio::time::timeout;
use tracing::debug;

use super::{FlowCounters, FlowId, FlowKind, SmolTcpStream};
use crate::dialer::Dialer;
use crate::dns::Transport;
use crate::events::{Proto, RejectReason};
use crate::lan::{self, LanConnector, Slot};
use crate::runner::LinkCore;
use crate::shared::Shared;
use crate::socks5::GuestReject;

const COPY_BUFFER: usize = 16 * 1024;
/// Guest DNS-over-TCP connections idle this long are closed (RFC 7766 §6.2.3).
const DNS_IDLE: Duration = Duration::from_secs(10);

pub(crate) struct FlowContext {
    pub(crate) id: FlowId,
    pub(crate) kind: FlowKind,
    pub(crate) dst: SocketAddrV4,
    pub(crate) link: Arc<str>,
    pub(crate) core: Arc<Mutex<LinkCore>>,
    pub(crate) notify: Arc<Notify>,
    pub(crate) counters: Arc<FlowCounters>,
    pub(crate) shared: Arc<Shared>,
}

impl FlowContext {
    fn guest_stream(&self) -> SmolTcpStream {
        SmolTcpStream::new(
            Arc::clone(&self.core),
            self.id,
            Arc::clone(&self.notify),
            Arc::clone(&self.counters),
            Arc::clone(&self.shared.stats),
            self.kind == FlowKind::Lan,
        )
    }

    fn refuse(&self, reject: GuestReject, reason: RejectReason) {
        self.shared.stats.connect_failed(reason);
        self.shared
            .events
            .rejected(&self.link, self.dst, Proto::Tcp, reason);
        self.core.lock().reject(self.id, reject);
        self.notify.notify_one();
    }
}

/// The guest's SYN waits unanswered until the proxy has connected, so the guest
/// only ever sees a connection that really exists end to end.
pub(crate) async fn run_proxied(flow: FlowContext, dialer: Arc<Dialer>) {
    let connected = {
        // The semaphore is never closed, so this always yields a permit.
        let _permit = Arc::clone(&flow.shared.connect_permits)
            .acquire_owned()
            .await;
        dialer.connect(flow.dst).await
    };
    let upstream = match connected {
        Ok(upstream) => upstream,
        Err(error) => {
            debug!(flow = flow.id, dst = %flow.dst, %error, "proxy connect failed");
            flow.refuse(error.guest_reject(), error.reject_reason());
            return;
        }
    };
    if !flow.core.lock().activate(flow.id) {
        // The guest gave up while we were connecting.
        return;
    }
    flow.notify.notify_one();
    relay(&flow, upstream, COPY_BUFFER).await;
}

/// Like [`run_proxied`], but this computer connects to the LAN destination itself.
pub(crate) async fn run_direct(
    flow: FlowContext,
    connector: Arc<dyn LanConnector>,
    permits: Arc<Semaphore>,
    _slot: Slot,
) {
    let connected = {
        // The semaphore is never closed, so this always yields a permit.
        let _permit = permits.acquire_owned().await;
        timeout(lan::CONNECT_TIMEOUT, connector.tcp(flow.dst)).await
    };
    let upstream = match connected {
        Ok(Ok(upstream)) => upstream,
        Ok(Err(error)) => {
            debug!(flow = flow.id, dst = %flow.dst, %error, "LAN connect failed");
            let (reject, reason) = lan::connect_failure(&error);
            flow.refuse(reject, reason);
            return;
        }
        Err(_) => {
            debug!(flow = flow.id, dst = %flow.dst, "LAN connect timed out");
            flow.refuse(GuestReject::HostUnreachable, RejectReason::HostUnreachable);
            return;
        }
    };
    if !flow.core.lock().activate(flow.id) {
        return;
    }
    flow.notify.notify_one();
    relay(&flow, upstream, lan::TCP_COPY_BUFFER).await;
}

async fn relay(flow: &FlowContext, mut upstream: TcpStream, buffer: usize) {
    let mut guest = flow.guest_stream();
    match copy_bidirectional_with_sizes(&mut guest, &mut upstream, buffer, buffer).await {
        Ok((up, down)) => debug!(flow = flow.id, up, down, "flow finished"),
        Err(error) => {
            debug!(flow = flow.id, %error, "flow failed");
            guest.abort();
            // Make the proxy see a reset rather than an orderly close.
            if let Err(error) = SockRef::from(&upstream).set_linger(Some(Duration::ZERO)) {
                debug!(flow = flow.id, %error, "could not request reset on close");
            }
        }
    }
}

/// DNS over TCP to the gateway (RFC 7766 framing), used by guests after truncation.
pub(crate) async fn run_local_dns(flow: FlowContext) {
    let mut stream = flow.guest_stream();
    loop {
        let mut len = [0u8; 2];
        if !matches!(
            timeout(DNS_IDLE, stream.read_exact(&mut len)).await,
            Ok(Ok(_))
        ) {
            break;
        }
        let mut query = vec![0u8; usize::from(u16::from_be_bytes(len))];
        if !matches!(
            timeout(DNS_IDLE, stream.read_exact(&mut query)).await,
            Ok(Ok(_))
        ) {
            break;
        }
        let health = flow.shared.health.current();
        let Some(reply) = flow.shared.dns.handle(&query, Transport::Tcp, health).await else {
            continue;
        };
        let Ok(reply_len) = u16::try_from(reply.len()) else {
            break;
        };
        if stream.write_all(&reply_len.to_be_bytes()).await.is_err()
            || stream.write_all(&reply).await.is_err()
        {
            break;
        }
    }
    let _ = stream.shutdown().await;
}
