//! Running scripts in the guest: `[sudo -n] sh -s` with the script on stdin, or
//! `[sudo -n] sh -c <script>` when stdin carries data for the script.

use std::time::Duration;

use bytes::Bytes;
use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Sig};

use crate::client::GuestClient;
use crate::error::GuestError;
use crate::quote::quote;
use crate::status::ExitStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

pub type LineCallback = Box<dyn FnMut(OutputStream, &str) + Send>;

pub struct RunOpts {
    pub sudo: bool,
    pub timeout: Duration,
    /// Bytes kept per stream; the rest is dropped and `Output::truncated` is set.
    pub max_output: usize,
    /// Called for every complete line as it arrives.
    pub on_line: Option<LineCallback>,
}

impl Default for RunOpts {
    fn default() -> Self {
        Self {
            sudo: false,
            timeout: Duration::from_secs(60),
            max_output: 1 << 20,
            on_line: None,
        }
    }
}

impl RunOpts {
    pub fn sudo() -> Self {
        Self {
            sudo: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

impl Output {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

impl GuestClient {
    pub async fn run(&self, script: &str, opts: RunOpts) -> Result<Output, GuestError> {
        let command = if opts.sudo { "sudo -n sh -s" } else { "sh -s" };
        self.run_command(
            command,
            Bytes::copy_from_slice(script.as_bytes()),
            opts,
            false,
        )
        .await
    }

    /// Runs `script` with `sh -c`, feeding `input` to its stdin, such as an archive the script
    /// unpacks. Input and output flow at the same time, so neither side can block the other.
    pub async fn run_with_input(
        &self,
        script: &str,
        input: Bytes,
        opts: RunOpts,
    ) -> Result<Output, GuestError> {
        let shell = if opts.sudo { "sudo -n sh -c" } else { "sh -c" };
        let command = format!("{shell} {}", quote(script));
        self.run_command(&command, input, opts, false).await
    }

    /// [`Self::run_with_input`] for a command that runs until it is no longer wanted, such as
    /// a follower: dropping the future before the command ends kills it in the guest and
    /// closes its channel, rather than leaving it running there unread.
    pub async fn run_with_input_ended_on_drop(
        &self,
        script: &str,
        input: Bytes,
        opts: RunOpts,
    ) -> Result<Output, GuestError> {
        let shell = if opts.sudo { "sudo -n sh -c" } else { "sh -c" };
        let command = format!("{shell} {}", quote(script));
        self.run_command(&command, input, opts, true).await
    }

    async fn run_command(
        &self,
        command: &str,
        input: Bytes,
        mut opts: RunOpts,
        is_ended_on_drop: bool,
    ) -> Result<Output, GuestError> {
        let channel = self.open_session().await?;
        channel.exec(true, command).await?;
        let (mut reader, writer) = channel.split();
        let mut writer = EndOnDrop {
            writer: Some(writer),
            is_armed: is_ended_on_drop,
        };
        let writer_half = writer.half();
        let mut collector = Collector::new(opts.max_output, opts.on_line.take());
        let send = async {
            writer_half.data_bytes(input).await?;
            writer_half.eof().await?;
            Ok::<(), GuestError>(())
        };
        let outcome = tokio::time::timeout(opts.timeout, async {
            let (sent, status) = tokio::join!(send, receive(&mut reader, &mut collector));
            // The script may finish without reading all of its input.
            if let Err(error) = sent {
                tracing::debug!(%error, "guest script input not fully sent");
            }
            status
        })
        .await;

        let status = match outcome {
            Ok(result) => {
                writer.is_armed = false;
                result?
            }
            Err(_) => {
                let _ = writer_half.signal(Sig::KILL).await;
                let _ = writer_half.close().await;
                writer.is_armed = false;
                return Err(GuestError::Timeout {
                    operation: "guest script",
                    timeout: opts.timeout,
                });
            }
        };
        Ok(collector.finish(status))
    }
}

/// The command's side of a run; while armed, dropping it kills the command and closes the
/// channel, as when the run is dropped before the command ended.
struct EndOnDrop {
    writer: Option<ChannelWriteHalf<Msg>>,
    is_armed: bool,
}

impl EndOnDrop {
    fn half(&self) -> &ChannelWriteHalf<Msg> {
        self.writer
            .as_ref()
            .expect("the write half is only taken when dropped")
    }
}

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        let Some(writer) = self.writer.take().filter(|_| self.is_armed) else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = writer.signal(Sig::KILL).await;
                let _ = writer.close().await;
            });
        }
    }
}

async fn receive(
    reader: &mut ChannelReadHalf,
    collector: &mut Collector,
) -> Result<ExitStatus, GuestError> {
    let mut status = None;
    while let Some(message) = reader.wait().await {
        match message {
            ChannelMsg::Failure => return Err(GuestError::Refused("exec")),
            ChannelMsg::Data { data } => collector.push(OutputStream::Stdout, &data),
            ChannelMsg::ExtendedData { data, ext: 1 } => {
                collector.push(OutputStream::Stderr, &data)
            }
            ChannelMsg::ExitStatus { exit_status } => status = Some(ExitStatus::Code(exit_status)),
            ChannelMsg::ExitSignal {
                signal_name,
                core_dumped,
                ..
            } => status = Some(ExitStatus::from_signal(&signal_name, core_dumped)),
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    Ok(status.unwrap_or(ExitStatus::Lost))
}

struct Collector {
    limit: usize,
    on_line: Option<LineCallback>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    partial: [Vec<u8>; 2],
    truncated: bool,
}

impl Collector {
    fn new(limit: usize, on_line: Option<LineCallback>) -> Self {
        Self {
            limit,
            on_line,
            stdout: Vec::new(),
            stderr: Vec::new(),
            partial: [Vec::new(), Vec::new()],
            truncated: false,
        }
    }

    fn push(&mut self, stream: OutputStream, data: &[u8]) {
        let buffer = match stream {
            OutputStream::Stdout => &mut self.stdout,
            OutputStream::Stderr => &mut self.stderr,
        };
        let room = self.limit.saturating_sub(buffer.len());
        buffer.extend_from_slice(&data[..data.len().min(room)]);
        self.truncated |= data.len() > room;

        let Some(on_line) = self.on_line.as_mut() else {
            return;
        };
        let partial = &mut self.partial[stream as usize];
        partial.extend_from_slice(data);
        while let Some(end) = memchr::memchr(b'\n', partial) {
            let line: Vec<u8> = partial.drain(..=end).collect();
            on_line(
                stream,
                String::from_utf8_lossy(&line[..end]).trim_end_matches('\r'),
            );
        }
        // A runaway line without newlines must not grow without bound.
        if partial.len() > self.limit {
            on_line(stream, &String::from_utf8_lossy(partial));
            partial.clear();
        }
    }

    fn finish(mut self, status: ExitStatus) -> Output {
        if let Some(on_line) = self.on_line.as_mut() {
            for (index, stream) in [OutputStream::Stdout, OutputStream::Stderr]
                .into_iter()
                .enumerate()
            {
                if !self.partial[index].is_empty() {
                    on_line(stream, &String::from_utf8_lossy(&self.partial[index]));
                }
            }
        }
        Output {
            status,
            stdout: self.stdout,
            stderr: self.stderr,
            truncated: self.truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn collects_lines_across_chunks_and_caps_output() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        let mut collector = Collector::new(
            8,
            Some(Box::new(move |stream, line| {
                sink.lock().unwrap().push((stream, line.to_owned()));
            })),
        );
        collector.push(OutputStream::Stdout, b"hel");
        collector.push(OutputStream::Stdout, b"lo\r\nwor");
        collector.push(OutputStream::Stderr, b"oops\n");
        let output = collector.finish(ExitStatus::Code(0));

        assert_eq!(output.stdout, b"hello\r\nw");
        assert!(output.truncated);
        assert_eq!(
            *lines.lock().unwrap(),
            [
                (OutputStream::Stdout, "hello".to_owned()),
                (OutputStream::Stderr, "oops".to_owned()),
                (OutputStream::Stdout, "wor".to_owned()),
            ]
        );
    }
}
