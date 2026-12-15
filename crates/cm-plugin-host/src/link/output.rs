//! The plugin's WASI standard output and error, line by line into its log: nothing a
//! plugin prints reaches the host's own standard output, which carries the channel.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use cm_plugin_channel::LogLevel;
use tokio::io::AsyncWrite;
use wasmtime_wasi::cli::{IsTerminal, StdoutStream};

use crate::channel::{Channel, MAX_LINE};

#[derive(Debug, Clone)]
pub(crate) struct LogStream {
    channel: Arc<Channel>,
    level: LogLevel,
}

impl LogStream {
    pub(crate) fn new(channel: Arc<Channel>, level: LogLevel) -> Self {
        Self { channel, level }
    }
}

impl IsTerminal for LogStream {
    fn is_terminal(&self) -> bool {
        false
    }
}

impl StdoutStream for LogStream {
    fn async_stream(&self) -> Box<dyn AsyncWrite + Send + Sync> {
        Box::new(Lines {
            stream: self.clone(),
            line: Vec::new(),
        })
    }
}

struct Lines {
    stream: LogStream,
    line: Vec<u8>,
}

impl Lines {
    fn emit(&mut self) {
        let text = String::from_utf8_lossy(&self.line);
        let text = text.trim_end_matches(['\n', '\r']);
        if !text.is_empty() {
            self.stream.channel.log(self.stream.level, text);
        }
        self.line.clear();
    }
}

impl AsyncWrite for Lines {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            this.line.extend_from_slice(piece);
            if piece.ends_with(b"\n") || this.line.len() >= MAX_LINE {
                this.emit();
            }
        }
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().emit();
        Poll::Ready(Ok(()))
    }
}

impl Drop for Lines {
    fn drop(&mut self) {
        self.emit();
    }
}
