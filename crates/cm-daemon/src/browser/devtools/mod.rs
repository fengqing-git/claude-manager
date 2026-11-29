mod ending;
mod wire;

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub(crate) use ending::Ending;
use ending::Reason;
use wire::{Assembly, BUFFER_LIMIT, Event, command};

const CONNECTIONS: usize = 8;
/// Messages waiting per connection. The byte budget is what bounds memory: enabling Runtime
/// on a page replays up to 1,000 stored console messages per context in one burst, and a
/// small count here ended healthy connections.
const PACKETS: usize = 16 * 1024;
const WAIT: Duration = Duration::from_secs(10);
type Frames = Vec<Vec<u8>>;

pub(crate) struct Packet {
    pub(crate) message: Value,
    _budget: OwnedSemaphorePermit,
}

struct Client {
    ready: Option<oneshot::Sender<()>>,
    output: mpsc::Sender<Packet>,
    assembly: Assembly,
    ending: Arc<OnceLock<Ending>>,
}

#[derive(Default)]
struct State {
    clients: HashMap<String, Client>,
    buffered: usize,
}

pub(crate) struct Hub {
    outgoing: mpsc::Sender<Frames>,
    state: Mutex<State>,
    budget: Arc<Semaphore>,
    stop: CancellationToken,
}

pub(crate) struct Connection {
    generation: String,
    hub: Arc<Hub>,
    ending: Arc<OnceLock<Ending>>,
    pub(crate) output: mpsc::Receiver<Packet>,
}

impl Connection {
    pub(crate) async fn send(&self, message: &Value) -> io::Result<()> {
        let frames = wire::encode(&self.generation, message)?;
        tokio::select! {
            () = self.hub.stop.cancelled() => Err(channel_stopped()),
            outcome = tokio::time::timeout(WAIT, self.hub.outgoing.send(frames)) => {
                outcome.map_err(io::Error::other)?.map_err(|_| channel_stopped())
            }
        }
    }

    /// Why `output` ended; `None` while the browser may still deliver messages.
    pub(crate) fn ending(&self) -> Option<Ending> {
        self.ending.get().cloned()
    }
}

fn channel_stopped() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "the account browser's DevTools channel stopped",
    )
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.hub.remove(&self.generation);
        let _ = self
            .hub
            .outgoing
            .try_send(vec![command("devtools_detach", &self.generation)]);
    }
}

impl Hub {
    pub(crate) fn new(stop: CancellationToken) -> (Arc<Self>, mpsc::Receiver<Frames>) {
        let (outgoing, queue) = mpsc::channel(CONNECTIONS * 2);
        (
            Arc::new(Self {
                outgoing,
                state: Mutex::default(),
                budget: Arc::new(Semaphore::new(BUFFER_LIMIT)),
                stop,
            }),
            queue,
        )
    }

    pub(crate) async fn connect(self: &Arc<Self>) -> io::Result<Connection> {
        if self.stop.is_cancelled() {
            return Err(channel_stopped());
        }
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let generation = random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let (ready, waiting) = oneshot::channel();
        let (output, receiver) = mpsc::channel(PACKETS);
        let ending = Arc::new(OnceLock::new());
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.clients.len() >= CONNECTIONS {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "too many DevTools connections",
                ));
            }
            state.clients.insert(
                generation.clone(),
                Client {
                    ready: Some(ready),
                    output,
                    assembly: Assembly::default(),
                    ending: Arc::clone(&ending),
                },
            );
        }
        let connection = Connection {
            generation,
            hub: Arc::clone(self),
            ending,
            output: receiver,
        };
        let opening = async {
            self.outgoing
                .send(vec![command("devtools_attach", &connection.generation)])
                .await
                .map_err(|_| channel_stopped())?;
            waiting.await.map_err(|_| {
                let reason = connection.ending().map_or_else(
                    || "the account browser refused a DevTools connection".to_owned(),
                    |ending| format!("the account browser refused a DevTools connection: {ending}"),
                );
                io::Error::new(io::ErrorKind::ConnectionRefused, reason)
            })
        };
        tokio::select! {
            () = self.stop.cancelled() => Err(channel_stopped()),
            outcome = tokio::time::timeout(WAIT, opening) => {
                outcome.map_err(io::Error::other)??;
                Ok(connection)
            }
        }
    }

    pub(crate) fn handle(&self, frame: &Value) -> io::Result<()> {
        let event = wire::decode(frame)?;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            Event::Attached(generation) => {
                if let Some(client) = state.clients.get_mut(generation)
                    && let Some(ready) = client.ready.take()
                {
                    let _ = ready.send(());
                }
            }
            Event::Ended { generation, reason } => {
                end(
                    &mut state,
                    generation,
                    Ending::Detached(Reason::parse(reason)),
                );
            }
            Event::Data {
                generation,
                index,
                last,
                bytes,
            } => {
                let buffered = state.buffered;
                let Some(client) = state.clients.get_mut(generation) else {
                    return Ok(());
                };
                let refused = if client.ready.is_some() {
                    Some(Ending::Invalid)
                } else if bytes.len() > BUFFER_LIMIT.saturating_sub(buffered) {
                    Some(self.overflow(client))
                } else {
                    None
                };
                if let Some(ending) = refused {
                    self.drop_client(&mut state, generation, ending);
                    return Ok(());
                }
                let previous = client.assembly.bytes.len();
                let outcome = client.assembly.push(index, last, &bytes);
                match outcome {
                    Ok(None) => state.buffered += bytes.len(),
                    Ok(Some(message)) => {
                        let size = previous + bytes.len();
                        let permit = Arc::clone(&self.budget)
                            .try_acquire_many_owned(u32::try_from(size).map_err(io::Error::other)?);
                        let delivered = permit.is_ok_and(|budget| {
                            client
                                .output
                                .try_send(Packet {
                                    message,
                                    _budget: budget,
                                })
                                .is_ok()
                        });
                        let overflow = (!delivered).then(|| self.overflow(client));
                        state.buffered = state.buffered.saturating_sub(previous);
                        if let Some(ending) = overflow {
                            self.drop_client(&mut state, generation, ending);
                        }
                    }
                    Err(_) => self.drop_client(&mut state, generation, Ending::Invalid),
                }
            }
        }
        Ok(())
    }

    /// How far behind a client is, measured when the browser could not hand it a message.
    fn overflow(&self, client: &Client) -> Ending {
        Ending::Overflow {
            packets: PACKETS.saturating_sub(client.output.capacity()),
            bytes: BUFFER_LIMIT.saturating_sub(self.budget.available_permits()),
        }
    }

    fn drop_client(&self, state: &mut State, generation: &str, ending: Ending) {
        end(state, generation, ending);
        let _ = self
            .outgoing
            .try_send(vec![command("devtools_detach", generation)]);
    }

    pub(crate) fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for client in state.clients.values() {
            let _ = client.ending.set(Ending::Closed);
        }
        state.clients.clear();
        state.buffered = 0;
    }

    fn remove(&self, generation: &str) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = state.clients.remove(generation) {
            state.buffered = state.buffered.saturating_sub(client.assembly.bytes.len());
        }
    }
}

/// Removes a client the browser stopped serving; its receiver reads the rest, then ends.
fn end(state: &mut State, generation: &str, ending: Ending) {
    if let Some(client) = state.clients.remove(generation) {
        let _ = client.ending.set(ending);
        state.buffered = state.buffered.saturating_sub(client.assembly.bytes.len());
    }
}

pub(super) async fn write_frames<W: AsyncWrite + Unpin>(
    hub: Arc<Hub>,
    mut queue: mpsc::Receiver<Frames>,
    writer: Arc<tokio::sync::Mutex<W>>,
) -> io::Result<()> {
    loop {
        let frames = tokio::select! {
            () = hub.stop.cancelled() => break,
            frames = queue.recv() => match frames { Some(frames) => frames, None => break },
        };
        let writing = async {
            let mut writer = writer.lock().await;
            for frame in frames {
                super::control::write(&mut *writer, &frame).await?;
            }
            Ok::<_, io::Error>(())
        };
        if !matches!(tokio::time::timeout(WAIT, writing).await, Ok(Ok(()))) {
            hub.close();
            hub.stop.cancel();
            return Err(io::ErrorKind::BrokenPipe.into());
        }
    }
    hub.close();
    Ok(())
}

#[cfg(test)]
mod tests;

pub(super) async fn read_frames(
    mut reader: impl AsyncRead + Unpin,
    hub: Option<Arc<Hub>>,
) -> io::Result<()> {
    loop {
        let frame = super::control::read(&mut reader).await?;
        hub.as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?
            .handle(&frame)?;
    }
}
