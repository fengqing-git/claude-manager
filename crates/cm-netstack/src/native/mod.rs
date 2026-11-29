mod dns;
mod lan;
mod stream;

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::AtomicU16;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::events::{Proto, RejectReason};
use crate::policy::{is_blocked_ip, is_blocked_tcp, is_lan_ip};
use crate::shared::Shared;
use crate::socks5::ConnectError;

pub use stream::NativeStream;
use stream::Route;

#[derive(Debug, thiserror::Error)]
pub enum NativeError {
    #[error("the native network channel is closed")]
    Closed,
    #[error("the account's proxy changed")]
    Reset,
    #[error("the native network destination is prohibited")]
    Rejected,
    /// A private address the account could reach once its LAN access is turned on.
    #[error("the account's LAN access is off")]
    LanOff,
    #[error("this computer could not connect to the LAN destination")]
    Lan(#[source] std::io::Error),
    #[error("the account's network limit was reached")]
    Limit,
    #[error("the account has no usable proxy")]
    Unavailable,
    #[error("the native network host is invalid")]
    InvalidHost,
    #[error("the proxy connection failed")]
    Proxy(#[source] ConnectError),
    #[error("the native proxy stream could not be configured")]
    Configure(#[source] std::io::Error),
    #[error("the proxy DNS response could not be encoded or decoded")]
    Dns(#[source] hickory_proto::ProtoError),
    #[error("the proxy DNS response is malformed")]
    DnsDecode(#[source] hickory_proto::serialize::binary::DecodeError),
}

/// One native IPC session. Closing it leaves the account's other links intact.
#[derive(Clone)]
pub struct NativeNetwork {
    inner: Arc<Session>,
}

struct Session {
    shared: Arc<Shared>,
    cancelled: CancellationToken,
    tasks: TaskTracker,
    next_query: AtomicU16,
    registration: parking_lot::Mutex<()>,
}

impl std::fmt::Debug for NativeNetwork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeNetwork")
            .field("closed", &self.inner.cancelled.is_cancelled())
            .finish_non_exhaustive()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancelled.cancel();
    }
}

impl NativeNetwork {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        Self {
            inner: Arc::new(Session {
                cancelled: shared.token.child_token(),
                shared,
                tasks: TaskTracker::new(),
                next_query: AtomicU16::new(1),
                registration: parking_lot::Mutex::new(()),
            }),
        }
    }

    pub async fn cancelled(&self) {
        self.inner.cancelled.cancelled().await;
    }

    /// Cancels this IPC session's pending operations and drains its proxy streams.
    pub async fn close(&self) {
        self.cancel();
        self.inner.tasks.wait().await;
    }

    pub fn cancel(&self) {
        let _registration = self.inner.registration.lock();
        self.inner.cancelled.cancel();
        self.inner.tasks.close();
    }

    pub async fn resolve_ipv4(&self, host: &str) -> Result<Vec<Ipv4Addr>, NativeError> {
        self.inner
            .shared
            .runners
            .track_future(
                self.inner
                    .tasks
                    .track_future(dns::resolve(&self.inner, host)),
            )
            .await
    }

    pub async fn connect(&self, destination: SocketAddrV4) -> Result<NativeStream, NativeError> {
        self.inner
            .shared
            .runners
            .track_future(
                self.inner
                    .tasks
                    .track_future(self.connect_inner(destination)),
            )
            .await
    }

    async fn connect_inner(&self, destination: SocketAddrV4) -> Result<NativeStream, NativeError> {
        let shared = &self.inner.shared;
        if destination.port() != 0
            && let Some(generation) = shared.lan.admits(*destination.ip())
        {
            return lan::connect(&self.inner, destination, generation).await;
        }
        if is_blocked_tcp(destination) {
            self.rejected(destination, RejectReason::Blocked);
            return Err(if destination.port() != 0 && is_lan_ip(*destination.ip()) {
                NativeError::LanOff
            } else {
                NativeError::Rejected
            });
        }
        let (dialer, mut epoch, expected) = self.route()?;
        let slot = shared.flow_limit.try_acquire().ok_or_else(|| {
            self.rejected(destination, RejectReason::FlowLimit);
            NativeError::Limit
        })?;
        let permit = Arc::clone(&shared.connect_permits)
            .try_acquire_owned()
            .map_err(|_| NativeError::Limit)?;
        let result = tokio::select! {
            biased;
            () = self.inner.cancelled.cancelled() => return Err(NativeError::Closed),
            changed = epoch.changed() => {
                let _ = changed;
                return Err(NativeError::Reset);
            }
            result = dialer.connect(destination) => result,
        };
        drop(permit);
        let socket = result.map_err(|error| {
            self.rejected(destination, error.reject_reason());
            NativeError::Proxy(error)
        })?;
        socket2::SockRef::from(&socket)
            .set_linger(Some(std::time::Duration::ZERO))
            .map_err(NativeError::Configure)?;
        let _registration = self.inner.registration.lock();
        if self.inner.cancelled.is_cancelled() {
            return Err(NativeError::Closed);
        }
        if *epoch.borrow() != expected {
            return Err(NativeError::Reset);
        }
        Ok(stream::start(
            &self.inner,
            socket,
            Route::Proxy { epoch, expected },
            slot,
        ))
    }

    fn route(
        &self,
    ) -> Result<(Arc<crate::dialer::Dialer>, watch::Receiver<u64>, u64), NativeError> {
        route(&self.inner)
    }

    fn rejected(&self, destination: SocketAddrV4, reason: RejectReason) {
        rejected(&self.inner, destination, reason);
    }
}

fn rejected(session: &Session, destination: SocketAddrV4, reason: RejectReason) {
    session.shared.stats.connect_failed(reason);
    session
        .shared
        .events
        .rejected("browser", destination, Proto::Tcp, reason);
}

/// Whether the browser may connect to every one of `addresses`: private ones only while the
/// account's LAN access is on, other blocked space never.
fn admit(shared: &Shared, addresses: &[Ipv4Addr]) -> Result<(), NativeError> {
    let mut lan_off = false;
    for &ip in addresses {
        if shared.lan.admits(ip).is_some() {
            continue;
        }
        if is_lan_ip(ip) {
            lan_off = true;
        } else if is_blocked_ip(ip) {
            return Err(NativeError::Rejected);
        }
    }
    if lan_off {
        Err(NativeError::LanOff)
    } else {
        Ok(())
    }
}

fn route(
    session: &Session,
) -> Result<(Arc<crate::dialer::Dialer>, watch::Receiver<u64>, u64), NativeError> {
    if session.cancelled.is_cancelled() {
        return Err(NativeError::Closed);
    }
    let dialer = session.shared.dialer();
    if !dialer.has_upstream() || !session.shared.health.current().accepts_new_connections() {
        return Err(NativeError::Unavailable);
    }
    let mut epoch = session.shared.subscribe_epoch();
    let expected = dialer.epoch();
    if *epoch.borrow_and_update() != expected {
        return Err(NativeError::Reset);
    }
    Ok((dialer, epoch, expected))
}
