//! Starting the proxy engine until its inbound answers: a free loopback port, fresh credentials, and
//! a SOCKS5 handshake with them within a few seconds. A port taken in the meantime means
//! another try on another port.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use cm_instance::ProxyConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::config::{self, ConfigError, Inbound, Node};
use super::process::{Exit, OutputKind, Process};
use super::program::Program;
use crate::children::ChildRegistry;

/// How long the inbound may take to answer a handshake.
const READY_LIMIT: Duration = Duration::from_secs(5);
/// Between handshake attempts while the engine starts (it usually listens within 50 ms).
const READY_POLL: Duration = Duration::from_millis(20);
/// One handshake attempt.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(1);
/// Launches tried when the chosen port keeps getting taken.
const PORT_ATTEMPTS: usize = 3;

/// What every launch needs.
pub(super) struct Launcher {
    pub(super) program: Program,
    pub(super) children: Option<ChildRegistry>,
    pub(super) work_dir: PathBuf,
}

/// A process whose inbound answers.
pub(super) struct Running {
    pub(super) process: Process,
    pub(super) endpoint: ProxyConfig,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum LaunchError {
    #[error("the proxy engine is not installed")]
    Missing,
    #[error("no free local port")]
    Port(#[source] io::Error),
    #[error("no random credentials")]
    Random(#[source] getrandom::Error),
    #[error("the configuration could not be made")]
    Config(#[source] ConfigError),
    #[error("the proxy engine could not be started")]
    Spawn(#[source] io::Error),
    #[error("the proxy engine stopped while starting")]
    Exited(Exit),
    #[error("the proxy engine did not answer in time")]
    NotReady,
    #[error("every local port tried was taken")]
    PortsTaken,
}

impl Launcher {
    pub(super) async fn launch(&self, node: &Node) -> Result<Running, LaunchError> {
        let program = self.program.find().ok_or(LaunchError::Missing)?;
        for _ in 0..PORT_ATTEMPTS {
            let inbound = Inbound::generate(free_port().map_err(LaunchError::Port)?)
                .map_err(LaunchError::Random)?;
            let config = config::build(node, &inbound).map_err(LaunchError::Config)?;
            let mut process =
                Process::spawn(&program, &config, &self.work_dir, self.children.as_ref())
                    .await
                    .map_err(LaunchError::Spawn)?;
            drop(config);
            match ready(&mut process, &inbound).await {
                Ready::Answered => {
                    return Ok(Running {
                        process,
                        endpoint: inbound.proxy_config(),
                    });
                }
                Ready::Exited(exit) if exit.output.kind == OutputKind::PortInUse => {
                    tracing::debug!(
                        port = inbound.port,
                        "the proxy engine's port was taken; trying another"
                    );
                }
                Ready::Exited(exit) => return Err(LaunchError::Exited(exit)),
                Ready::TimedOut => {
                    process.stop().await;
                    return Err(LaunchError::NotReady);
                }
            }
        }
        Err(LaunchError::PortsTaken)
    }
}

enum Ready {
    Answered,
    Exited(Exit),
    TimedOut,
}

async fn ready(process: &mut Process, inbound: &Inbound) -> Ready {
    let deadline = Instant::now() + READY_LIMIT;
    loop {
        if let Some(exit) = process.try_exit().await {
            return Ready::Exited(exit);
        }
        if handshake(inbound).await.is_ok() {
            return Ready::Answered;
        }
        if Instant::now() >= deadline {
            return Ready::TimedOut;
        }
        tokio::time::sleep(READY_POLL).await;
    }
}

/// A SOCKS5 greeting and RFC 1929 sign-in with the launch's credentials, nothing more.
pub(super) async fn handshake(inbound: &Inbound) -> io::Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, inbound.port));
    let attempt = async {
        let mut stream = TcpStream::connect(address).await?;
        stream.write_all(&[5, 1, 2]).await?;
        let mut reply = [0u8; 2];
        stream.read_exact(&mut reply).await?;
        if reply != [5, 2] {
            return Err(io::Error::other("the inbound refused password sign-in"));
        }
        let username = inbound.username().as_bytes();
        let password = inbound.password().as_bytes();
        let (Ok(username_len), Ok(password_len)) =
            (u8::try_from(username.len()), u8::try_from(password.len()))
        else {
            return Err(io::Error::other("the credentials are too long"));
        };
        let mut request = Zeroizing::new(Vec::with_capacity(3 + username.len() + password.len()));
        request.push(1);
        request.push(username_len);
        request.extend_from_slice(username);
        request.push(password_len);
        request.extend_from_slice(password);
        stream.write_all(&request).await?;
        stream.read_exact(&mut reply).await?;
        if reply == [1, 0] {
            Ok(())
        } else {
            Err(io::Error::other("the inbound refused the credentials"))
        }
    };
    tokio::time::timeout(HANDSHAKE_LIMIT, attempt)
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

/// A loopback port nothing listens on right now.
fn free_port() -> io::Result<u16> {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}
