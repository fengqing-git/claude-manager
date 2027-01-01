//! The fake guest: a russh server that runs `sh -s` scripts with the local
//! `/bin/sh` and scripts the session launcher's trailing command (`emit`,
//! `exit`, `signal`, `lost`, `cat`, `osc`, `wait`, `resize`), or refuses it (`refuse`).
//!
//! `cat` echoes through the channel's own window, as OpenSSH does: russh's server stops
//! sending on every channel while one has data the window does not allow yet.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use russh::keys::PublicKey;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session as ServerSession};
use russh::{Channel, ChannelId, Sig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

/// Terminal type, columns, rows and modes of one PTY request.
pub type PtyRequest = (String, u32, u32, Vec<(russh::Pty, u32)>);

#[derive(Default)]
pub struct Recorded {
    pub commands: Vec<String>,
    pub ptys: Vec<PtyRequest>,
    pub window_changes: Vec<(u32, u32)>,
    pub signals: Vec<String>,
    pub tcpip: Vec<(String, u32)>,
    /// How many channels the client closed.
    pub closed: usize,
}

#[derive(Clone)]
enum Behavior {
    Script(Vec<u8>),
    /// Input for the echo task; `None` is the end of input.
    Cat(mpsc::UnboundedSender<Option<Vec<u8>>>),
    Wait,
    Resize,
    HalfClosed(Vec<u8>),
}

pub struct FakeGuest {
    client_key: PublicKey,
    recorded: Arc<Mutex<Recorded>>,
    channels: HashMap<ChannelId, Behavior>,
    opened: HashMap<ChannelId, Channel<Msg>>,
}

impl FakeGuest {
    pub fn new(client_key: PublicKey, recorded: Arc<Mutex<Recorded>>) -> Self {
        Self {
            client_key,
            recorded,
            channels: HashMap::new(),
            opened: HashMap::new(),
        }
    }
}

impl server::Handler for FakeGuest {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if user == "zoe" && key.public_key.key_data() == self.client_key.key_data() {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.opened.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _originator: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.recorded
            .lock()
            .unwrap()
            .tcpip
            .push((host.to_owned(), port));
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let mut buffer = [0u8; 64];
            if let Ok(count) = stream.read(&mut buffer).await {
                let mut reply = b"echo:".to_vec();
                reply.extend_from_slice(&buffer[..count]);
                let _ = stream.write_all(&reply).await;
                let _ = stream.shutdown().await;
            }
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _pix_width: u32,
        _pix_height: u32,
        modes: &[(russh::Pty, u32)],
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.recorded
            .lock()
            .unwrap()
            .ptys
            .push((term.to_owned(), cols, rows, modes.to_vec()));
        session.channel_success(channel)
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        self.recorded.lock().unwrap().commands.push(command.clone());
        if command.ends_with(" 'refuse'") {
            return session.channel_failure(channel);
        }
        session.channel_success(channel)?;
        if command == "sh -s" || command == "sudo -n sh -s" {
            self.channels.insert(channel, Behavior::Script(Vec::new()));
            return Ok(());
        }
        // A script with its input on stdin runs until it is signalled.
        if command.starts_with("sh -c ") {
            self.channels.insert(channel, Behavior::Wait);
            return Ok(());
        }
        let words = unquote(command.strip_prefix("exec ").unwrap_or(&command));
        let token = words
            .iter()
            .position(|word| word == "-t")
            .map(|index| words[index + 1].clone());
        let separator = words
            .iter()
            .position(|word| word == "--")
            .expect("launcher separator");
        let argv = &words[separator + 2..];
        match argv.first().map(String::as_str) {
            Some("emit") => {
                session.data(channel, argv[1].clone().into_bytes())?;
                session.extended_data(channel, 1, b"warning\n".to_vec())?;
                finish(session, channel, Some(0))?;
            }
            Some("exit") => finish(session, channel, Some(argv[1].parse().unwrap()))?,
            Some("signal") => {
                session.exit_signal_request(channel, Sig::TERM, false, "", "")?;
                finish(session, channel, None)?;
            }
            Some("lost") => finish(session, channel, None)?,
            Some("osc") => {
                let token = if argv.get(2).is_some_and(|flag| flag == "forged") {
                    "forged".to_owned()
                } else {
                    token.expect("PTY sessions carry a token")
                };
                let sequence = format!(
                    "before\x1b]7701;open-url;t={token};u={}\x07after",
                    URL_SAFE_NO_PAD.encode(&argv[1])
                );
                let bytes = sequence.into_bytes();
                // Split the sequence across two packets to exercise buffering.
                session.data(channel, bytes[..15].to_vec())?;
                session.data(channel, bytes[15..].to_vec())?;
                finish(session, channel, Some(0))?;
            }
            Some("cat") => {
                let (_, writer) = self
                    .opened
                    .remove(&channel)
                    .expect("the session channel")
                    .split();
                let (input, mut inputs) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
                tokio::spawn(async move {
                    while let Some(Some(data)) = inputs.recv().await {
                        if writer.data(&data[..]).await.is_err() {
                            return;
                        }
                    }
                    let _ = writer.exit_status(0).await;
                    let _ = writer.eof().await;
                    let _ = writer.close().await;
                });
                self.channels.insert(channel, Behavior::Cat(input));
            }
            Some("wait") => {
                self.channels.insert(channel, Behavior::Wait);
            }
            Some("resize") => {
                self.channels.insert(channel, Behavior::Resize);
            }
            Some("half-close") => {
                session.data(channel, argv[1].clone().into_bytes())?;
                session.eof(channel)?;
                self.channels
                    .insert(channel, Behavior::HalfClosed(Vec::new()));
            }
            other => panic!("unexpected behaviour {other:?}"),
        }
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        match self.channels.get_mut(&channel) {
            Some(Behavior::Script(script)) => script.extend_from_slice(data),
            Some(Behavior::Cat(input)) => {
                let _ = input.send(Some(data.to_vec()));
            }
            Some(Behavior::HalfClosed(input)) => input.extend_from_slice(data),
            _ => {}
        }
        Ok(())
    }

    async fn channel_close(
        &mut self,
        _channel: ChannelId,
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.recorded.lock().unwrap().closed += 1;
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        match self.channels.get(&channel).cloned() {
            Some(Behavior::Script(script)) => {
                let handle = session.handle();
                tokio::spawn(async move {
                    let output = tokio::process::Command::new("/bin/sh")
                        .arg("-c")
                        .arg(String::from_utf8_lossy(&script).into_owned())
                        .kill_on_drop(true)
                        .output()
                        .await
                        .unwrap();
                    let _ = handle.data(channel, output.stdout).await;
                    let _ = handle.extended_data(channel, 1, output.stderr).await;
                    let code = output.status.code().unwrap_or(255) as u32;
                    let _ = handle.exit_status_request(channel, code).await;
                    let _ = handle.eof(channel).await;
                    let _ = handle.close(channel).await;
                });
            }
            Some(Behavior::Cat(input)) => {
                let _ = input.send(None);
            }
            Some(Behavior::HalfClosed(input)) => {
                let code = u32::from(input != b"final response");
                session.exit_status_request(channel, code)?;
                session.close(channel)?;
            }
            _ => {}
        }
        Ok(())
    }

    async fn signal(
        &mut self,
        channel: ChannelId,
        signal: Sig,
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.recorded
            .lock()
            .unwrap()
            .signals
            .push(format!("{signal:?}"));
        if matches!(self.channels.get(&channel), Some(Behavior::Wait)) {
            session.exit_signal_request(channel, signal, true, "", "")?;
            finish(session, channel, None)?;
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        cols: u32,
        rows: u32,
        _pix_width: u32,
        _pix_height: u32,
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.recorded
            .lock()
            .unwrap()
            .window_changes
            .push((cols, rows));
        if matches!(self.channels.get(&channel), Some(Behavior::Resize)) {
            session.data(channel, format!("resized {cols}x{rows}").into_bytes())?;
            finish(session, channel, Some(0))?;
        }
        Ok(())
    }
}

fn finish(
    session: &mut ServerSession,
    channel: ChannelId,
    code: Option<u32>,
) -> Result<(), russh::Error> {
    if let Some(code) = code {
        session.exit_status_request(channel, code)?;
    }
    session.eof(channel)?;
    session.close(channel)
}

/// Splits our own single-quoted command lines back into words.
fn unquote(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\'' => in_quotes = !in_quotes,
            '\\' if !in_quotes => current.push(chars.next().unwrap()),
            ' ' if !in_quotes => words.push(std::mem::take(&mut current)),
            other => current.push(other),
        }
    }
    words.push(current);
    words
}
