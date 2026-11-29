//! Userspace network gateway that forwards guest traffic only through a SOCKS5 proxy.
//!
//! Each guest NIC is attached to a [`NetStack`] as a [`FrameLink`]. Guest TCP is
//! terminated by smoltcp and relayed through SOCKS5 CONNECT; DNS is answered by a
//! proxy that queries resolvers over TCP through the same SOCKS5 proxy; SNTP is
//! served locally; everything else is refused. The network connections this crate opens
//! go to the configured proxy, and, only for accounts that turned on LAN access, from this
//! computer to private addresses the guest asked for. See `docs/netstack.md`.

mod addressing;
mod classify;
mod config;
mod dialer;
mod dns;
mod events;
mod flow;
mod health;
mod lan;
mod limiter;
mod link;
mod native;
mod packet;
mod policy;
mod prober;
mod runner;
mod shared;
mod sntp;
mod socks5;
mod stack;
mod stats;
#[cfg(test)]
mod testing;

pub use addressing::AttachError;
pub use config::{DnsConfig, Limits, LinkSpec, NetConfig, ProxyAuth, ProxyConfig, ProxyKind};
pub use events::{NetEvent, Proto, RejectReason, Rejection};
pub use flow::{FlowInfo, FlowState};
pub use health::ProxyHealth;
#[cfg(feature = "test-util")]
pub use lan::LanConnector;
pub use link::{Frame, FrameLink, FrameSink, FrameSource};
pub use native::{NativeError, NativeNetwork, NativeStream};
pub use socks5::{ConnectError, GuestReject, Rep, Socks5, Stage};
pub use stack::{LinkHandle, NetStack};
pub use stats::{N_REASONS, NetStats, Traffic};
