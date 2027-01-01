//! An SSH connection to the VM; every session is a channel on one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use russh::client::{self, ChannelOpenHandle, Handle, Msg};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{Channel, ChannelOpenFailure, ChannelStream, Disconnect};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

use crate::error::GuestError;
use crate::read_ahead::read_ahead;

const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const KEEPALIVE_MAX: usize = 3;

/// Credentials for one instance: our key, and the only host key we accept.
pub struct GuestAuth {
    pub user: String,
    pub client_key: PrivateKey,
    pub host_key: PublicKey,
}

impl std::fmt::Debug for GuestAuth {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GuestAuth")
            .field("user", &self.user)
            .field("host_key", &self.host_key.fingerprint(Default::default()))
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectReason {
    /// The guest ended the connection, typically while shutting down.
    ByGuest(String),
    /// The transport failed or keepalives went unanswered.
    Failed(String),
}

#[derive(Clone)]
pub struct GuestClient {
    inner: Arc<Inner>,
}

struct Inner {
    handle: Handle<Verifier>,
    disconnect: watch::Receiver<Option<DisconnectReason>>,
}

impl GuestClient {
    /// Runs the SSH handshake over `io` (normally a vsock stream) and authenticates.
    pub async fn connect<S>(io: S, auth: &GuestAuth) -> Result<Self, GuestError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let config = Arc::new(client::Config {
            keepalive_interval: Some(KEEPALIVE_INTERVAL),
            keepalive_max: KEEPALIVE_MAX,
            inactivity_timeout: None,
            ..client::Config::default()
        });
        let host_key_rejected = Arc::new(AtomicBool::new(false));
        let (disconnect_sender, disconnect) = watch::channel(None);
        let verifier = Verifier {
            expected: auth.host_key.clone(),
            rejected: Arc::clone(&host_key_rejected),
            disconnect: disconnect_sender,
        };
        let io = read_ahead(io);
        let mut handle = match client::connect_stream(config, io, verifier).await {
            Ok(handle) => handle,
            Err(_) if host_key_rejected.load(Ordering::SeqCst) => {
                return Err(GuestError::HostKeyMismatch);
            }
            Err(error) => return Err(error.into()),
        };
        let key = PrivateKeyWithHashAlg::new(Arc::new(auth.client_key.clone()), None);
        if !handle
            .authenticate_publickey(auth.user.clone(), key)
            .await?
            .success()
        {
            return Err(GuestError::AuthRejected);
        }
        Ok(Self {
            inner: Arc::new(Inner { handle, disconnect }),
        })
    }

    /// Resolves once the connection is gone, with the reason.
    pub async fn closed(&self) -> DisconnectReason {
        let mut receiver = self.inner.disconnect.clone();
        match receiver.wait_for(Option::is_some).await {
            Ok(reason) => reason
                .clone()
                .unwrap_or_else(|| DisconnectReason::Failed("connection ended".into())),
            Err(_) => DisconnectReason::Failed("the connection task ended".into()),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.inner.handle.is_closed()
    }

    /// Ends the connection politely; sessions on it end too.
    pub async fn disconnect(&self) -> Result<(), GuestError> {
        self.inner
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await
            .map_err(GuestError::from)
    }

    /// Tunnels to `localhost:<port>` inside the guest (e.g. an OAuth callback listener).
    pub async fn open_tcp(&self, port: u16) -> Result<ChannelStream<Msg>, GuestError> {
        let channel = self
            .inner
            .handle
            .channel_open_direct_tcpip("localhost", u32::from(port), "127.0.0.1", 0)
            .await?;
        Ok(channel.into_stream())
    }

    /// Tunnels to the guest's fixed IPv4 loopback without guest name resolution.
    pub async fn open_ipv4_loopback(&self, port: u16) -> Result<ChannelStream<Msg>, GuestError> {
        if port == 0 {
            return Err(GuestError::invalid("TCP port", "must be nonzero"));
        }
        let channel = self
            .inner
            .handle
            .channel_open_direct_tcpip("127.0.0.1", u32::from(port), "127.0.0.1", 0)
            .await?;
        Ok(channel.into_stream())
    }

    pub(crate) async fn open_session(&self) -> Result<russh::Channel<Msg>, GuestError> {
        Ok(self.inner.handle.channel_open_session().await?)
    }
}

struct Verifier {
    expected: PublicKey,
    rejected: Arc<AtomicBool>,
    disconnect: watch::Sender<Option<DisconnectReason>>,
}

impl client::Handler for Verifier {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        offered: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // Only the instance's own host key is trusted; certificates never are.
        let is_expected = matches!(
            offered,
            PublicKeyOrCertificate::PublicKey { key, .. } if key.key_data() == self.expected.key_data()
        );
        if !is_expected {
            self.rejected.store(true, Ordering::SeqCst);
            tracing::warn!("the guest offered an unexpected host key");
        }
        Ok(is_expected)
    }

    // The guest never gets to open channels towards the host: russh accepts these by
    // default, which would let a compromised guest push sessions, X11, agent or port
    // forwarding traffic at the daemon.

    async fn server_channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "session").await;
        Ok(())
    }

    async fn server_channel_open_direct_tcpip(
        &mut self,
        _channel: Channel<Msg>,
        _host_to_connect: &str,
        _port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "direct-tcpip").await;
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        _channel: Channel<Msg>,
        _connected_address: &str,
        _connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "forwarded-tcpip").await;
        Ok(())
    }

    async fn server_channel_open_direct_streamlocal(
        &mut self,
        _channel: Channel<Msg>,
        _socket_path: &str,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "direct-streamlocal").await;
        Ok(())
    }

    async fn server_channel_open_forwarded_streamlocal(
        &mut self,
        _channel: Channel<Msg>,
        _socket_path: &str,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "forwarded-streamlocal").await;
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "agent").await;
        Ok(())
    }

    async fn server_channel_open_x11(
        &mut self,
        _channel: Channel<Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply, "x11").await;
        Ok(())
    }

    async fn disconnected(
        &mut self,
        reason: client::DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        let reason = match reason {
            client::DisconnectReason::ReceivedDisconnect(info) => {
                DisconnectReason::ByGuest(info.message)
            }
            client::DisconnectReason::Error(error) => DisconnectReason::Failed(error.to_string()),
        };
        tracing::debug!(?reason, "guest connection closed");
        self.disconnect.send_replace(Some(reason));
        Ok(())
    }
}

async fn refuse(reply: ChannelOpenHandle, kind: &'static str) {
    tracing::warn!(
        kind,
        "the guest tried to open a channel to the host; refused"
    );
    reply
        .reject(ChannelOpenFailure::AdministrativelyProhibited)
        .await;
}
