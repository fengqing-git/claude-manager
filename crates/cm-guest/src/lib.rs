//! SSH access to guests: sessions, login URL interception, and mount planning.

pub mod assets;
mod client;
mod error;
mod excerpt;
pub mod keys;
pub mod mounts;
pub mod osc;
mod quote;
mod read_ahead;
mod run;
mod session;
mod status;

pub use client::{DisconnectReason, GuestAuth, GuestClient};
pub use error::GuestError;
pub use excerpt::{MAX_EXCERPT_CHARS, excerpt};
pub use osc::{ClipboardWrite, MAX_CLIPBOARD_TEXT};
pub use quote::quote;
pub use run::{LineCallback, Output, OutputStream, RunOpts};
pub use russh::Sig as Signal;
pub use session::{Pty, SESSION_LAUNCHER, Session, SessionEvent, SessionInput, SessionRequest};
pub use status::ExitStatus;

#[cfg(all(test, unix))]
mod session_sync_tests;

#[cfg(all(test, unix))]
mod conversations_migrate_tests;

#[cfg(all(test, unix))]
mod session_history_tests;

#[cfg(all(test, unix))]
mod session_mount_statx_tests;

#[cfg(all(test, unix))]
mod open_url_tests;
