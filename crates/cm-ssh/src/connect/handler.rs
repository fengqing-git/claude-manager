//! The russh client handler: host key check, negotiated algorithms, and refusing every
//! channel the server tries to open towards us.

use std::sync::{Arc, Mutex};

use russh::client::{self, ChannelOpenHandle, Msg};
use russh::keys::PublicKeyOrCertificate;
use russh::{Channel, ChannelOpenFailure};

use crate::keys::HostKey;
use crate::route::HostKeyCheck;

/// What the handshake learned, read after `connect_stream` returns.
#[derive(Debug, Default)]
pub(crate) struct Learned {
    pub(crate) presented: Option<HostKey>,
    pub(crate) server_version: String,
    pub(crate) cipher: String,
}

pub(crate) struct ClientHandler {
    check: HostKeyCheck,
    learned: Arc<Mutex<Learned>>,
}

impl ClientHandler {
    pub(crate) fn new(check: HostKeyCheck) -> (Self, Arc<Mutex<Learned>>) {
        let learned = Arc::new(Mutex::new(Learned::default()));
        (
            Self {
                check,
                learned: Arc::clone(&learned),
            },
            learned,
        )
    }

    fn learn(&self, update: impl FnOnce(&mut Learned)) {
        if let Ok(mut learned) = self.learned.lock() {
            update(&mut learned);
        }
    }
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        offered: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // Certificates are never trusted: we only pin plain keys the user confirmed.
        let PublicKeyOrCertificate::PublicKey { key, .. } = offered else {
            return Ok(false);
        };
        let presented = HostKey::from_public(key.clone());
        let is_trusted = match &self.check {
            HostKeyCheck::Expect(expected) => expected.matches(key),
            HostKeyCheck::Unknown => false,
        };
        self.learn(|learned| learned.presented = Some(presented));
        Ok(is_trusted)
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let version = String::from_utf8_lossy(session.remote_sshid())
            .trim()
            .chars()
            .take(256)
            .collect::<String>();
        let cipher = names.cipher.as_ref().to_owned();
        self.learn(|learned| {
            learned.server_version = version;
            learned.cipher = cipher;
        });
        Ok(())
    }

    // The server never gets to open channels towards us: no agent, X11 or remote forwards.

    async fn server_channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await;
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
        refuse(reply).await;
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
        refuse(reply).await;
        Ok(())
    }

    async fn server_channel_open_direct_streamlocal(
        &mut self,
        _channel: Channel<Msg>,
        _socket_path: &str,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await;
        Ok(())
    }

    async fn server_channel_open_forwarded_streamlocal(
        &mut self,
        _channel: Channel<Msg>,
        _socket_path: &str,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await;
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await;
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
        refuse(reply).await;
        Ok(())
    }
}

async fn refuse(reply: ChannelOpenHandle) {
    tracing::debug!("the server tried to open a channel to us; refused");
    reply
        .reject(ChannelOpenFailure::AdministrativelyProhibited)
        .await;
}
