//! Where a session's bytes come from and go to: the daemon's `desktop.open` stream, or in
//! development a Unix socket that carries the display program's byte stream itself
//! (`CM_DESKTOP_DEV_SOCKET`, served by `e2e desktop-serve`, which also unlocks the keyring).

use std::time::Duration;

use bytes::Bytes;
use cm_client::{ConnectOptions, DesktopEvent, DesktopTunnel, SessionControl};
use cm_proto::{ApiError, BootPhase, DesktopInstallProgress, ExitStatus};

use super::status::AppKey;

/// How long saying goodbye may take.
const CLOSE_WAIT: Duration = Duration::from_secs(3);

pub(super) enum Arrival {
    Progress(BootPhase),
    Installing(DesktopInstallProgress),
    /// Claude Desktop runs; bytes follow.
    Ready,
    /// A link for the app, unchecked: for Claude Desktop, a sign-in in the account's browser
    /// returning; for Google Chrome, a web page to open.
    OpenUri(String),
    /// A web page a program in Linux asked for, not the person.
    GuestUri(String),
    Bytes(Bytes),
    /// The session ended. Last.
    Exit(Option<ExitStatus>),
    /// The stream failed. Last.
    Failed(ApiError),
}

pub(super) enum Reader {
    Daemon(DesktopTunnel),
    #[cfg(unix)]
    Socket(socket::Reader),
}

pub(super) enum Writer {
    Daemon(SessionControl),
    #[cfg(unix)]
    Socket(socket::Writer),
}

/// Opens the account's session. Refusals before anything starts, such as an unknown account,
/// come back here.
pub(super) async fn open(
    options: &ConnectOptions,
    key: AppKey,
) -> Result<(Reader, Writer), ApiError> {
    if let Some(path) = cm_client::env_override(cm_client::EnvOverride::DesktopDevSocket)
        .filter(|path| !path.is_empty())
    {
        return dev_socket(path.into()).await;
    }
    let tunnel = cm_client::open_desktop_app(options, &key.instance.to_string(), key.app).await?;
    let writer = Writer::Daemon(tunnel.control());
    Ok((Reader::Daemon(tunnel), writer))
}

#[cfg(unix)]
async fn dev_socket(path: std::path::PathBuf) -> Result<(Reader, Writer), ApiError> {
    tracing::info!("the desktop session uses the development socket");
    socket::connect(&path).await
}

#[cfg(not(unix))]
async fn dev_socket(_: std::path::PathBuf) -> Result<(Reader, Writer), ApiError> {
    Err(ApiError::invalid_request(
        "CM_DESKTOP_DEV_SOCKET needs a Unix socket, which this build does not use",
    ))
}

impl Reader {
    /// The next arrival; empty output (the display program's diagnostics) is skipped.
    pub(super) async fn next(&mut self) -> Arrival {
        match self {
            Self::Daemon(tunnel) => loop {
                let arrival = match tunnel.next_event().await {
                    Some(DesktopEvent::Bytes(bytes)) if bytes.is_empty() => continue,
                    Some(DesktopEvent::Bytes(bytes)) => Arrival::Bytes(bytes),
                    Some(DesktopEvent::Progress(phase)) => Arrival::Progress(phase),
                    Some(DesktopEvent::Installing(progress)) => Arrival::Installing(progress),
                    Some(DesktopEvent::Ready) => Arrival::Ready,
                    Some(DesktopEvent::OpenUri(url)) => Arrival::OpenUri(url),
                    Some(DesktopEvent::GuestUri(url)) => Arrival::GuestUri(url),
                    Some(DesktopEvent::Exit(status)) => Arrival::Exit(Some(status)),
                    Some(DesktopEvent::Failed(error)) => Arrival::Failed(error),
                    None => Arrival::Failed(ApiError::disconnected()),
                };
                return arrival;
            },
            #[cfg(unix)]
            Self::Socket(reader) => reader.next().await,
        }
    }
}

impl Writer {
    pub(super) async fn send(&mut self, bytes: Vec<u8>) -> Result<(), ApiError> {
        match self {
            Self::Daemon(control) => control.send_input(Bytes::from(bytes)).await,
            #[cfg(unix)]
            Self::Socket(writer) => writer.send(&bytes).await,
        }
    }

    /// Ends the session: Linux sees its input end and stops Claude Desktop.
    pub(super) async fn close(&mut self) {
        let closed = async {
            match self {
                Self::Daemon(control) => {
                    let _ = control.close().await;
                }
                #[cfg(unix)]
                Self::Socket(writer) => writer.close().await,
            }
        };
        let _ = tokio::time::timeout(CLOSE_WAIT, closed).await;
    }
}

#[cfg(unix)]
mod socket {
    use std::path::Path;

    use bytes::BytesMut;
    use cm_proto::ApiError;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;
    use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

    use super::Arrival;

    const READ_CHUNK: usize = 256 << 10;

    pub(in crate::desktop) struct Reader {
        stream: OwnedReadHalf,
        buffer: BytesMut,
        is_ready: bool,
    }

    pub(in crate::desktop) struct Writer(OwnedWriteHalf);

    pub(super) async fn connect(path: &Path) -> Result<(super::Reader, super::Writer), ApiError> {
        let stream = UnixStream::connect(path).await.map_err(|error| {
            ApiError::internal(format!(
                "could not reach the development desktop socket: {error}"
            ))
        })?;
        let (read, write) = stream.into_split();
        let reader = Reader {
            stream: read,
            buffer: BytesMut::new(),
            is_ready: false,
        };
        Ok((
            super::Reader::Socket(reader),
            super::Writer::Socket(Writer(write)),
        ))
    }

    impl Reader {
        pub(super) async fn next(&mut self) -> Arrival {
            // Claude Desktop already runs at the other end.
            if !self.is_ready {
                self.is_ready = true;
                return Arrival::Ready;
            }
            self.buffer.reserve(READ_CHUNK);
            match self.stream.read_buf(&mut self.buffer).await {
                Ok(0) => Arrival::Exit(None),
                Ok(_) => Arrival::Bytes(self.buffer.split().freeze()),
                Err(error) => Arrival::Failed(ApiError::internal(format!(
                    "the development desktop socket failed: {error}"
                ))),
            }
        }
    }

    impl Writer {
        pub(super) async fn send(&mut self, bytes: &[u8]) -> Result<(), ApiError> {
            self.0.write_all(bytes).await.map_err(|error| {
                ApiError::internal(format!(
                    "could not write to the development desktop socket: {error}"
                ))
            })
        }

        pub(super) async fn close(&mut self) {
            let _ = self.0.shutdown().await;
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;

    use super::*;

    #[tokio::test]
    async fn carries_the_raw_byte_stream_of_a_socket_both_ways() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("d.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (connected, accepted) = tokio::join!(socket::connect(&path), listener.accept());
        let (mut reader, mut writer) = connected.unwrap();
        let (mut peer, _) = accepted.unwrap();
        assert!(matches!(reader.next().await, Arrival::Ready));
        peer.write_all(b"from linux").await.unwrap();
        let Arrival::Bytes(bytes) = reader.next().await else {
            panic!("expected bytes");
        };
        assert_eq!(&bytes[..], b"from linux");
        writer.send(b"to linux".to_vec()).await.unwrap();
        writer.close().await;
        let mut received = Vec::new();
        peer.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, b"to linux");
        drop(peer);
        assert!(matches!(reader.next().await, Arrival::Exit(None)));
    }
}
