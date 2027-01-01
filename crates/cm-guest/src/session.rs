//! Interactive (PTY) and exec sessions on a guest connection, which many of them share.
//!
//! Every session runs through the guest's `session` launcher, which enters
//! the working directory, sets the environment we pass and `exec`s the command.

use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Sig};
use tokio::sync::mpsc;
use url::Url;

use crate::client::GuestClient;
use crate::error::GuestError;
use crate::osc::{self, ClipboardWrite, Filtered, OscInterceptor};
use crate::quote;
use crate::status::ExitStatus;

pub const SESSION_LAUNCHER: &str = "/usr/local/libexec/cm/session";
const EVENT_CAPACITY: usize = 64;
const DEL: u32 = 127;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pty {
    pub term: String,
    pub cols: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRequest {
    /// Guest working directory: the shared folder's path, identical to the Mac's.
    pub cwd: PathBuf,
    /// Command and arguments; empty starts the user's login shell.
    pub argv: Vec<String>,
    /// Interactive terminal; `None` runs with separate stdout and stderr.
    pub pty: Option<Pty>,
    /// Extra environment; the caller decides what is safe to forward.
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    Stdout(Bytes),
    Stderr(Bytes),
    /// A login link from the guest, already validated (token, https, length).
    OpenUrl(Url),
    /// A program wrote to the clipboard (OSC 52), in a terminal session. Its bytes are not
    /// in `Stdout`; pass `raw` on to show the terminal what it would have seen.
    Clipboard(ClipboardWrite),
    /// Both guest output streams ended; input remains writable until exit.
    Eof,
    /// Always the last event.
    Exit(ExitStatus),
}

pub struct Session {
    pub input: SessionInput,
    pub events: mpsc::Receiver<SessionEvent>,
}

/// The sending side of a session. Dropping the [`Session`]'s event receiver
/// closes the channel; with a PTY that hangs up the guest process.
#[derive(Clone)]
pub struct SessionInput {
    channel: Arc<ChannelWriteHalf<Msg>>,
}

impl SessionInput {
    pub async fn write(&self, data: impl Into<Bytes>) -> Result<(), GuestError> {
        Ok(self.channel.data_bytes(data.into()).await?)
    }

    pub async fn eof(&self) -> Result<(), GuestError> {
        Ok(self.channel.eof().await?)
    }

    pub async fn resize(&self, cols: u32, rows: u32) -> Result<(), GuestError> {
        Ok(self.channel.window_change(cols, rows, 0, 0).await?)
    }

    /// RFC 4254 signal request; in PTY mode prefer writing the control character.
    pub async fn signal(&self, signal: Sig) -> Result<(), GuestError> {
        Ok(self.channel.signal(signal).await?)
    }

    pub async fn close(&self) -> Result<(), GuestError> {
        Ok(self.channel.close().await?)
    }
}

impl GuestClient {
    pub async fn session(&self, request: SessionRequest) -> Result<Session, GuestError> {
        let token = request.pty.as_ref().map(|_| osc::new_token()).transpose()?;
        let command = session_command(&request, token.as_deref())?;
        let mut channel = self.open_session().await?;
        let early = match start(&mut channel, request.pty.as_ref(), command).await {
            Ok(early) => early,
            Err(error) => {
                // sshd keeps the session it started nothing in, and a connection has only so many.
                let _ = channel.close().await;
                return Err(error);
            }
        };

        let (reader, writer) = channel.split();
        let writer = Arc::new(writer);
        let (events, receiver) = mpsc::channel(EVENT_CAPACITY);
        let interceptor = token.map(OscInterceptor::new);
        tokio::spawn(pump(
            reader,
            Arc::clone(&writer),
            events,
            interceptor,
            early,
        ));
        Ok(Session {
            input: SessionInput { channel: writer },
            events: receiver,
        })
    }
}

/// Runs `command` on a channel just opened, in a terminal if it wants one. Returns what came
/// before the replies.
async fn start(
    channel: &mut russh::Channel<Msg>,
    pty: Option<&Pty>,
    command: String,
) -> Result<Vec<ChannelMsg>, GuestError> {
    let mut early = Vec::new();
    if let Some(pty) = pty {
        channel
            .request_pty(
                true,
                &pty.term,
                pty.cols,
                pty.rows,
                0,
                0,
                &[(russh::Pty::VERASE, DEL), (russh::Pty::IUTF8, 1)],
            )
            .await?;
        early.extend(wait_for_reply(channel, "pty").await?);
    }
    channel.exec(true, command).await?;
    early.extend(wait_for_reply(channel, "exec").await?);
    Ok(early)
}

/// `exec <launcher> [-t token] [-e NAME=VALUE]... -- <cwd> [argv...]`, every word quoted.
pub(crate) fn session_command(
    request: &SessionRequest,
    token: Option<&str>,
) -> Result<String, GuestError> {
    let cwd = request
        .cwd
        .to_str()
        .filter(|cwd| cwd.starts_with('/') && !cwd.contains('\0'))
        .ok_or_else(|| {
            GuestError::invalid("working directory", request.cwd.display().to_string())
        })?;
    let mut words: Vec<String> = vec![SESSION_LAUNCHER.into()];
    if let Some(token) = token {
        words.extend(["-t".into(), token.into()]);
    }
    for (name, value) in &request.env {
        let is_valid_name = name
            .starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
            && name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_');
        if !is_valid_name || value.contains('\0') {
            return Err(GuestError::invalid("environment variable", name.clone()));
        }
        words.extend(["-e".into(), format!("{name}={value}")]);
    }
    words.extend(["--".into(), cwd.into()]);
    for argument in &request.argv {
        if argument.contains('\0') {
            return Err(GuestError::invalid("argument", argument.clone()));
        }
        words.push(argument.clone());
    }
    Ok(format!(
        "exec {}",
        quote::join(words.iter().map(String::as_str))
    ))
}

/// Waits for the reply to a `want_reply` request, keeping anything that arrives first.
async fn wait_for_reply(
    channel: &mut russh::Channel<Msg>,
    request: &'static str,
) -> Result<Vec<ChannelMsg>, GuestError> {
    let mut early = Vec::new();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(early),
            Some(ChannelMsg::Failure) => return Err(GuestError::Refused(request)),
            Some(message) => early.push(message),
            None => return Err(GuestError::Closed),
        }
    }
}

async fn pump(
    mut reader: ChannelReadHalf,
    writer: Arc<ChannelWriteHalf<Msg>>,
    events: mpsc::Sender<SessionEvent>,
    mut interceptor: Option<OscInterceptor>,
    early: Vec<ChannelMsg>,
) {
    let mut status = None;
    let mut early = early.into_iter();
    loop {
        let message = match early.next() {
            Some(message) => Some(message),
            None => tokio::select! {
                message = reader.wait() => message,
                () = events.closed() => {
                    // Nobody listens any more: end the session in the guest too.
                    let _ = writer.close().await;
                    return;
                }
            },
        };
        let outgoing = match message {
            None | Some(ChannelMsg::Close) => break,
            Some(ChannelMsg::Data { data }) => match interceptor.as_mut() {
                Some(interceptor) => {
                    let mut filtered = Vec::new();
                    interceptor.feed(&data, &mut filtered);
                    filtered.into_iter().map(into_event).collect()
                }
                None => vec![SessionEvent::Stdout(data)],
            },
            Some(ChannelMsg::ExtendedData { data, ext: 1 }) => vec![SessionEvent::Stderr(data)],
            Some(ChannelMsg::Eof) => {
                let mut outgoing = Vec::new();
                if let Some(mut interceptor) = interceptor.take() {
                    let mut rest = Vec::new();
                    interceptor.finish(&mut rest);
                    outgoing.extend(rest.into_iter().map(into_event));
                }
                outgoing.push(SessionEvent::Eof);
                outgoing
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                status = Some(ExitStatus::Code(exit_status));
                Vec::new()
            }
            Some(ChannelMsg::ExitSignal {
                signal_name,
                core_dumped,
                ..
            }) => {
                status = Some(ExitStatus::from_signal(&signal_name, core_dumped));
                Vec::new()
            }
            Some(_) => Vec::new(),
        };
        for event in outgoing {
            if events.send(event).await.is_err() {
                let _ = writer.close().await;
                return;
            }
        }
    }
    if let Some(interceptor) = interceptor.as_mut() {
        let mut rest = Vec::new();
        interceptor.finish(&mut rest);
        for item in rest {
            let _ = events.send(into_event(item)).await;
        }
    }
    let _ = events
        .send(SessionEvent::Exit(status.unwrap_or(ExitStatus::Lost)))
        .await;
}

fn into_event(item: Filtered) -> SessionEvent {
    match item {
        Filtered::Output(bytes) => SessionEvent::Stdout(bytes),
        Filtered::OpenUrl(url) => SessionEvent::OpenUrl(url),
        Filtered::Clipboard(write) => SessionEvent::Clipboard(write),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(argv: &[&str]) -> SessionRequest {
        SessionRequest {
            cwd: "/Users/me/my project".into(),
            argv: argv.iter().map(|argument| (*argument).to_owned()).collect(),
            pty: None,
            env: vec![("COLORTERM".into(), "truecolor".into())],
        }
    }

    #[test]
    fn builds_the_launcher_command_line() {
        let command = session_command(&request(&["claude", "--resume"]), Some("tok")).unwrap();
        assert_eq!(
            command,
            "exec '/usr/local/libexec/cm/session' '-t' 'tok' '-e' 'COLORTERM=truecolor' '--' '/Users/me/my project' 'claude' '--resume'"
        );
    }

    #[test]
    fn omits_the_token_without_a_terminal() {
        let command = session_command(&request(&[]), None).unwrap();
        assert!(!command.contains("'-t'"));
        assert!(command.ends_with("'--' '/Users/me/my project'"));
    }

    #[test]
    fn rejects_what_cannot_be_passed_safely() {
        let mut bad_env = request(&["x"]);
        bad_env.env = vec![("A-B".into(), "1".into())];
        assert!(session_command(&bad_env, None).is_err());
        let mut relative = request(&["x"]);
        relative.cwd = "relative".into();
        assert!(session_command(&relative, None).is_err());
        assert!(session_command(&request(&["nul\0byte"]), None).is_err());
    }
}
