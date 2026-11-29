use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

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
}
