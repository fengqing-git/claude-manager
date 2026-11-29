//! SFTP v3 over the VM-private serial stream, with a per-VM revocable root table.
mod codec;
mod hidden;
mod operations;
mod platform;
mod roots;
mod session;
mod view;
pub use roots::{SharedDirectory, SharedRoots};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
pub use view::ConversationView;

pub async fn serve(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    roots: Arc<SharedRoots>,
) -> io::Result<()> {
    let first = read(&mut stream).await?;
    if first.len() != 5 || first[0] != 1 || first[1..] != 3u32.to_be_bytes() {
        return Err(codec::bad());
    }
    let mut version = vec![2];
    version.extend_from_slice(&3u32.to_be_bytes());
    for (name, value) in [
        ("posix-rename@openssh.com", "1"),
        ("fsync@openssh.com", "1"),
    ] {
        codec::string(&mut version, name.as_bytes());
        codec::string(&mut version, value.as_bytes());
    }
    write(&mut stream, &version).await?;
    let session = Arc::new(Mutex::new(session::Session::new(roots)));
    loop {
        let bytes = read(&mut stream).await?;
        let state = session.clone();
        let result = tokio::task::spawn_blocking(move || {
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .request(&bytes)
        })
        .await
        .map_err(io::Error::other)??;
        write(&mut stream, &result).await?;
    }
}
async fn read(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = stream.read_u32().await? as usize;
    if !(1..=codec::LIMIT).contains(&length) {
        return Err(codec::bad());
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await?;
    Ok(bytes)
}
async fn write(stream: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > codec::LIMIT {
        return Err(codec::bad());
    }
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(bytes).await?;
    stream.flush().await
}
