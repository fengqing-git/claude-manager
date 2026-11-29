//! `sshServer.terminal`: a login shell on a server for the app, over a channel of a pooled
//! connection. Bytes travel as DATA frames both ways; `resize`, `eof` and `close` work as for
//! `terminal.attach`. Removing or changing the server ends it.

use std::sync::Arc;
use std::time::Duration;

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, ErrorCode, ExitStatus, Frame, FrameCodec, OpenSshTerminal, Response, Signal,
    SshTerminalOpened, StreamCommand, StreamEvent,
};
use futures::stream::SplitStream;
use futures::{SinkExt, StreamExt};
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;

use super::activity::Kind;
use super::{SshServers, routes};
use crate::errors::api;
use crate::streams::send;

type Frames = SplitStream<Framed<IpcStream, FrameCodec>>;

const TERM: &str = "xterm-256color";
/// How long a client that stopped reading gets to take the stream's last message.
const LAST_WORD_LIMIT: Duration = Duration::from_secs(5);
const MAX_SIDE: u16 = 4096;

/// Serves one terminal until the shell ends or the client leaves.
pub(crate) async fn serve(
    servers: Arc<SshServers>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: OpenSshTerminal,
) {
    let (mut sink, frames) = framed.split();
    let (process, registered) = match servers.open_terminal(&params).await {
        Ok(opened) => opened,
        Err(error) => {
            tracing::debug!(code = %error.code, "an SSH terminal was refused");
            let _ = send(&mut sink, &Response::new(id, Err(error))).await;
            return;
        }
    };
    let accepted = serde_json::to_value(SshTerminalOpened {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err()
        || send(&mut sink, &StreamEvent::Ready {}).await.is_err()
    {
        return;
    }
    tracing::info!(server = %params.server, "an SSH terminal opened");
    let cm_ssh::Process { input, mut output } = process;
    let client_left = CancellationToken::new();
    let reader = tokio::spawn(read_client(frames, input.clone(), client_left.clone()));
    let last = loop {
        tokio::select! {
            () = registered.cancelled().cancelled() => {
                break Some(StreamEvent::Error(ApiError::new(
                    ErrorCode::NotFound,
                    "the SSH server was changed or removed",
                )));
            }
            event = output.recv() => match event {
                Some(cm_ssh::ProcessEvent::Stdout(bytes)) => {
                    if sink.send(Frame::Data(bytes)).await.is_err() { break None; }
                }
                Some(cm_ssh::ProcessEvent::Stderr(bytes)) => {
                    if sink.send(Frame::Stderr(bytes)).await.is_err() { break None; }
                }
                Some(cm_ssh::ProcessEvent::Exit(exit)) => break Some(StreamEvent::Exit(status(&exit))),
                None => break Some(StreamEvent::Exit(ExitStatus::Code(255))),
            },
            () = client_left.cancelled() => break None,
        }
    };
    reader.abort();
    input.close().await;
    if let Some(last) = last {
        // Never waited for longer: the stream's place has to come back.
        let _ = tokio::time::timeout(LAST_WORD_LIMIT, send(&mut sink, &last)).await;
    }
    drop(registered);
    tracing::info!(server = %params.server, "an SSH terminal closed");
}

impl SshServers {
    async fn open_terminal(
        &self,
        params: &OpenSshTerminal,
    ) -> Result<(cm_ssh::Process, super::activity::Registered), ApiError> {
        let size = params.tty;
        if size.cols == 0 || size.rows == 0 || size.cols > MAX_SIDE || size.rows > MAX_SIDE {
            return Err(ApiError::invalid_request("the terminal size is not valid"));
        }
        let loaded = self.load().await?;
        let server = loaded
            .server(params.server)
            .cloned()
            .ok_or_else(|| ApiError::not_found("SSH server", params.server))?;
        routes::trusted_key(&server).map_err(|refused| refused.api)?;
        let registered = self.work.register(server.id, None, Kind::Terminal, None);
        let connection = self
            .connection(&server, &loaded.servers)
            .await
            .map_err(|failure| failure.api(&server.host))?;
        let pty = cm_ssh::Pty {
            term: TERM.to_owned(),
            cols: size.cols,
            rows: size.rows,
        };
        let process = connection
            .shell(pty)
            .await
            .map_err(|error| super::errors::api(&error, &server.host))?;
        Ok((process, registered))
    }
}

/// The client's keys, resizes and end of input, to the shell.
async fn read_client(
    mut frames: Frames,
    input: cm_ssh::ProcessInput,
    client_left: CancellationToken,
) {
    let _left = client_left.drop_guard();
    while let Some(frame) = frames.next().await {
        match frame {
            Ok(Frame::Data(bytes)) => {
                if input.write(bytes).await.is_err() {
                    return;
                }
            }
            Ok(Frame::Control(json)) => match serde_json::from_slice::<StreamCommand>(&json) {
                Ok(StreamCommand::Resize(size)) => {
                    let cols = size.cols.clamp(1, MAX_SIDE);
                    let rows = size.rows.clamp(1, MAX_SIDE);
                    let _ = input.resize(cols, rows).await;
                }
                Ok(StreamCommand::Eof {}) => {
                    let _ = input.eof().await;
                }
                Ok(StreamCommand::Close {}) => return,
                Ok(_) | Err(_) => {}
            },
            Ok(Frame::Stderr(_)) | Err(_) => return,
        }
    }
}

/// How the shell ended, as streams report it.
pub(crate) fn status(exit: &cm_ssh::Exit) -> ExitStatus {
    match exit {
        cm_ssh::Exit::Code(code) => ExitStatus::Code(i32::try_from(*code).unwrap_or(255)),
        cm_ssh::Exit::Signal(name) => Signal::ALL
            .into_iter()
            .find(|signal| signal_name(*signal) == name.trim_start_matches("SIG"))
            .map_or(ExitStatus::Code(255), ExitStatus::Signal),
        cm_ssh::Exit::Unknown => ExitStatus::Code(255),
    }
}

fn signal_name(signal: Signal) -> &'static str {
    match signal {
        Signal::Hup => "HUP",
        Signal::Int => "INT",
        Signal::Quit => "QUIT",
        Signal::Ill => "ILL",
        Signal::Trap => "TRAP",
        Signal::Abrt => "ABRT",
        Signal::Fpe => "FPE",
        Signal::Kill => "KILL",
        Signal::Segv => "SEGV",
        Signal::Pipe => "PIPE",
        Signal::Alrm => "ALRM",
        Signal::Term => "TERM",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exits_map_to_stream_statuses() {
        assert_eq!(status(&cm_ssh::Exit::Code(3)), ExitStatus::Code(3));
        assert_eq!(
            status(&cm_ssh::Exit::Signal("TERM".into())),
            ExitStatus::Signal(Signal::Term)
        );
        assert_eq!(
            status(&cm_ssh::Exit::Signal("USR1".into())),
            ExitStatus::Code(255)
        );
        assert_eq!(status(&cm_ssh::Exit::Unknown), ExitStatus::Code(255));
    }
}
