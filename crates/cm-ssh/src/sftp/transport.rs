//! What an SFTP session runs over: an SSH channel, or (in tests) any byte stream such as
//! the pipes of a local `sftp-server`.

use bytes::{Bytes, BytesMut};
use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const READ_CHUNK: usize = 256 * 1024;

pub(crate) enum Writer {
    Channel(ChannelWriteHalf<Msg>),
    #[cfg_attr(not(test), allow(dead_code))]
    Stream(Box<dyn AsyncWrite + Send + Unpin>),
}

impl Writer {
    pub(crate) async fn send(&mut self, packet: Bytes) -> std::io::Result<()> {
        match self {
            Self::Channel(writer) => writer
                .data_bytes(packet)
                .await
                .map_err(|error| std::io::Error::other(error.to_string())),
            Self::Stream(writer) => writer.write_all(&packet).await,
        }
    }

    pub(crate) async fn finish(self) {
        match self {
            Self::Channel(writer) => {
                let _ = writer.eof().await;
                let _ = writer.close().await;
            }
            Self::Stream(mut writer) => {
                let _ = writer.shutdown().await;
            }
        }
    }
}

pub(crate) enum Reader {
    Channel(ChannelReadHalf),
    #[cfg_attr(not(test), allow(dead_code))]
    Stream(Box<dyn AsyncRead + Send + Unpin>),
}

impl Reader {
    /// Appends what arrives next to `buffer`; `false` once the session has ended.
    pub(crate) async fn fill(&mut self, buffer: &mut BytesMut) -> bool {
        match self {
            Self::Channel(reader) => loop {
                match reader.wait().await {
                    Some(ChannelMsg::Data { data }) => {
                        buffer.extend_from_slice(&data);
                        return true;
                    }
                    Some(ChannelMsg::Eof | ChannelMsg::Close) | None => return false,
                    Some(_) => continue,
                }
            },
            Self::Stream(reader) => {
                buffer.reserve(READ_CHUNK);
                matches!(reader.read_buf(buffer).await, Ok(count) if count > 0)
            }
        }
    }
}
