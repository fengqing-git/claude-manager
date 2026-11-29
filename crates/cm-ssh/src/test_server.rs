//! An in-process SSH server for tests (feature `test-support`): key sign-in, password
//! (rejected, like `PasswordAuthentication no`) then keyboard-interactive, scripted
//! commands, a terminal that echoes, and direct-tcpip (with a local echo server to reach).
//!
//! Commands: `echo` (stdin back, exit 0), `exit N` (stderr `failing` unless 0), `spam N`
//! (N bytes of `x`), `signal` (killed by TERM), `hang` (never ends), `sh …` (records the
//! command and its stdin in [`State::scripts`], exit 0), anything else exit 127. A shell on a
//! terminal prints `shell <term> <cols>x<rows>\n` and then echoes.

use std::borrow::Cow;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Response, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet, Sig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::keys::HostKey;
use crate::route::{Credentials, Hop, HostKeyCheck, Route, Transport};

pub const PASSWORD: &str = "correct horse";

#[derive(Default)]
pub struct State {
    pub connections: AtomicUsize,
    pub auth_attempts: AtomicUsize,
    pub keyboard_interactive: AtomicUsize,
    pub tunnels: AtomicUsize,
    pub resizes: Mutex<Vec<(u32, u32)>>,
    /// Signature algorithms of accepted key sign-ins, e.g. `"rsa-sha2-512"`.
    pub signatures: Mutex<Vec<String>>,
    /// `sh -c` commands with the input they received.
    pub scripts: Mutex<Vec<(String, Vec<u8>)>>,
}

pub struct FakeServer {
    pub address: SocketAddr,
    pub host_key: HostKey,
    /// The only key it accepts, for user `zoe`.
    pub client_key: PrivateKey,
    /// A local TCP echo server, as a `direct_tcpip` target.
    pub echo_port: u16,
    pub state: Arc<State>,
}

impl FakeServer {
    pub async fn start() -> std::io::Result<Self> {
        Self::start_with_client_key(crate::generate_ed25519()).await
    }

    /// A server that accepts `client_key` (any algorithm) for `zoe`.
    pub async fn start_with_client_key(client_key: PrivateKey) -> std::io::Result<Self> {
        let host_private = crate::generate_ed25519();
        let host_key = HostKey::from_public(host_private.public_key().clone());
        let state = Arc::new(State::default());
        let config = Arc::new(server::Config {
            keys: vec![host_private],
            auth_rejection_time: Duration::ZERO,
            auth_rejection_time_initial: Some(Duration::ZERO),
            inactivity_timeout: None,
            methods: MethodSet::from(
                &[
                    MethodKind::PublicKey,
                    MethodKind::Password,
                    MethodKind::KeyboardInteractive,
                ][..],
            ),
            ..server::Config::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let (accepted_state, client_public) = (Arc::clone(&state), client_key.public_key().clone());
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                accepted_state.connections.fetch_add(1, Ordering::SeqCst);
                let handler = Handler {
                    client_key: client_public.clone(),
                    state: Arc::clone(&accepted_state),
                    opened: HashMap::new(),
                    behaviors: HashMap::new(),
                    pty: None,
                };
                let config = Arc::clone(&config);
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(config, socket, handler).await {
                        let _ = session.await;
                    }
                });
            }
        });
        let echo = TcpListener::bind("127.0.0.1:0").await?;
        let echo_port = echo.local_addr()?.port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = echo.accept().await {
                tokio::spawn(async move {
                    let mut data = Vec::new();
                    let _ = socket.read_to_end(&mut data).await;
                    let _ = socket.write_all(&data).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        Ok(Self {
            address,
            host_key,
            client_key,
            echo_port,
            state,
        })
    }

    /// One hop to this server as `zoe` with `credentials`.
    pub fn route(&self, credentials: Credentials, host_key: HostKeyCheck) -> Route {
        Route {
            transport: Transport::Direct,
            hops: vec![Hop {
                host: "127.0.0.1".into(),
                port: self.address.port(),
                user: "zoe".into(),
                credentials,
                host_key,
            }],
        }
    }

    /// Signing in with [`Self::client_key`] and the right host key.
    pub fn key_route(&self) -> Route {
        self.route(
            Credentials::Key(Arc::new(self.client_key.clone())),
            HostKeyCheck::Expect(self.host_key.clone()),
        )
    }
}

enum Behavior {
    /// Echo input back, then exit 0; a terminal prints a banner first.
    Echo(mpsc::UnboundedSender<Option<Vec<u8>>>),
    /// Collect input for a `sh -c` script; record it at EOF.
    Script(String, Vec<u8>),
}

struct Handler {
    client_key: russh::keys::PublicKey,
    state: Arc<State>,
    opened: HashMap<ChannelId, Channel<Msg>>,
    behaviors: HashMap<ChannelId, Behavior>,
    pty: Option<(String, u32, u32)>,
}

impl Handler {
    fn echo(&mut self, channel: ChannelId, banner: Option<String>) {
        let Some(opened) = self.opened.remove(&channel) else {
            return;
        };
        let (_, writer) = opened.split();
        let (input, mut inputs) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
        tokio::spawn(async move {
            if let Some(banner) = banner {
                let _ = writer.data(banner.as_bytes()).await;
            }
            while let Some(Some(data)) = inputs.recv().await {
                if writer.data(&data[..]).await.is_err() {
                    return;
                }
            }
            let _ = writer.exit_status(0).await;
            let _ = writer.eof().await;
            let _ = writer.close().await;
        });
        self.behaviors.insert(channel, Behavior::Echo(input));
    }
}

impl server::Handler for Handler {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.state.auth_attempts.fetch_add(1, Ordering::SeqCst);
        if user == "zoe" && key.public_key.key_data() == self.client_key.key_data() {
            self.state
                .signatures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(key.algorithm.as_str().to_owned());
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_password(&mut self, _user: &str, _password: &str) -> Result<Auth, Self::Error> {
        self.state.auth_attempts.fetch_add(1, Ordering::SeqCst);
        // Like `PasswordAuthentication no` with PAM behind keyboard-interactive.
        Ok(Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
            partial_success: false,
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        match response {
            None => Ok(Auth::Partial {
                name: Cow::Borrowed(""),
                instructions: Cow::Borrowed(""),
                prompts: Cow::Owned(vec![(Cow::Borrowed("Password: "), false)]),
            }),
            Some(mut answers) => {
                self.state
                    .keyboard_interactive
                    .fetch_add(1, Ordering::SeqCst);
                let answer = answers.next().unwrap_or_default();
                if user == "zoe" && answer == PASSWORD.as_bytes() {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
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
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.state.tunnels.fetch_add(1, Ordering::SeqCst);
        let Ok(mut target) = tokio::net::TcpStream::connect((host, port as u16)).await else {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        _channel: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.pty = Some((term.to_owned(), cols, rows));
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let banner = self
            .pty
            .take()
            .map(|(term, cols, rows)| format!("shell {term} {cols}x{rows}\n"));
        self.echo(channel, banner);
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        session.channel_success(channel)?;
        let mut words = command.split_whitespace();
        match words.next() {
            Some("echo") => self.echo(channel, None),
            Some("exit") => {
                let code: u32 = words.next().and_then(|code| code.parse().ok()).unwrap_or(0);
                if code != 0 {
                    session.extended_data(channel, 1, b"failing\n".to_vec())?;
                }
                finish(session, channel, Some(code))?;
            }
            Some("spam") => {
                let count: usize = words
                    .next()
                    .and_then(|count| count.parse().ok())
                    .unwrap_or(0);
                session.data(channel, vec![b'x'; count])?;
                finish(session, channel, Some(0))?;
            }
            Some("signal") => {
                session.exit_signal_request(channel, Sig::TERM, false, "", "")?;
                finish(session, channel, None)?;
            }
            Some("hang") => {}
            Some("sh") => {
                self.behaviors
                    .insert(channel, Behavior::Script(command, Vec::new()));
            }
            _ => finish(session, channel, Some(127))?,
        }
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        match self.behaviors.get_mut(&channel) {
            Some(Behavior::Echo(input)) => {
                let _ = input.send(Some(data.to_vec()));
            }
            Some(Behavior::Script(_, input)) => input.extend_from_slice(data),
            None => {}
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match self.behaviors.remove(&channel) {
            Some(Behavior::Echo(input)) => {
                let _ = input.send(None);
            }
            Some(Behavior::Script(command, input)) => {
                self.state
                    .scripts
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((command, input));
                finish(session, channel, Some(0))?;
            }
            None => {}
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        cols: u32,
        rows: u32,
        _pix_width: u32,
        _pix_height: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.state
            .resizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((cols, rows));
        Ok(())
    }
}

fn finish(
    session: &mut Session,
    channel: ChannelId,
    code: Option<u32>,
) -> Result<(), russh::Error> {
    if let Some(code) = code {
        session.exit_status_request(channel, code)?;
    }
    session.eof(channel)?;
    session.close(channel)
}
