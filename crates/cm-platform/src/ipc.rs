//! Local IPC with an authenticated peer belonging to the current OS user.

#[cfg(unix)]
#[path = "ipc/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "ipc/windows.rs"]
mod platform;

pub use platform::{Listener, Stream, connect, peer_process_id};
