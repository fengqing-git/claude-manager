//! A virtio-fs device served over vhost-user, for QEMU on macOS.
//!
//! Everything the guest sends is untrusted. It reaches the host file system only through
//! single-name, no-follow operations below the shared roots.
#![cfg(unix)]

pub mod fuse;
mod transport;
pub mod tree;
pub mod vhost_user;
mod virtio;

pub use transport::{Handler, ReplyBody, RequestBody};
