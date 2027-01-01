//! Client side of the daemon IPC: connect (starting the daemon when needed), handshake,
//! typed calls, events, and streams.
//!
//! Every failure is reported as an [`ApiError`](cm_proto::ApiError); a lost connection is
//! [`ErrorCode::Disconnected`](cm_proto::ErrorCode::Disconnected).

mod chat;
mod client;
mod desktop;
mod establish;
mod held;
mod left_out;
mod linked;
mod options;
mod recovery;
mod replacement;
mod stream;
mod wire;

pub use chat::{ChatWatch, ChatWatchItem, watch_chat};
pub use client::{Client, EventStream};
/// What the desktop shell shows and stops when the background service does not answer.
pub use cm_platform::{DaemonProcess, Paths, Refusal, os_version};
/// For the command line tool and the desktop shell, which depend on this crate only: every
/// `CM_*` setting is read through `env_override`, and the home folder comes from the user
/// database.
pub use cm_platform::{
    EnvOverride, env_override, is_remote_daemon, user_home_dir, warn_about_ignored_overrides,
};
pub use desktop::{DesktopEvent, DesktopTunnel, open_desktop_app};
pub use held::{HeldEvent, HeldSession, attach_chat_host, start_held};
pub use linked::{HeldLinkedWindow, take_linked_window};
pub use options::{ConnectOptions, Replace};
pub use recovery::{find_daemon, restart_daemon};
pub use stream::{
    LogTail, Session, SessionControl, SessionEvent, SshTunnel, attach, attach_ssh_terminal,
    connect_ssh, connect_task_tools, tail_logs,
};
