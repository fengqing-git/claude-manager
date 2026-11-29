//! Bridges between blocking file work (on `spawn_blocking` threads) and async channels,
//! positioned reads and writes, and temporary names.

use std::fs::File;
use std::io::{self, Read, Write};

use bytes::{Buf, Bytes, BytesMut};
use tokio::sync::mpsc;

/// Chunk size for streams between threads and channels.
pub(crate) const CHUNK: usize = 256 * 1024;

/// `<name>.cm-part-<16 hex>`, kept within the 255-byte name limit.
pub(crate) fn temp_name(name: &str) -> String {
    let mut bytes = [0u8; 8];
    let random = match getrandom::fill(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        Err(_) => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos() as u64);
            nanos ^ u64::from(std::process::id())
        }
    };
    let mut end = name.len().min(200);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}.cm-part-{random:016x}", &name[..end])
}

pub(crate) fn is_temp_name(name: &str) -> bool {
    name.rsplit_once(".cm-part-")
        .is_some_and(|(_, hex)| hex.len() == 16 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Reads exactly `buffer.len()` bytes at `offset`.
pub(crate) fn read_exact_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(file, buffer, offset)
    }
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < buffer.len() {
            let read = std::os::windows::fs::FileExt::seek_read(
                file,
                &mut buffer[done..],
                offset + done as u64,
            )?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += read;
        }
        Ok(())
    }
}

#[cfg(unix)]
pub(crate) fn write_all_at(file: &File, data: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, offset)
}

#[cfg(windows)]
pub(crate) fn write_all_at(file: &File, mut data: &[u8], mut offset: u64) -> io::Result<()> {
    while !data.is_empty() {
        let written = std::os::windows::fs::FileExt::seek_write(file, data, offset)?;
        if written == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[written..];
        offset += written as u64;
    }
    Ok(())
}

/// A blocking reader over chunks arriving on a channel.
pub(crate) struct ChannelReader {
    chunks: mpsc::Receiver<Bytes>,
    current: Bytes,
}

impl ChannelReader {
    pub(crate) fn new(chunks: mpsc::Receiver<Bytes>) -> Self {
        Self {
            chunks,
            current: Bytes::new(),
        }
    }
}

impl Read for ChannelReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.current.is_empty() {
            match self.chunks.blocking_recv() {
                Some(chunk) => self.current = chunk,
                None => return Ok(0),
            }
        }
        let count = self.current.len().min(buffer.len());
        buffer[..count].copy_from_slice(&self.current[..count]);
        self.current.advance(count);
        Ok(count)
    }
}

/// A blocking writer that sends `CHUNK`-sized pieces down a channel.
pub(crate) struct ChannelWriter {
    chunks: mpsc::Sender<Bytes>,
    buffer: BytesMut,
}

impl ChannelWriter {
    pub(crate) fn new(chunks: mpsc::Sender<Bytes>) -> Self {
        Self {
            chunks,
            buffer: BytesMut::with_capacity(CHUNK),
        }
    }

    fn send(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let chunk = self.buffer.split().freeze();
        self.buffer.reserve(CHUNK);
        self.chunks
            .blocking_send(chunk)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the stream was closed"))
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let room = CHUNK - self.buffer.len().min(CHUNK);
        let count = room.min(data.len());
        self.buffer.extend_from_slice(&data[..count]);
        if self.buffer.len() >= CHUNK {
            self.send()?;
        }
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_names_are_recognised_and_bounded() {
        let name = temp_name("report.pdf");
        assert!(name.starts_with("report.pdf.cm-part-"));
        assert!(is_temp_name(&name));
        assert!(!is_temp_name("report.pdf"));
        assert!(temp_name(&"é".repeat(200)).len() <= 255);
    }

    #[tokio::test]
    async fn writer_and_reader_carry_a_stream_between_threads() {
        let (sender, receiver) = mpsc::channel(4);
        let data: Vec<u8> = (0..(3 * CHUNK + 17)).map(|index| index as u8).collect();
        let expected = data.clone();
        let writer = tokio::task::spawn_blocking(move || {
            let mut writer = ChannelWriter::new(sender);
            writer.write_all(&data).unwrap();
            writer.flush().unwrap();
        });
        let reader = tokio::task::spawn_blocking(move || {
            let mut received = Vec::new();
            ChannelReader::new(receiver)
                .read_to_end(&mut received)
                .unwrap();
            received
        });
        writer.await.unwrap();
        assert_eq!(reader.await.unwrap(), expected);
    }
}
