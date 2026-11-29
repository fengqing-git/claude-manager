use crate::children::ChildRegistry;
use std::io;
use std::time::Duration;
use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
use tokio_util::sync::CancellationToken;

pub(crate) fn install(shutdown: CancellationToken, children: ChildRegistry) -> io::Result<()> {
    let mut interrupt = ctrl_c()?;
    let mut terminate = ctrl_break()?;
    let mut close = ctrl_close()?;
    let mut logoff = ctrl_logoff()?;
    let mut system_shutdown = ctrl_shutdown()?;
    tokio::spawn(async move {
        let mut received = 0;
        loop {
            tokio::select! {
                _ = interrupt.recv() => {},
                _ = terminate.recv() => {},
                _ = close.recv() => {},
                _ = logoff.recv() => {},
                _ = system_shutdown.recv() => {},
            }
            received += 1;
            if received == 1 {
                shutdown.cancel();
            } else {
                children.stop_all(Duration::ZERO);
                std::process::exit(1);
            }
        }
    });
    Ok(())
}
