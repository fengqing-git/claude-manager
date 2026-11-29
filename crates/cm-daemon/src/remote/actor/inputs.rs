//! Waiting on inputs that may not exist: a socket, sleep notifications, sign-in changes, a
//! deadline.

use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::Instant;

use super::Socket;
use crate::remote::power::PowerSignal;
use crate::remote::relay::SocketEvent;

pub(super) async fn next_socket_event(socket: &mut Option<Socket>) -> Option<SocketEvent> {
    match socket {
        Some(socket) => socket.incoming.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn next_power_signal(
    events: &mut Option<mpsc::Receiver<PowerSignal>>,
) -> Option<PowerSignal> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn changed(
    changes: &mut Option<watch::Receiver<u64>>,
) -> Result<(), watch::error::RecvError> {
    match changes {
        Some(changes) => changes.changed().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

pub(super) async fn next_chat_change(
    changes: &mut Option<broadcast::Receiver<crate::remote::api::ChatChange>>,
) -> Result<crate::remote::api::ChatChange, broadcast::error::RecvError> {
    match changes {
        Some(changes) => changes.recv().await,
        None => std::future::pending().await,
    }
}
