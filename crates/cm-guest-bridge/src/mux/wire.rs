use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(super) const LIMIT: usize = 32 * 1024;
pub(super) const HEADER: usize = 13;
/// Largest payload that still fits one virtio-serial port write together with its header.
pub(super) const SEND_LIMIT: usize = PORT_WRITE - HEADER;
/// Linux virtio_console accepts at most this many bytes per write to a port.
pub(super) const PORT_WRITE: usize = 32 * 1024;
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
#[cfg(test)]
pub(super) async fn write(io: &mut (impl AsyncWrite + Unpin), frame: Frame) -> io::Result<()> {
    if frame.data.len() > LIMIT {
        return Err(protocol("management frame exceeds limits"));
    }
    let mut bytes = Vec::with_capacity(HEADER + frame.data.len());
    encode(&mut bytes, &frame);
    io.write_all(&bytes).await?;
    io.flush().await
}
/// Appends the frame's header and payload to `out`.
pub(super) fn encode(out: &mut Vec<u8>, frame: &Frame) {
    out.extend_from_slice(&MAGIC);
    out.push(frame.kind);
    out.extend_from_slice(&frame.id.to_be_bytes());
    out.extend_from_slice(&(frame.data.len() as u32).to_be_bytes());
    out.extend_from_slice(&frame.data);
}
/// Writes already queued frames as few times as possible, each write at most `PORT_WRITE`
/// bytes and never waiting for more frames. `next` supplies frames that are ready right now.
pub(super) async fn write_batch(
    io: &mut (impl AsyncWrite + Unpin),
    first: Frame,
    carry: &mut Option<Frame>,
    mut next: impl FnMut() -> Option<Frame>,
) -> io::Result<()> {
    if first.data.len() > LIMIT {
        return Err(protocol("management frame exceeds limits"));
    }
    let mut bytes = Vec::with_capacity(HEADER + first.data.len());
    encode(&mut bytes, &first);
    while let Some(frame) = next() {
        if frame.data.len() > LIMIT {
            return Err(protocol("management frame exceeds limits"));
        }
        if bytes.len() + HEADER + frame.data.len() > PORT_WRITE {
            *carry = Some(frame);
            break;
        }
        encode(&mut bytes, &frame);
    }
    io.write_all(&bytes).await?;
    io.flush().await
}
pub(super) fn protocol(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
