//! Bytes only, for a program that speaks its own protocol over this one's standard input and
//! output: `ssh` running `cm ssh-proxy` as its `ProxyCommand`.

use cm_client::SshTunnel;
use cm_proto::ApiError;
use tokio::io::AsyncWriteExt;

use super::{Outgoing, read_stdin};
use crate::i18n::Texts;

/// How a tunnel ended without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// The far side closed the connection.
    Closed,
    /// Whoever read our output has gone away, as with a broken pipe.
    OutputGone,
}

/// Sends standard input to the tunnel until end of input, and what the tunnel carries back to
/// standard output until the far side closes it; either direction may end first. Writes
/// nothing else to standard output and nothing at all to standard error.
///
/// Signals are left alone: `ssh` ends its `ProxyCommand` with a hangup, which must end this
/// program rather than be passed on.
pub(crate) async fn run(texts: Texts, mut tunnel: SshTunnel) -> Result<End, ApiError> {
    let control = tunnel.control();
    let _outgoing = Outgoing::start(control.clone(), read_stdin(), true, false, texts);
    let mut stdout = tokio::io::stdout();
    while let Some(chunk) = tunnel.next_chunk().await {
        let bytes = chunk?;
        if stdout.write_all(&bytes).await.is_err() || stdout.flush().await.is_err() {
            let _ = control.close().await;
            return Ok(End::OutputGone);
        }
    }
    Ok(End::Closed)
}
