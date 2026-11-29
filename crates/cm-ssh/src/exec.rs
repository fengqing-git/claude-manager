//! Running a command to completion with capped output.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use russh::client::Msg;
use russh::{ChannelMsg, ChannelWriteHalf, Sig};

use crate::connection::Connection;
use crate::error::Error;
use crate::process::{Exit, signal_name_text};

#[derive(Debug, Clone)]
pub struct ExecRequest {
    pub command: String,
    pub stdin: Option<Bytes>,
    pub timeout: Duration,
    /// Bytes kept per stream; beyond it the first and last halves are kept.
    pub max_output: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub exit: Exit,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Bytes dropped from the middle of each stream.
    pub stdout_omitted: u64,
    pub stderr_omitted: u64,
    pub elapsed: Duration,
}

pub(crate) async fn run(
    connection: &Connection,
    request: ExecRequest,
) -> Result<ExecOutput, Error> {
    match run_once(connection, &request).await {
        // A spare channel the server had already closed: once more on a fresh one.
        Err(Error::Closed) if !connection.is_closed() => run_once(connection, &request).await,
        other => other,
    }
}

async fn run_once(connection: &Connection, request: &ExecRequest) -> Result<ExecOutput, Error> {
    let started = Instant::now();
    let (channel, _guard) = connection.open_session().await?;
    channel.exec(true, request.command.as_bytes()).await?;
    let (mut reader, writer) = channel.split();
    let writer = Arc::new(writer);
    // Dropping the call before the command ends kills it rather than leaving it running.
    let mut end_on_drop = EndOnDrop(Some(Arc::clone(&writer)));
    let mut stdout = HeadTail::new(request.max_output);
    let mut stderr = HeadTail::new(request.max_output);
    let send = async {
        if let Some(stdin) = request.stdin.clone() {
            writer.data_bytes(stdin).await?;
        }
        writer.eof().await?;
        Ok::<(), russh::Error>(())
    };
    let receive = async {
        let mut exit = Exit::Unknown;
        let mut is_refused = false;
        let mut has_started = false;
        while let Some(message) = reader.wait().await {
            match message {
                ChannelMsg::Success => has_started = true,
                ChannelMsg::Data { data } => stdout.push(&data),
                ChannelMsg::ExtendedData { data, ext: 1 } => stderr.push(&data),
                ChannelMsg::ExitStatus { exit_status } => exit = Exit::Code(exit_status),
                ChannelMsg::ExitSignal { signal_name, .. } => {
                    exit = Exit::Signal(signal_name_text(&signal_name));
                }
                ChannelMsg::Failure => is_refused = true,
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        (exit, is_refused, has_started)
    };
    let outcome = tokio::time::timeout(request.timeout, async {
        let (sent, received) = tokio::join!(send, receive);
        // The command may exit without reading all of its input.
        if let Err(error) = sent {
            tracing::debug!(%error, "command input not fully sent");
        }
        received
    })
    .await;
    let Ok((exit, is_refused, has_started)) = outcome else {
        end_on_drop.0 = None;
        let _ = writer.signal(Sig::KILL).await;
        let _ = writer.close().await;
        return Err(Error::Timeout { stage: "command" });
    };
    end_on_drop.0 = None;
    if is_refused && exit == Exit::Unknown {
        return Err(Error::channel("the server refused to run the command"));
    }
    if !has_started && exit == Exit::Unknown && stdout.is_empty() && stderr.is_empty() {
        return Err(Error::Closed);
    }
    let (stdout, stdout_omitted) = stdout.finish();
    let (stderr, stderr_omitted) = stderr.finish();
    Ok(ExecOutput {
        exit,
        stdout,
        stderr,
        stdout_omitted,
        stderr_omitted,
        elapsed: started.elapsed(),
    })
}

struct EndOnDrop(Option<Arc<ChannelWriteHalf<Msg>>>);

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        let Some(writer) = self.0.take() else { return };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = writer.signal(Sig::KILL).await;
                let _ = writer.close().await;
            });
        }
    }
}

/// Keeps the first and last `limit / 2` bytes of a stream and counts what fell between.
#[derive(Debug)]
pub(crate) struct HeadTail {
    head_limit: usize,
    tail_limit: usize,
    head: Vec<u8>,
    /// Ring buffer of the latest bytes once the head is full.
    tail: Vec<u8>,
    tail_start: usize,
    total: u64,
}

impl HeadTail {
    pub(crate) fn new(limit: usize) -> Self {
        let head_limit = limit - limit / 2;
        Self {
            head_limit,
            tail_limit: limit / 2,
            head: Vec::new(),
            tail: Vec::new(),
            tail_start: 0,
            total: 0,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub(crate) fn push(&mut self, mut data: &[u8]) {
        self.total += data.len() as u64;
        let room = self.head_limit - self.head.len();
        let into_head = room.min(data.len());
        self.head.extend_from_slice(&data[..into_head]);
        data = &data[into_head..];
        if data.is_empty() || self.tail_limit == 0 {
            return;
        }
        if data.len() >= self.tail_limit {
            self.tail.clear();
            self.tail
                .extend_from_slice(&data[data.len() - self.tail_limit..]);
            self.tail_start = 0;
            return;
        }
        let free = self.tail_limit - self.tail.len();
        let appended = free.min(data.len());
        self.tail.extend_from_slice(&data[..appended]);
        for &byte in &data[appended..] {
            self.tail[self.tail_start] = byte;
            self.tail_start = (self.tail_start + 1) % self.tail_limit;
        }
    }

    /// The kept bytes (head then tail) and how many were dropped between them.
    pub(crate) fn finish(self) -> (Vec<u8>, u64) {
        let mut kept = self.head;
        kept.extend_from_slice(&self.tail[self.tail_start..]);
        kept.extend_from_slice(&self.tail[..self.tail_start]);
        let omitted = self.total - kept.len() as u64;
        (kept, omitted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(limit: usize, chunks: &[&[u8]]) -> (Vec<u8>, u64) {
        let mut buffer = HeadTail::new(limit);
        for chunk in chunks {
            buffer.push(chunk);
        }
        buffer.finish()
    }

    #[test]
    fn keeps_everything_under_the_limit() {
        assert_eq!(collect(10, &[b"abc", b"def"]), (b"abcdef".to_vec(), 0));
    }

    #[test]
    fn keeps_head_and_tail_across_chunks() {
        let (kept, omitted) = collect(6, &[b"012", b"3456", b"789"]);
        assert_eq!(kept, b"012789");
        assert_eq!(omitted, 4);
    }

    #[test]
    fn tail_wraps_one_byte_at_a_time() {
        let input: Vec<u8> = (0..100).collect();
        let mut buffer = HeadTail::new(8);
        for byte in &input {
            buffer.push(std::slice::from_ref(byte));
        }
        let (kept, omitted) = buffer.finish();
        assert_eq!(kept, [0, 1, 2, 3, 96, 97, 98, 99]);
        assert_eq!(omitted, 92);
    }

    #[test]
    fn one_large_chunk_keeps_its_ends() {
        let input: Vec<u8> = (0..=255).collect();
        let (kept, omitted) = collect(4, &[&input]);
        assert_eq!(kept, [0, 1, 254, 255]);
        assert_eq!(omitted, 252);
    }

    #[test]
    fn zero_limit_keeps_nothing() {
        assert_eq!(collect(0, &[b"abc"]), (Vec::new(), 3));
    }
}
