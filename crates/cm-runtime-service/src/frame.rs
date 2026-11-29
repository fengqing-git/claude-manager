use std::io;

use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Keeps partial IPC reads intact when a caller cancels an await.
#[derive(Default)]
pub(crate) struct Decoder {
    prefix: [u8; 4],
    prefix_read: usize,
    payload: Vec<u8>,
    payload_read: usize,
}

impl Decoder {
    pub(crate) async fn read<T: DeserializeOwned>(
        &mut self,
        stream: &mut (impl AsyncRead + Unpin),
    ) -> io::Result<T> {
        while self.prefix_read < self.prefix.len() {
            let count = stream.read(&mut self.prefix[self.prefix_read..]).await?;
            require_progress(count)?;
            self.prefix_read += count;
        }
        if self.payload.is_empty() {
            let length = u32::from_le_bytes(self.prefix) as usize;
            if length == 0 || length > crate::protocol::MAX_FRAME {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid broker frame length",
                ));
            }
            self.payload.resize(length, 0);
        }
        while self.payload_read < self.payload.len() {
            let count = stream.read(&mut self.payload[self.payload_read..]).await?;
            require_progress(count)?;
            self.payload_read += count;
        }
        let result = serde_json::from_slice(&self.payload)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid broker message"));
        self.prefix_read = 0;
        self.payload_read = 0;
        self.payload.clear();
        result
    }
}

fn require_progress(count: usize) -> io::Result<()> {
    if count == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "incomplete broker frame",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn cancelled_partial_prefix_and_body_reads_resume_without_corruption() {
        let (mut writer, mut reader) = tokio::io::duplex(128);
        let mut decoder = Decoder::default();
        let body = br#"{"value":42}"#;
        let prefix = (body.len() as u32).to_le_bytes();
        writer.write_all(&prefix[..2]).await.expect("prefix");
        let mut context = Context::from_waker(Waker::noop());
        {
            let mut read = std::pin::pin!(decoder.read::<serde_json::Value>(&mut reader));
            assert!(matches!(read.as_mut().poll(&mut context), Poll::Pending));
        }
        writer.write_all(&prefix[2..]).await.expect("prefix rest");
        writer.write_all(&body[..3]).await.expect("partial body");
        {
            let mut read = std::pin::pin!(decoder.read::<serde_json::Value>(&mut reader));
            assert!(matches!(read.as_mut().poll(&mut context), Poll::Pending));
        }
        writer.write_all(&body[3..]).await.expect("body rest");
        let result: serde_json::Value = decoder.read(&mut reader).await.expect("resume");
        assert_eq!(result["value"], 42);
        crate::protocol::write(&mut writer, &"next")
            .await
            .expect("second frame");
        assert_eq!(
            decoder.read::<String>(&mut reader).await.expect("next"),
            "next"
        );
    }

    #[tokio::test]
    async fn oversized_and_truncated_frames_fail_without_unbounded_allocation() {
        let mut decoder = Decoder::default();
        let too_large = (crate::protocol::MAX_FRAME as u32 + 1).to_le_bytes();
        assert_eq!(
            decoder
                .read::<String>(&mut too_large.as_slice())
                .await
                .expect_err("limit")
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert!(decoder.payload.is_empty());
        assert_eq!(
            Decoder::default()
                .read::<String>(&mut &[5, 0, 0, 0, b'"'][..])
                .await
                .expect_err("eof")
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
