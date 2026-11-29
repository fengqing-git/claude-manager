use std::io;

pub(crate) enum SignalKind {
    Interrupt,
    Terminate,
    Hangup,
    Resize,
    Continue,
}

#[cfg(unix)]
pub(crate) type SignalStream = tokio::signal::unix::Signal;

#[cfg(unix)]
pub(crate) fn signal(kind: SignalKind) -> io::Result<SignalStream> {
    use tokio::signal::unix::SignalKind as Kind;
    tokio::signal::unix::signal(match kind {
        SignalKind::Interrupt => Kind::interrupt(),
        SignalKind::Terminate => Kind::terminate(),
        SignalKind::Hangup => Kind::hangup(),
        SignalKind::Resize => Kind::window_change(),
        SignalKind::Continue => Kind::from_raw(libc::SIGCONT),
    })
}

#[cfg(windows)]
pub(crate) enum SignalStream {
    Interrupt(tokio::signal::windows::CtrlC),
    Terminate(tokio::signal::windows::CtrlBreak),
    Hangup(tokio::signal::windows::CtrlClose),
    Resize(Option<(u16, u16)>),
    Continue,
}

#[cfg(windows)]
pub(crate) fn signal(kind: SignalKind) -> io::Result<SignalStream> {
    use tokio::signal::windows;
    Ok(match kind {
        SignalKind::Interrupt => SignalStream::Interrupt(windows::ctrl_c()?),
        SignalKind::Terminate => SignalStream::Terminate(windows::ctrl_break()?),
        SignalKind::Hangup => SignalStream::Hangup(windows::ctrl_close()?),
        SignalKind::Resize => SignalStream::Resize(crossterm::terminal::size().ok()),
        SignalKind::Continue => SignalStream::Continue,
    })
}

#[cfg(windows)]
impl SignalStream {
    pub(crate) async fn recv(&mut self) -> Option<()> {
        match self {
            Self::Interrupt(stream) => stream.recv().await,
            Self::Terminate(stream) => stream.recv().await,
            Self::Hangup(stream) => stream.recv().await,
            Self::Continue => std::future::pending().await,
            Self::Resize(previous) => loop {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                let current = crossterm::terminal::size().ok();
                if current.is_some() && current != *previous {
                    *previous = current;
                    return Some(());
                }
            },
        }
    }
}
