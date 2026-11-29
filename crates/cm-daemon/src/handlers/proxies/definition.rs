//! What a proxy is, as the add and edit forms give it: a share link or Xray outbound JSON,
//! or a SOCKS5 server's address and credentials. Its secret lives in the secret store: SOCKS5
//! credentials as `proxy:<id>`, an Xray node as `proxy-core:<id>`.

use std::num::NonZeroU16;
use std::sync::Arc;

use cm_model::{Host, Proxy, ProxyCredentials, ProxyId, ProxyProtocol, ValidationError};
use cm_proto::{ApiError, ErrorCode};
use cm_proxy_link::LinkSecret;
use zeroize::Zeroizing;

use super::{keychain, link_error};
use crate::daemon::Daemon;
use crate::errors::api;

/// A proxy's protocol, server and secret, checked.
pub(super) struct Definition {
    pub(super) protocol: ProxyProtocol,
    pub(super) host: Host,
    pub(super) port: NonZeroU16,
    pub(super) detail: Option<String>,
    pub(super) secret: LinkSecret,
}

impl Definition {
    /// From a share link or Xray JSON, which defines the whole proxy.
    pub(super) fn from_link(link: &str) -> Result<Self, ApiError> {
        let parsed = cm_proxy_link::parse(link).map_err(link_error)?;
        // What runs where is decided by the secret; the protocol stored must agree with it.
        let is_core = matches!(parsed.secret, LinkSecret::Core(_));
        if is_core == parsed.protocol.is_native() {
            return Err(ApiError::new(
                ErrorCode::ProxyLinkInvalid,
                "this kind of proxy link is not supported",
            ));
        }
        Ok(Self {
            protocol: parsed.protocol,
            host: parsed.host,
            port: parsed.port,
            // Only ever shown: a description that breaks the rules is left out.
            detail: parsed
                .detail
                .filter(|detail| Proxy::is_valid_detail(detail)),
            secret: parsed.secret,
        })
    }

    /// A SOCKS5 server's address and credentials.
    pub(super) fn socks(
        host: &str,
        port: u16,
        credentials: Option<ProxyCredentials>,
    ) -> Result<Self, ApiError> {
        let host = Host::parse(host).map_err(api)?;
        let port = NonZeroU16::new(port).ok_or_else(|| api(ValidationError::Port))?;
        if let Some(credentials) = &credentials {
            credentials.validate().map_err(api)?;
        }
        Ok(Self {
            protocol: ProxyProtocol::Socks5,
            host,
            port,
            detail: None,
            secret: LinkSecret::Socks(credentials),
        })
    }

    /// From the create or update parameters: a link, or the address and credentials. A link
    /// stands alone; anything else given with it is refused rather than ignored.
    pub(super) fn from_params(
        link: Option<&str>,
        is_address_given: bool,
        host: &str,
        port: u16,
        credentials: Option<ProxyCredentials>,
    ) -> Result<Self, ApiError> {
        match link {
            Some(_) if is_address_given => Err(ApiError::invalid_request(
                "a proxy link replaces the host, port and credentials; leave them out",
            )),
            Some(link) => Self::from_link(link),
            None => Self::socks(host, port, credentials),
        }
    }

    /// Only SOCKS5 user names and passwords count; a node's secrets are part of it.
    pub(super) fn has_credentials(&self) -> bool {
        matches!(self.secret, LinkSecret::Socks(Some(_)))
    }

    /// Writes everything but the proxy's id, name and times onto `proxy`.
    pub(super) fn describe(&self, proxy: &mut Proxy) {
        proxy.protocol = self.protocol;
        proxy.host = self.host.clone();
        proxy.port = self.port;
        proxy.detail = self.detail.clone();
        proxy.has_credentials = self.has_credentials();
    }
}

/// Stores the secret of a new proxy. A SOCKS5 proxy without credentials has none.
pub(super) async fn save_secret(
    daemon: &Daemon,
    id: ProxyId,
    secret: &LinkSecret,
) -> Result<(), ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    match secret {
        LinkSecret::Socks(None) => Ok(()),
        LinkSecret::Socks(Some(credentials)) => {
            let credentials = credentials.clone();
            keychain(move || secrets.set_proxy_credentials(id, &credentials)).await
        }
        LinkSecret::Core(spec) => {
            let json = Zeroizing::new(spec.as_json().as_bytes().to_vec());
            keychain(move || secrets.set_proxy_core(id, &json)).await
        }
    }
}

/// The node stored for a proxy, to put back if replacing it fails half way.
pub(super) async fn stored_core(
    daemon: &Daemon,
    id: ProxyId,
) -> Result<Option<Zeroizing<Vec<u8>>>, ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    keychain(move || secrets.proxy_core(id)).await
}

/// Puts back the node `previous`, or removes the one just written; logs rather than fails,
/// since the error that led here is the one to report.
pub(super) async fn restore_core(
    daemon: &Daemon,
    id: ProxyId,
    previous: Option<Zeroizing<Vec<u8>>>,
) {
    let secrets = Arc::clone(&daemon.secrets);
    let restored = keychain(move || match previous {
        Some(json) => secrets.set_proxy_core(id, &json),
        None => secrets.delete_proxy_core(id),
    })
    .await;
    if let Err(error) = restored {
        tracing::warn!(proxy = %id, code = %error.code, "could not put back a proxy's settings");
    }
}

/// Removes a node, logging rather than failing: nothing reads it any more.
pub(crate) async fn forget_core(daemon: &Daemon, id: ProxyId) {
    let secrets = Arc::clone(&daemon.secrets);
    if let Err(error) = keychain(move || secrets.delete_proxy_core(id)).await {
        tracing::warn!(proxy = %id, code = %error.code, "could not remove a proxy's settings");
    }
}
