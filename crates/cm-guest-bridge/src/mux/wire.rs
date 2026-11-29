use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(super) const LIMIT: usize = 32 * 1024;
pub(super) const WINDOW: usize = 256 * 1024;
pub(super) const CHANNELS: usize = 32;
pub(super) const HELLO: u8 = 1;
pub(super) const OPEN: u8 = 2;
pub(super) const ACCEPT: u8 = 3;
pub(super) const DATA: u8 = 4;
pub(super) const CREDIT: u8 = 5;
pub(super) const EOF: u8 = 6;
pub(super) const CLOSE: u8 = 7;
const MAGIC: [u8; 4] = *b"CMB1";

pub(super) struct Frame {
    pub kind: u8,
    pub id: u32,
    pub data: Vec<u8>,
}
impl Frame {
    pub fn empty(kind: u8, id: u32) -> Self {
        Self {
            kind,
            id,
            data: Vec::new(),
        }
    }
}
pub(super) async fn read(io: &mut (impl AsyncRead + Unpin)) -> io::Result<Frame> {
    let mut header = [0; 13];
    io.read_exact(&mut header).await?;
    if header[..4] != MAGIC {
        return Err(protocol("invalid management frame"));
    }
    let kind = header[4];
    let id = u32::from_be_bytes(
        header[5..9]
            .try_into()
            .map_err(|_| protocol("invalid channel"))?,
    );
    let length = u32::from_be_bytes(
        header[9..13]
            .try_into()
            .map_err(|_| protocol("invalid length"))?,
    ) as usize;
    if length > LIMIT || !(HELLO..=CLOSE).contains(&kind) {
        return Err(protocol("management frame exceeds limits"));
    }
    let mut data = vec![0; length];
    io.read_exact(&mut data).await?;
    Ok(Frame { kind, id, data })
}
pub(super) async fn write(io: &mut (impl AsyncWrite + Unpin), frame: Frame) -> io::Result<()> {
    if frame.data.len() > LIMIT {
        return Err(protocol("management frame exceeds limits"));
    }
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&MAGIC);
    header.push(frame.kind);
    header.extend_from_slice(&frame.id.to_be_bytes());
    header.extend_from_slice(&(frame.data.len() as u32).to_be_bytes());
    io.write_all(&header).await?;
    io.write_all(&frame.data).await?;
    io.flush().await
}
pub(super) fn protocol(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
