//! The server's sockets: one loop, woken by its clients and, while something plays, by the
//! clock.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::server::{Block, ClientId, Server};

/// Read from one client before the others have their turn.
const READ_AT_ONCE: usize = 64 << 10;
/// About how long after an app drew a picture it is seen on this computer, between some 30 ms and
/// the 80 of a busy one: apps only have to hold their pictures back for what sound takes longer.
const PICTURE_DELAY: Duration = Duration::from_millis(50);
/// Without a file descriptor left for a new client, the socket stays readable.
const ACCEPT_PAUSE: Duration = Duration::from_millis(10);

/// Whether this computer wants to hear the apps now, and how late it does. Told by the thread
/// that talks to it, read by the one that plays.
#[derive(Debug, Default)]
pub(crate) struct Listener {
    is_listening: AtomicBool,
    /// 0 until it says.
    delay_ms: AtomicU32,
}

impl Listener {
    pub fn tell(&self, is_listening: bool, delay_ms: u32) {
        self.delay_ms.store(delay_ms, Ordering::Relaxed);
        self.is_listening.store(is_listening, Ordering::Relaxed);
    }

    /// How much later than the picture sound is heard.
    fn delay(&self) -> Option<Duration> {
        match self.delay_ms.load(Ordering::Relaxed) {
            0 => None,
            delay => Some(Duration::from_millis(delay.into()).saturating_sub(PICTURE_DELAY)),
        }
    }
}

/// Serves the apps until the socket itself fails, which it returns.
pub(crate) fn serve(
    socket: &UnixListener,
    heard: &Listener,
    is_ours: impl Fn(&UnixStream) -> bool,
    mut send: impl FnMut(Block),
) -> std::io::Error {
    if let Err(error) = socket.set_nonblocking(true) {
        return error;
    }
    let mut server = Server::new(Instant::now());
    let mut clients: Vec<(ClientId, UnixStream)> = Vec::new();
    let mut buffer = vec![0; READ_AT_ONCE];
    loop {
        let ready = match wait(socket, &clients, &server) {
            Ok(ready) => ready,
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return error.into(),
        };
        if let Some(delay) = heard.delay() {
            server.set_delay(delay);
        }
        let mut index = 0;
        clients.retain_mut(|(id, stream)| {
            let is_ready = ready[index];
            index += 1;
            let goes_on = !is_ready || read(&mut server, *id, stream, &mut buffer);
            if !goes_on {
                server.disconnect(*id);
            }
            goes_on
        });
        while server.due().is_some_and(|due| due <= Instant::now()) {
            if let Some(block) = server.play(Instant::now())
                && heard.is_listening.load(Ordering::Relaxed)
            {
                send(block);
            }
        }
        clients.retain_mut(|(id, stream)| {
            let goes_on = write(&mut server, *id, stream);
            if !goes_on {
                server.disconnect(*id);
            }
            goes_on
        });
        accept(socket, &mut server, &mut clients, &is_ours);
    }
}

/// Which clients have something, once one has or the next block is due.
fn wait(
    socket: &UnixListener,
    clients: &[(ClientId, UnixStream)],
    server: &Server,
) -> rustix::io::Result<Vec<bool>> {
    let mut fds = Vec::with_capacity(clients.len() + 1);
    for (id, stream) in clients {
        let mut events = PollFlags::IN;
        events.set(PollFlags::OUT, server.has_unread(*id));
        fds.push(PollFd::new(stream, events));
    }
    fds.push(PollFd::new(socket, PollFlags::IN));
    let timeout = server
        .due()
        .map(|due| due.saturating_duration_since(Instant::now()))
        .and_then(|left| Timespec::try_from(left).ok());
    poll(&mut fds, timeout.as_ref())?;
    fds.pop();
    Ok(fds
        .iter()
        .map(|fd| fd.revents().intersects(!PollFlags::OUT))
        .collect())
}

/// Takes in what a client sent; whether its connection goes on.
fn read(server: &mut Server, id: ClientId, stream: &mut UnixStream, buffer: &mut [u8]) -> bool {
    match stream.read(buffer) {
        Ok(0) => false,
        Ok(read) => {
            let times = (Instant::now(), SystemTime::now());
            match server.receive(id, &buffer[..read], times) {
                Ok(()) => true,
                Err(refused) => {
                    eprintln!("cm-desktop-display: closed an app's sound connection: {refused}");
                    false
                }
            }
        }
        Err(error) => is_passing(error.kind()),
    }
}

/// Sends a client as much as it takes now; whether its connection goes on.
fn write(server: &mut Server, id: ClientId, stream: &mut UnixStream) -> bool {
    let Some(unread) = server.unread(id) else {
        return false;
    };
    while !unread.is_empty() {
        match stream.write(unread) {
            Ok(0) => return false,
            Ok(written) => {
                unread.drain(..written);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return is_passing(error.kind()) && server.check_unread(id).is_ok(),
        }
    }
    true
}

fn accept(
    socket: &UnixListener,
    server: &mut Server,
    clients: &mut Vec<(ClientId, UnixStream)>,
    is_ours: impl Fn(&UnixStream) -> bool,
) {
    match socket.accept() {
        Ok((stream, _)) => {
            if is_ours(&stream)
                && stream.set_nonblocking(true).is_ok()
                && let Some(id) = server.connect()
            {
                clients.push((id, stream));
            }
        }
        Err(error) if is_passing(error.kind()) || error.kind() == ErrorKind::ConnectionAborted => {}
        Err(_) => std::thread::sleep(ACCEPT_PAUSE),
    }
}

fn is_passing(error: ErrorKind) -> bool {
    matches!(error, ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

#[cfg(test)]
#[path = "serve_tests.rs"]
mod tests;
