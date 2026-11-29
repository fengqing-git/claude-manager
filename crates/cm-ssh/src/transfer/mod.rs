//! Copying and syncing files and folders between this computer and a machine reached
//! through commands (and SFTP when the machine is a server).

mod download;
pub(crate) mod file;
mod glob;
pub(crate) mod listing;
mod local_io;
mod machine;
mod pipe;
pub(crate) mod probe;
pub(crate) mod quote;
mod relay;
mod remote_path;
pub(crate) mod safe_fs;
pub(crate) mod sftp_tree;
mod stream;
mod sync;
mod sync_plan;
mod sync_sides;
mod tar_in;
mod tar_out;
mod tree;
mod upload;
mod verify;
mod windows;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

pub(crate) use self::glob::glob_matches;
use self::machine::Machine;
pub(crate) use self::pipe::command_failed;

use async_trait::async_trait;

use crate::connection::Connection;
use crate::error::Error;
use crate::process::Process;

/// Something that runs commands: a server connection, or the daemon's session into the
/// account's Linux.
#[async_trait]
pub trait Shell: Send + Sync {
    /// Starts `command` (a POSIX `sh` command line) without a terminal.
    async fn spawn(&self, command: &str) -> Result<Process, Error>;
}

#[async_trait]
impl Shell for Connection {
    async fn spawn(&self, command: &str) -> Result<Process, Error> {
        Connection::spawn(self, command, None).await
    }
}

pub enum Endpoint<'a> {
    /// A path on this computer (a shared folder) that the daemon has already checked: absolute
    /// and canonical, as no component may be a link (on Unix each one is opened without
    /// following links).
    Local(PathBuf),
    /// A path on a machine reached through commands: the account's Linux (`sftp: vec![]`)
    /// or the server (`sftp`: pooled connections for parallel SFTP). On a Windows server
    /// `C:\x`, `C:/x` and `/C:/x` all work.
    Machine {
        shell: &'a dyn Shell,
        sftp: Vec<Connection>,
        path: String,
    },
}

impl std::fmt::Debug for Endpoint<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(path) => formatter.debug_tuple("Local").field(path).finish(),
            Self::Machine { sftp, path, .. } => formatter
                .debug_struct("Machine")
                .field("sftp", &sftp.len())
                .field("path", path)
                .finish_non_exhaustive(),
        }
    }
}

/// Live counters a caller can read while a transfer runs.
#[derive(Debug, Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub files: AtomicU64,
    pub total_bytes: AtomicU64,
    pub total_files: AtomicU64,
}

#[derive(Debug, Clone)]
pub struct CopyOptions {
    /// Compare SHA-256 of source and destination afterwards.
    pub verify: bool,
    /// Compress tar streams when both sides have zstd or gzip.
    pub compress: bool,
    /// Concurrent streams (connections) for big files and folders, at most 4.
    pub parallel: usize,
    pub progress: Arc<Progress>,
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            verify: false,
            compress: false,
            parallel: 4,
            progress: Arc::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyReport {
    pub files: u64,
    pub directories: u64,
    pub bytes: u64,
    pub elapsed: Duration,
    /// `"sftp"`, `"tar"` or `"stream"`.
    pub method: &'static str,
}

/// Copies a file or folder. An existing folder at `destination` receives the source inside
/// it. Cancel by dropping the future: temporary `<name>.cm-part-<hex>` files are removed best
/// effort, and a destination file is never left half written.
pub async fn copy(
    source: Endpoint<'_>,
    destination: Endpoint<'_>,
    options: &CopyOptions,
) -> Result<CopyReport, Error> {
    let started = Instant::now();
    let mut report = match (source, destination) {
        (Endpoint::Local(source), Endpoint::Machine { shell, sftp, path }) => {
            upload::upload(source, machine(shell, sftp, path), options).await?
        }
        (Endpoint::Machine { shell, sftp, path }, Endpoint::Local(destination)) => {
            download::download(machine(shell, sftp, path), destination, options).await?
        }
        (
            Endpoint::Machine { shell, sftp, path },
            Endpoint::Machine {
                shell: to_shell,
                sftp: to_sftp,
                path: to_path,
            },
        ) => {
            relay::relay(
                machine(shell, sftp, path),
                machine(to_shell, to_sftp, to_path),
                options,
            )
            .await?
        }
        (Endpoint::Local(_), Endpoint::Local(_)) => {
            return Err(Error::unsupported("copying between two local paths"));
        }
    };
    report.elapsed = started.elapsed();
    Ok(report)
}

pub(crate) fn machine<'a>(
    shell: &'a dyn Shell,
    connections: Vec<Connection>,
    path: String,
) -> Machine<'a> {
    let is_windows = connections
        .first()
        .is_some_and(|connection| connection.platform() == crate::Platform::Windows);
    let path = if is_windows {
        windows::sftp_form(&path)
    } else {
        path
    };
    Machine {
        shell,
        connections,
        path,
        is_windows,
    }
}

#[derive(Debug, Clone)]
pub struct SyncOptions {
    /// Remove destination files the source does not have.
    pub delete: bool,
    /// Compare SHA-256 instead of size and modification time.
    pub checksum: bool,
    /// Glob patterns (`*`, `?`, `**`, trailing `/` for folders) relative to the roots.
    pub exclude: Vec<String>,
    /// Only plan: list what would change.
    pub dry_run: bool,
    pub parallel: usize,
    pub progress: Arc<Progress>,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            delete: false,
            checksum: false,
            exclude: Vec::new(),
            dry_run: false,
            parallel: 4,
            progress: Arc::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub copied: u64,
    pub deleted: u64,
    pub unchanged: u64,
    pub bytes: u64,
    pub elapsed: Duration,
    /// For a dry run: the planned changes (at most 200), e.g. `"copy a/b.txt"`.
    pub planned: Vec<String>,
}

/// Makes the destination folder match the source folder, transferring only what differs.
pub async fn sync(
    source: Endpoint<'_>,
    destination: Endpoint<'_>,
    options: &SyncOptions,
) -> Result<SyncReport, Error> {
    sync::sync(source, destination, options).await
}
