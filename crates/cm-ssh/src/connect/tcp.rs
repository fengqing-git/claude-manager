//! TCP to the first hop or the proxy: every resolved address in turn, no Nagle, keepalive.

use std::time::Duration;

use socket2::{SockRef, TcpKeepalive};
use tokio::net::TcpStream;

use crate::error::Error;

const TCP_KEEPALIVE: Duration = Duration::from_secs(30);

pub(crate) async fn connect(host: &str, port: u16) -> Result<TcpStream, Error> {
    let addresses = tokio::net::lookup_host((host, port))
        .await
        .map_err(|error| connect_error(host, format!("could not resolve: {error}")))?;
    let mut last_error = None;
    for address in addresses {
        match TcpStream::connect(address).await {
            Ok(stream) => {
                tune(&stream);
                return Ok(stream);
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(connect_error(
        host,
        last_error.map_or_else(|| "no address".to_owned(), |error| error.to_string()),
    ))
}

fn tune(stream: &TcpStream) {
    if let Err(error) = stream.set_nodelay(true) {
        tracing::debug!(%error, "could not turn off Nagle");
    }
    let keepalive = TcpKeepalive::new()
        .with_time(TCP_KEEPALIVE)
        .with_interval(TCP_KEEPALIVE);
    if let Err(error) = SockRef::from(stream).set_tcp_keepalive(&keepalive) {
        tracing::debug!(%error, "could not turn on TCP keepalive");
    }
}

pub(crate) fn connect_error(host: &str, detail: impl Into<String>) -> Error {
    Error::Connect {
        host: host.to_owned(),
        detail: detail.into(),
    }
}
