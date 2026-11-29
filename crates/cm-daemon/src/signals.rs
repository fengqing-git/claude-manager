use std::io;
use std::time::Duration;

#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::children::ChildRegistry;

/// SIGTERM or SIGINT starts a graceful shutdown; a second one stops every child at once and
/// exits with status 1. SIGHUP is ignored.
#[cfg(unix)]
pub(crate) fn install(shutdown: CancellationToken, children: ChildRegistry) -> io::Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;
    tokio::spawn(async move {
        let mut received = 0;
        loop {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
                _ = hangup.recv() => continue,
            }
            received += 1;
            if received == 1 {
                tracing::info!("shutting down");
                shutdown.cancel();
            } else {
                tracing::warn!("second signal, stopping immediately");
                children.stop_all(Duration::ZERO);
                std::process::exit(1);
            }
        }
    });
    Ok(())
}

#[cfg(windows)]
pub(crate) fn install(shutdown: CancellationToken, children: ChildRegistry) -> io::Result<()> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    let mut close = tokio::signal::windows::ctrl_close()?;
    let mut logout = tokio::signal::windows::ctrl_logoff()?;
    let mut stop = tokio::signal::windows::ctrl_shutdown()?;
    tokio::spawn(async move {
        let mut received = false;
        loop {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = close.recv() => {}
                _ = logout.recv() => {}
                _ = stop.recv() => {}
            }
            if received {
                children.stop_all(Duration::ZERO);
                std::process::exit(1);
            }
            received = true;
            shutdown.cancel();
        }
    });
    Ok(())
}
