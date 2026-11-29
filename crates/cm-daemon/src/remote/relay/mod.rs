//! The one WebSocket to the relay server that every phone shares: opening it, its frames, the
//! task that pumps it, and when to try again.

pub(crate) mod backoff;
pub(crate) mod connect;
pub(crate) mod frame;
pub(crate) mod pump;

pub(crate) use backoff::Backoff;
pub(crate) use connect::{ConnectError, Credentials, Direct, Transport, connect, relay_url};
pub(crate) use pump::{Heartbeat, Outgoing, SocketEvent, SocketHandle};
