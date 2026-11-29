//! Length-prefixed JSON frames on a browser's private control channel.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_FRAME: usize = 65536;

pub(super) async fn write(writer: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(io::Error::other("invalid browser control size"));
    }
    writer.write_u32(bytes.len() as u32).await?;
    writer.write_all(bytes).await?;
    writer.flush().await
}

pub(super) async fn read(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<serde_json::Value> {
    let bytes = read_bytes(reader).await?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

pub(super) async fn read_bytes(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let size = reader.read_u32().await? as usize;
    if size == 0 || size > MAX_FRAME {
        return Err(io::Error::other("invalid browser control size"));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).await?;
    Ok(bytes)
}
