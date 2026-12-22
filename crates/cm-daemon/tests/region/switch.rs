//! A proxy that can be out of order: a relay on 127.0.0.1 in front of a mock proxy.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cm_instance::testing::MockSocks;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::AbortHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// Every connection is closed at once.
    Down,
    /// Connections are taken, and say nothing until the line is up.
    Silent,
    Up,
}

pub struct Switch {
    address: SocketAddr,
    line: watch::Sender<Line>,
    met: Arc<AtomicUsize>,
    accepting: AbortHandle,
}

impl Switch {
    pub async fn before(socks: &MockSocks, line: Line) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let behind = socks.address();
        let (line, lines) = watch::channel(line);
        let met = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&met);
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let is_down = *lines.borrow() == Line::Down;
                if is_down {
                    drop(stream);
                } else {
                    tokio::spawn(relay(stream, behind, lines.clone()));
                }
                counted.fetch_add(1, Ordering::SeqCst);
            }
        })
        .abort_handle();
        Self {
            address,
            line,
            met,
            accepting,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn set(&self, line: Line) {
        self.line.send_replace(line);
    }

    /// Connections so far, whatever became of them.
    pub fn met(&self) -> usize {
        self.met.load(Ordering::SeqCst)
    }
}

impl Drop for Switch {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

async fn relay(mut stream: TcpStream, behind: SocketAddr, mut lines: watch::Receiver<Line>) {
    // Fails when the test is over.
    if lines.wait_for(|line| *line == Line::Up).await.is_err() {
        return;
    }
    if let Ok(mut proxy) = TcpStream::connect(behind).await {
        // Either side may leave whenever it likes.
        let _ = copy_bidirectional(&mut stream, &mut proxy).await;
    }
}
