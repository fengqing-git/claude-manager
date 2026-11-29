//! A command or shell running on a channel: its input side and the event pump that turns
//! channel messages into [`ProcessEvent`]s.

use std::sync::Arc;

use bytes::Bytes;
use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Sig};
use tokio::sync::mpsc;

use crate::error::Error;
use crate::load::ChannelGuard;

/// Output events buffered per process before the pump stops reading the channel (and the
/// channel window, not memory, holds the server back).
const EVENT_QUEUE: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exit {
    Code(u32),
    /// The signal name without `SIG`, e.g. `"KILL"`.
    Signal(String),
    /// The channel closed without reporting how the command ended.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pty {
    pub term: String,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    Stdout(Bytes),
    Stderr(Bytes),
    /// Always the last event.
    Exit(Exit),
}

/// A running command. Dropping `output` ends it: the channel is closed.
#[derive(Debug)]
pub struct Process {
    pub input: ProcessInput,
    pub output: mpsc::Receiver<ProcessEvent>,
}

/// What a [`ProcessInput`] built with [`ProcessInput::from_channel`] passes on, for a
/// [`crate::Shell`] whose processes run over something other than this crate's channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessCommand {
    Data(Bytes),
    Eof,
    Resize {
        cols: u16,
        rows: u16,
    },
    /// `"INT"`, `"TERM"`, `"KILL"`, `"HUP"`, …
    Signal(String),
    Close,
}

#[derive(Clone)]
pub struct ProcessInput {
    target: Target,
}

#[derive(Clone)]
enum Target {
    Channel(Arc<ChannelWriteHalf<Msg>>),
    Commands(mpsc::Sender<ProcessCommand>),
}

impl std::fmt::Debug for ProcessInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.target {
            Target::Channel(writer) => formatter
                .debug_struct("ProcessInput")
                .field("channel", &writer.id())
                .finish(),
            Target::Commands(_) => formatter.write_str("ProcessInput(commands)"),
        }
    }
}

impl ProcessInput {
    /// Input that arrives as [`ProcessCommand`]s on `commands`; a bounded channel gives
    /// back-pressure to [`Self::write`]. A closed receiver makes calls fail with
    /// [`Error::Closed`].
    pub fn from_channel(commands: mpsc::Sender<ProcessCommand>) -> Self {
        Self {
            target: Target::Commands(commands),
        }
    }

    async fn command(&self, command: ProcessCommand) -> Result<(), Error> {
        match &self.target {
            Target::Commands(commands) => commands.send(command).await.map_err(|_| Error::Closed),
            Target::Channel(_) => Err(Error::Closed),
        }
    }

    /// Waits for channel window when the command is not reading.
    pub async fn write(&self, data: Bytes) -> Result<(), Error> {
        match &self.target {
            Target::Channel(writer) => writer.data_bytes(data).await.map_err(Error::from),
            Target::Commands(_) => self.command(ProcessCommand::Data(data)).await,
        }
    }

    /// Ends the command's standard input.
    pub async fn eof(&self) -> Result<(), Error> {
        match &self.target {
            Target::Channel(writer) => writer.eof().await.map_err(Error::from),
            Target::Commands(_) => self.command(ProcessCommand::Eof).await,
        }
    }

    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), Error> {
        match &self.target {
            Target::Channel(writer) => writer
                .window_change(u32::from(cols), u32::from(rows), 0, 0)
                .await
                .map_err(Error::from),
            Target::Commands(_) => self.command(ProcessCommand::Resize { cols, rows }).await,
        }
    }

    /// Sends a signal (`"INT"`, `"TERM"`, `"KILL"`, `"HUP"`, …) to the command. Servers that do
    /// not implement signal requests ignore it.
    pub async fn signal(&self, name: &str) -> Result<(), Error> {
        let name = name.trim_start_matches("SIG");
        let writer = match &self.target {
            Target::Channel(writer) => writer,
            Target::Commands(_) => {
                return self.command(ProcessCommand::Signal(name.to_owned())).await;
            }
        };
        let signal = match name {
            "INT" => Sig::INT,
            "TERM" => Sig::TERM,
            "KILL" => Sig::KILL,
            "HUP" => Sig::HUP,
            "QUIT" => Sig::QUIT,
            "USR1" => Sig::USR1,
            other => Sig::Custom(other.to_owned()),
        };
        writer.signal(signal).await.map_err(Error::from)
    }

    /// Closes the channel; the server then ends the command (SIGHUP for a terminal).
    pub async fn close(&self) {
        match &self.target {
            Target::Channel(writer) => {
                let _ = writer.eof().await;
                let _ = writer.close().await;
            }
            Target::Commands(_) => {
                let _ = self.command(ProcessCommand::Close).await;
            }
        }
    }
}

pub(crate) fn start(
    reader: ChannelReadHalf,
    writer: ChannelWriteHalf<Msg>,
    guard: ChannelGuard,
) -> Process {
    let writer = Arc::new(writer);
    let (events, output) = mpsc::channel(EVENT_QUEUE);
    tokio::spawn(pump(reader, Arc::clone(&writer), events, guard));
    Process {
        input: ProcessInput {
            target: Target::Channel(writer),
        },
        output,
    }
}

async fn pump(
    mut reader: ChannelReadHalf,
    writer: Arc<ChannelWriteHalf<Msg>>,
    events: mpsc::Sender<ProcessEvent>,
    _guard: ChannelGuard,
) {
    let mut exit = Exit::Unknown;
    loop {
        let message = tokio::select! {
            message = reader.wait() => message,
            () = events.closed() => {
                // Nobody reads the output any more: end the command.
                let _ = writer.close().await;
                return;
            }
        };
        let Some(message) = message else { break };
        let event = match message {
            ChannelMsg::Data { data } => ProcessEvent::Stdout(data),
            ChannelMsg::ExtendedData { data, ext: 1 } => ProcessEvent::Stderr(data),
            ChannelMsg::ExitStatus { exit_status } => {
                exit = Exit::Code(exit_status);
                continue;
            }
            ChannelMsg::ExitSignal { signal_name, .. } => {
                exit = Exit::Signal(signal_name_text(&signal_name));
                continue;
            }
            ChannelMsg::Failure => {
                // The exec, shell or subsystem request was refused; the server closes next.
                let _ = writer.close().await;
                continue;
            }
            ChannelMsg::Close => break,
            _ => continue,
        };
        if events.send(event).await.is_err() {
            let _ = writer.close().await;
            return;
        }
    }
    let _ = events.send(ProcessEvent::Exit(exit)).await;
}

pub(crate) fn signal_name_text(signal: &Sig) -> String {
    match signal {
        Sig::ABRT => "ABRT".into(),
        Sig::ALRM => "ALRM".into(),
        Sig::FPE => "FPE".into(),
        Sig::HUP => "HUP".into(),
        Sig::ILL => "ILL".into(),
        Sig::INT => "INT".into(),
        Sig::KILL => "KILL".into(),
        Sig::PIPE => "PIPE".into(),
        Sig::QUIT => "QUIT".into(),
        Sig::SEGV => "SEGV".into(),
        Sig::TERM => "TERM".into(),
        Sig::USR1 => "USR1".into(),
        Sig::Custom(name) => name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn input_from_a_channel_passes_every_command_on() {
        let (sender, mut commands) = mpsc::channel(8);
        let input = ProcessInput::from_channel(sender);
        input.write(Bytes::from_static(b"data")).await.unwrap();
        input.resize(120, 40).await.unwrap();
        input.signal("SIGTERM").await.unwrap();
        input.eof().await.unwrap();
        input.close().await;
        let mut received = Vec::new();
        while let Ok(command) = commands.try_recv() {
            received.push(command);
        }
        assert_eq!(
            received,
            [
                ProcessCommand::Data(Bytes::from_static(b"data")),
                ProcessCommand::Resize {
                    cols: 120,
                    rows: 40
                },
                ProcessCommand::Signal("TERM".into()),
                ProcessCommand::Eof,
                ProcessCommand::Close,
            ]
        );
        drop(commands);
        assert!(matches!(input.eof().await, Err(Error::Closed)));
    }
}
