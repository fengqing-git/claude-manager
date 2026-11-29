//! Bounded VM management streams; the guest network is never used for this channel.
#[cfg(all(feature = "guest", target_os = "linux"))]
pub mod guest;
pub mod mux;
#[cfg(feature = "host")]
pub mod sftp;
