//! Opening the relay socket in a task of its own: the access token, the upgrade, and one
//! more try with a renewed token when the relay refused the first.

use zeroize::Zeroizing;

use super::link::Failure;
use crate::remote::link::{Next, after_refusal};
use crate::remote::relay::{Credentials, Heartbeat, connect, pump, relay_url};

pub(super) async fn open(
    server: &dyn crate::remote::server::MemberServer,
    transport: &dyn crate::remote::relay::Transport,
    stale: Option<Zeroizing<String>>,
) -> Result<(pump::SocketHandle, Zeroizing<String>), Failure> {
    let url = server
        .url()
        .and_then(|url| relay_url(&url))
        .ok_or_else(|| Failure::Access(cm_proto::ApiError::invalid_request("no account server")))?;
    let device = server
        .device()
        .ok_or_else(|| Failure::Access(cm_proto::ApiError::invalid_request("no device id")))?
        .to_string();
    let mut token = server
        .access(stale.as_deref().map(String::as_str))
        .await
        .map_err(Failure::Access)?;
    let mut has_renewed = stale.is_some();
    loop {
        let credentials = Credentials {
            token: &token,
            device: &device,
        };
        match connect(transport, &url, credentials).await {
            Ok(socket) => return Ok((pump::spawn(socket, Heartbeat::RELAY), token)),
            Err(error) if !has_renewed && after_refusal(&error, false) == Next::RenewNow => {
                has_renewed = true;
                token = server
                    .access(Some(token.as_str()))
                    .await
                    .map_err(Failure::Access)?;
            }
            Err(error) => return Err(Failure::Connect(error)),
        }
    }
}
