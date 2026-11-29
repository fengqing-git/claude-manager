//! The browser's way to a private address while the account allows LAN access: this
//! computer connects itself, as it does for the guest, and the proxy never sees it.

use std::io;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::timeout;

use super::stream::{self, Route};
use super::{NativeError, NativeStream, Session, rejected};
use crate::events::RejectReason;
use crate::lan;

pub(super) async fn connect(
    session: &Session,
    destination: SocketAddrV4,
    generation: u64,
) -> Result<NativeStream, NativeError> {
    let shared = &session.shared;
    if session.cancelled.is_cancelled() {
        return Err(NativeError::Closed);
    }
    let mut switch = shared.lan.subscribe();
    if switch.borrow_and_update().generation != generation {
        return Err(NativeError::Reset);
    }
    if !shared.lan.take_budget() {
        rejected(session, destination, RejectReason::LanRateLimit);
        return Err(NativeError::Limit);
    }
    let Some(lan_slot) = shared.lan.tcp_slot() else {
        rejected(session, destination, RejectReason::FlowLimit);
        return Err(NativeError::Limit);
    };
    let Some(flow_slot) = shared.flow_limit.try_acquire() else {
        rejected(session, destination, RejectReason::FlowLimit);
        return Err(NativeError::Limit);
    };
    shared.stats.lan_tcp_total.inc();
    let connector = shared.lan.connector();
    let permits = Arc::clone(&shared.lan.connect_permits);
    let connected = tokio::select! {
        biased;
        () = session.cancelled.cancelled() => return Err(NativeError::Closed),
        changed = switch.changed() => {
            let _ = changed;
            return Err(NativeError::Reset);
        }
        connected = async {
            // The semaphore is never closed, so this always yields a permit.
            let _permit = permits.acquire_owned().await;
            timeout(lan::CONNECT_TIMEOUT, connector.tcp(destination)).await
        } => connected,
    };
    let socket = match connected {
        Ok(Ok(socket)) => socket,
        Ok(Err(error)) => {
            tracing::debug!(dst = %destination, %error, "browser LAN connect failed");
            rejected(session, destination, lan::connect_failure(&error).1);
            return Err(NativeError::Lan(error));
        }
        Err(_) => {
            rejected(session, destination, RejectReason::HostUnreachable);
            return Err(NativeError::Lan(io::ErrorKind::TimedOut.into()));
        }
    };
    socket2::SockRef::from(&socket)
        .set_linger(Some(Duration::ZERO))
        .map_err(NativeError::Configure)?;
    let _registration = session.registration.lock();
    if session.cancelled.is_cancelled() {
        return Err(NativeError::Closed);
    }
    if switch.borrow().generation != generation {
        return Err(NativeError::Reset);
    }
    Ok(stream::start(
        session,
        socket,
        Route::Lan { switch, generation },
        (flow_slot, lan_slot),
    ))
}
