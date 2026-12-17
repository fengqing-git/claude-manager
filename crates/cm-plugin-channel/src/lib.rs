//! The channel between Claude Manager's daemon and the process of one plugin: the plugin host
//! running a WebAssembly component, or a plugin that is a program of its own.
//!
//! The daemon starts the process with a pipe on each of its standard input (daemon to plugin)
//! and standard output (plugin to daemon); whatever the process writes to standard error goes
//! to the plugin's log. Nothing else is written to standard output. Both directions carry
//! [`Frame`]s: `u32` big-endian length, `u8` [`Tag`], then a JSON object of at most
//! [`MAX_FRAME_LEN`] bytes with the tag.
//!
//! 1. The plugin says [`Hello`]; the daemon answers with [`Welcome`] or closes the channel.
//! 2. The daemon invokes `lifecycle.start` ([`exports`]) and waits for its [`Reply`].
//! 3. The plugin [`Call`]s daemon methods and host services ([`host`]) by their public names
//!    and gets a [`CallResult`] for each; [`Subscribe`]s to events and gets an [`EventMessage`]
//!    for each, until either side sends [`Unsubscribe`]; writes [`LogLine`]s.
//! 4. To stop it, the daemon invokes `lifecycle.stop` and then closes the channel.
//!
//! The daemon checks every call and subscription against what the plugin was granted. Public
//! names and event names that start with [`OFFICIAL_PREFIX`], and the [`RESERVED_PERMISSIONS`]
//! they need, are only for native plugins of Claude Manager's own developer ([`official`]). The
//! [`EXTENSION_TAGS`] are kept for later versions.

mod error;
pub mod exports;
mod frame;
pub mod host;
mod message;
pub mod official;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use error::{ApiError, ErrorCode, ExportError, ExportErrorCode};
pub use frame::{EXTENSION_TAGS, Frame, FrameCodec, FrameError, MAX_FRAME_LEN, Tag};
pub use message::{
    Answer, Call, CallResult, EndReason, EventMessage, FromDaemon, FromPlugin, Hello, Invoke,
    LogLevel, LogLine, MessageError, PROTOCOL, PluginKind, Reply, Subscribe, Unsubscribe, Welcome,
};

/// Public names and event names that start with this are only for native plugins of Claude
/// Manager's own developer ([`official`]); anyone else's fail with `unavailable`.
pub const OFFICIAL_PREFIX: &str = "official.";

/// Permissions only native plugins of Claude Manager's own developer may have.
pub const RESERVED_PERMISSIONS: &[&str] = &[
    "sessions.host",
    "windows.linked",
    "ui.floating",
    "backend.token",
];

/// Permissions for the services of [`host`]; every plugin has `storage`.
pub const HOST_PERMISSIONS: &[&str] = &["network", "notify", "storage", "ui"];
