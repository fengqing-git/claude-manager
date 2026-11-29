//! Daily log files (seven kept), optional stderr output, and a live feed for `logs.tail`.

use std::io::{self, Write};
use std::path::Path;

use bytes::Bytes;
use thiserror::Error;
use tokio::sync::broadcast;
use tracing::level_filters::LevelFilter;
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{InitError, RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::{SubscriberInitExt, TryInitError};

const KEPT_FILES: usize = 7;
const FEED_CAPACITY: usize = 256;

/// Copies of formatted log lines, for clients following the log.
#[derive(Debug, Clone)]
pub struct LogFeed {
    sender: broadcast::Sender<Bytes>,
}

impl LogFeed {
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(FEED_CAPACITY);
        Self { sender }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Bytes> {
        self.sender.subscribe()
    }
}

impl Default for LogFeed {
    fn default() -> Self {
        Self::new()
    }
}

/// Flushes buffered log lines when dropped.
pub struct LoggingGuard {
    _worker: WorkerGuard,
}

#[derive(Debug, Error)]
pub enum LoggingError {
    #[error("could not open the log folder")]
    Files(#[from] InitError),
    #[error("could not install the logger")]
    Install(#[from] TryInitError),
}

/// Logs to `daemon.YYYY-MM-DD.log` in `log_dir` at the level given by `CM_LOG` (default
/// `info`), and also to stderr when `foreground` is set. Panics are logged too.
pub fn init(
    log_dir: &Path,
    foreground: bool,
    feed: &LogFeed,
) -> Result<LoggingGuard, LoggingError> {
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("daemon")
        .filename_suffix("log")
        .max_log_files(KEPT_FILES)
        .build(log_dir)?;
    let (file, worker) = tracing_appender::non_blocking(appender);
    let directives = cm_platform::env_override(cm_platform::EnvOverride::Log)
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .parse_lossy(directives);
    let file_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(Tee {
            file,
            feed: feed.clone(),
        });
    let stderr_layer = foreground.then(|| tracing_subscriber::fmt::layer().with_writer(io::stderr));
    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(stderr_layer)
        .try_init()?;
    log_panics();
    Ok(LoggingGuard { _worker: worker })
}

fn log_panics() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "the daemon panicked");
        default_hook(info);
    }));
}

/// Writes each formatted event to the log file and to the feed.
#[derive(Clone)]
struct Tee {
    file: NonBlocking,
    feed: LogFeed,
}

impl<'a> MakeWriter<'a> for Tee {
    type Writer = TeeWriter;

    fn make_writer(&'a self) -> TeeWriter {
        TeeWriter {
            file: self.file.clone(),
            feed: self.feed.clone(),
            event: Vec::new(),
        }
    }
}

/// One writer per event; the whole event goes to the feed when it is dropped.
struct TeeWriter {
    file: NonBlocking,
    feed: LogFeed,
    event: Vec<u8>,
}

impl Write for TeeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buf)?;
        if self.feed.sender.receiver_count() > 0 {
            self.event.extend_from_slice(&buf[..written]);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Drop for TeeWriter {
    fn drop(&mut self) {
        if !self.event.is_empty() {
            // Followers may have left in the meantime; nothing to do then.
            let _ = self
                .feed
                .sender
                .send(Bytes::from(std::mem::take(&mut self.event)));
        }
    }
}
