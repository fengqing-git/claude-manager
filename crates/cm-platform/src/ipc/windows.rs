use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::windows::named_pipe::{self, PipeListener};
use crate::windows::security::current_sid;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer};
use windows_sys::Win32::System::Pipes::DisconnectNamedPipe;

pub struct Listener(PipeListener);

impl Listener {
    pub fn bind(path: &Path) -> io::Result<Self> {
        PipeListener::bind(&pipe_name(path)?).map(Self)
    }
    pub async fn accept(&self) -> io::Result<Stream> {
        self.0.accept().await.map(Stream::Server)
    }
}

pub async fn connect(path: &Path) -> io::Result<Stream> {
    named_pipe::connect(&pipe_name(path)?).map(Stream::Client)
}

/// Where another program connects to the listener at `path`, in this system's own terms: the
/// pipe's whole name.
pub fn address(path: &Path) -> io::Result<String> {
    pipe_name(path)
}

/// Ends an accepted connection from outside whoever serves it. Until it is dropped the pipe's
/// instance stays, so it goes when the connection does.
pub struct Cutter(OwnedHandle);

impl Cutter {
    pub fn of(accepted: &Stream) -> io::Result<Self> {
        match accepted {
            Stream::Server(pipe) => pipe.as_handle().try_clone_to_owned().map(Self),
            Stream::Client(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "only the end that accepted a connection cuts it",
            )),
        }
    }

    /// Ends both directions at once, for both ends.
    #[allow(unsafe_code)]
    pub fn cut(&self) {
        // SAFETY: the duplicated handle of the pipe's server end is live for the call. It fails
        // only once the other end is gone already.
        unsafe { DisconnectNamedPipe(self.0.as_raw_handle()) };
    }
}

fn pipe_name(path: &Path) -> io::Result<String> {
    use std::os::windows::ffi::OsStrExt;
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC endpoint must be absolute",
        ));
    }
    let mut digest = Sha256::new();
    digest.update(current_sid()?.as_bytes());
    for unit in path.as_os_str().encode_wide() {
        digest.update(unit.to_le_bytes());
    }
    let hash: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!(r"\\.\pipe\claude-manager-{hash}"))
}

/// The process at the other end: for a client, the one that serves the pipe.
pub fn peer_process_id(stream: &Stream) -> io::Result<u32> {
    match stream {
        Stream::Client(pipe) => named_pipe::server_process_id(pipe),
        Stream::Server(pipe) => named_pipe::client_process_id(pipe),
    }
}

pub enum Stream {
    Client(NamedPipeClient),
    Server(NamedPipeServer),
}
impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Server(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_write(cx, data),
            Self::Server(stream) => Pin::new(stream).poll_write(cx, data),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_flush(cx),
            Self::Server(stream) => Pin::new(stream).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Server(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use tokio::net::windows::named_pipe::ClientOptions;

    use super::*;
    #[tokio::test]
    async fn private_pipe_round_trip_and_exclusive_first_instance() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon");
        let server = Listener::bind(&path).unwrap();
        assert!(Listener::bind(&path).is_err());
        let mut client = connect(&path).await.unwrap();
        let mut accepted = server.accept().await.unwrap();
        assert_eq!(peer_process_id(&client).unwrap(), std::process::id());
        client.write_all(b"hello").await.unwrap();
        let mut data = [0; 5];
        accepted.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"hello");
    }
    #[tokio::test]
    async fn cutting_a_connection_ends_it_for_both_ends() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("g0a1b2c");
        let listener = Listener::bind(&path).unwrap();
        // A program that knows only the name opens it the same way.
        let mut client = ClientOptions::new().open(address(&path).unwrap()).unwrap();
        let mut server = listener.accept().await.unwrap();
        let cutter = Cutter::of(&server).unwrap();
        let serving = tokio::spawn(async move {
            let mut bytes = [0; 1];
            let read = server.read(&mut bytes).await;
            (read, server)
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        cutter.cut();
        let waited = std::time::Duration::from_secs(5);
        let (read, mut server) = tokio::time::timeout(waited, serving)
            .await
            .expect("the server's read ended")
            .unwrap();
        assert!(read.is_err() || read.is_ok_and(|read| read == 0));
        assert!(server.write_all(b"late").await.is_err());
        let mut bytes = [0; 1];
        let read = tokio::time::timeout(waited, client.read(&mut bytes))
            .await
            .expect("the client's read ended");
        assert!(read.is_err() || read.is_ok_and(|read| read == 0));
        cutter.cut();
        // Nothing of the endpoint is left once its listener and connections are gone.
        drop((cutter, server, client, listener));
        let error = ClientOptions::new()
            .open(address(&path).unwrap())
            .expect_err("the pipe is gone");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
    #[tokio::test]
    async fn denies_an_anonymous_local_client() {
        use windows_sys::Win32::Security::{ImpersonateAnonymousToken, RevertToSelf};
        use windows_sys::Win32::System::Threading::GetCurrentThread;
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                // SAFETY: this guard stays on the same dedicated thread without awaiting.
                if unsafe { RevertToSelf() } == 0 {
                    std::process::abort();
                }
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let endpoint = directory.path().join("private");
        let _listener = Listener::bind(&endpoint).unwrap();
        let name = pipe_name(&endpoint).unwrap();
        let runtime = tokio::runtime::Handle::current();
        let error = std::thread::spawn(move || {
            let _entered = runtime.enter();
            // SAFETY: only this dedicated test thread changes identity; the guard reverts it.
            assert_ne!(unsafe { ImpersonateAnonymousToken(GetCurrentThread()) }, 0);
            let _revert = Revert;
            match ClientOptions::new().open(name) {
                Ok(_) => panic!("an anonymous client opened the private pipe"),
                Err(error) => error,
            }
        })
        .join()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn endpoints_are_profile_specific_and_not_remote() {
        assert!(pipe_name(Path::new("relative")).is_err());
        let dir = tempfile::tempdir().unwrap();
        assert_ne!(
            pipe_name(&dir.path().join("a")).unwrap(),
            pipe_name(&dir.path().join("b")).unwrap()
        );
        assert!(
            pipe_name(&dir.path().join("a"))
                .unwrap()
                .starts_with(r"\\.\pipe\")
        );
    }
}
