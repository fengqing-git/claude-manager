use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use nix::sys::socket::{Shutdown, shutdown};
use nix::unistd::Uid;
use tokio::net::UnixListener;
pub use tokio::net::UnixStream as Stream;

pub struct Listener(UnixListener);
impl Listener {
    pub fn bind(path: &Path) -> io::Result<Self> {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self(listener))
    }
    pub async fn accept(&self) -> io::Result<Stream> {
        let (stream, _) = self.0.accept().await?;
        authenticate(&stream)?;
        Ok(stream)
    }
}

pub async fn connect(path: &Path) -> io::Result<Stream> {
    let stream = Stream::connect(path).await?;
    authenticate(&stream)?;
    Ok(stream)
}

/// Where another program connects to the listener at `path`, in this system's own terms: the
/// socket itself.
pub fn address(path: &Path) -> io::Result<String> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the endpoint's path is not Unicode",
        )
    })
}

/// Ends an accepted connection from outside whoever serves it. Until it is dropped the other
/// end does not notice that the connection was closed here, so it goes when the connection does.
pub struct Cutter(OwnedFd);

impl Cutter {
    pub fn of(accepted: &Stream) -> io::Result<Self> {
        accepted.as_fd().try_clone_to_owned().map(Self)
    }

    /// Ends both directions at once, for both ends.
    pub fn cut(&self) {
        // Fails only once the other end is gone already.
        let _ = shutdown(self.0.as_raw_fd(), Shutdown::Both);
    }
}

/// The process at the other end: for a client, the one that listens on the socket.
pub fn peer_process_id(stream: &Stream) -> io::Result<u32> {
    stream
        .peer_cred()?
        .pid()
        .and_then(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
        .ok_or_else(|| io::Error::other("the peer has no process id"))
}

fn authenticate(stream: &Stream) -> io::Result<()> {
    if stream.peer_cred()?.uid() != Uid::effective().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC peer belongs to another user",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn authenticates_both_ends_and_exchanges_frames() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ipc.sock");
        assert_eq!(address(&path).unwrap(), path.to_str().unwrap());
        let listener = Listener::bind(&path).unwrap();
        let mut client = connect(&path).await.unwrap();
        let mut server = listener.accept().await.unwrap();
        assert_eq!(peer_process_id(&client).unwrap(), std::process::id());
        client.write_all(b"hello").await.unwrap();
        let mut bytes = [0; 5];
        server.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"hello");
        server.write_all(b"world").await.unwrap();
        client.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"world");
    }

    #[tokio::test]
    async fn cutting_a_connection_ends_it_for_both_ends() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ipc.sock");
        assert_eq!(address(&path).unwrap(), path.to_str().unwrap());
        let listener = Listener::bind(&path).unwrap();
        let mut client = connect(&path).await.unwrap();
        let mut server = listener.accept().await.unwrap();
        let cutter = Cutter::of(&server).unwrap();
        // Whoever serves it is waiting to read, as a stream handler does.
        let serving = tokio::spawn(async move {
            let mut bytes = [0; 1];
            let read = server.read(&mut bytes).await;
            (read, server)
        });
        tokio::task::yield_now().await;
        cutter.cut();
        let (read, mut server) = serving.await.unwrap();
        assert_eq!(read.unwrap(), 0);
        assert!(server.write_all(b"late").await.is_err());
        let mut bytes = [0; 1];
        assert_eq!(client.read(&mut bytes).await.unwrap(), 0);
        // Cutting twice is harmless.
        cutter.cut();
    }
}
