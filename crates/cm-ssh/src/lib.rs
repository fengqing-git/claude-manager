//! SSH client for the servers the user registers in Claude Manager: connecting (directly,
//! through a SOCKS5 proxy or jump hosts), signing in, commands, terminals, port forwards and
//! fast file transfer. Built for throughput: pooled connections, large windows, pipelined
//! SFTP, parallel channels and tar streams. See `docs/ssh-servers.md`.

mod authorized_keys;
mod connect;
mod connection;
mod error;
mod exec;
pub mod import;
mod keys;
mod load;
mod platform;
mod pool;
pub mod powershell;
mod process;
mod route;
pub mod sftp;
#[cfg(feature = "test-support")]
pub mod test_server;
pub mod transfer;

pub use russh::keys::PrivateKey;

pub use crate::authorized_keys::install_public_key;
#[cfg(feature = "test-support")]
pub use crate::authorized_keys::install_public_key_on_windows_into;
pub use crate::connection::{ChannelStream, Connection, ServerInfo};
pub use crate::error::Error;
pub use crate::exec::{ExecOutput, ExecRequest};
pub use crate::keys::{
    HostKey, decode_private_key, encode_private_key, generate_ed25519, is_encrypted_private_key,
    key_algorithm, key_fingerprint, public_key_line,
};
pub use crate::platform::Platform;
pub use crate::pool::{Pool, PoolOptions};
pub use crate::process::{Exit, Process, ProcessCommand, ProcessEvent, ProcessInput, Pty};
pub use crate::route::{ConnectOptions, Credentials, Hop, HostKeyCheck, Route, Transport};
pub use crate::sftp::Sftp;
pub use crate::transfer::{
    CopyOptions, CopyReport, Endpoint, Progress, Shell, SyncOptions, SyncReport, copy, sync,
};
