use std::collections::HashMap;
use std::net::SocketAddrV4;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{Mutex as AsyncMutex, OnceCell};
use tokio_util::sync::CancellationToken;

use super::MAX_CONNECTIONS;
use super::wire::{ErrorCode, Operation, Payload};
use cm_netstack::NativeNetwork;

use super::super::local_services::{Access, BoxStream, Endpoint, Source};

pub(super) struct Registry {
    slots: Mutex<HashMap<u32, Arc<Slot>>>,
}

pub(super) struct Slot {
    id: u32,
    connection: OnceCell<Connection>,
    cancelled: CancellationToken,
}

struct Connection {
    reader: AsyncMutex<ReadHalf<BoxStream>>,
    writer: AsyncMutex<WriteHalf<BoxStream>>,
}

pub(super) enum Destination {
    Proxy(SocketAddrV4),
    Local { endpoint: Endpoint, revision: u32 },
}

pub(super) enum Prepared {
    Resolve(String),
    LocalCheck {
        destination: Endpoint,
        source: Source,
    },
    Connect {
        id: u32,
        slot: Arc<Slot>,
        destination: Destination,
    },
    Read {
        slot: Arc<Slot>,
        limit: usize,
    },
    Write {
        slot: Arc<Slot>,
        data: Vec<u8>,
    },
    Close(Arc<Slot>),
}

impl Prepared {
    pub(super) fn connection_id(&self) -> Option<u32> {
        match self {
            Self::Resolve(_) | Self::LocalCheck { .. } => None,
            Self::Connect { id, .. } => Some(*id),
            Self::Read { slot, .. } | Self::Write { slot, .. } | Self::Close(slot) => Some(slot.id),
        }
    }
}

impl Registry {
    pub(super) fn new() -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn prepare(&self, operation: Operation) -> Result<Prepared, ErrorCode> {
        let mut slots = self.slots.lock().map_err(|_| ErrorCode::Closed)?;
        Ok(match operation {
            Operation::Resolve(host) => {
                Prepared::Resolve(super::wire::normalize_host(&host).ok_or(ErrorCode::Invalid)?)
            }
            Operation::LocalCheck {
                destination,
                source,
            } => Prepared::LocalCheck {
                destination,
                source,
            },
            Operation::Connect {
                connection,
                ip,
                port,
            } => {
                let destination = SocketAddrV4::new(ip, port);
                if slots.len() >= MAX_CONNECTIONS {
                    return Err(ErrorCode::Unavailable);
                }
                if slots.contains_key(&connection) {
                    return Err(ErrorCode::Invalid);
                }
                let slot = Arc::new(Slot {
                    id: connection,
                    connection: OnceCell::new(),
                    cancelled: CancellationToken::new(),
                });
                slots.insert(connection, Arc::clone(&slot));
                Prepared::Connect {
                    id: connection,
                    slot,
                    destination: Destination::Proxy(destination),
                }
            }
            Operation::LocalConnect {
                connection,
                destination,
                revision,
            } => {
                if slots.len() >= MAX_CONNECTIONS {
                    return Err(ErrorCode::Unavailable);
                }
                if slots.contains_key(&connection) {
                    return Err(ErrorCode::Invalid);
                }
                let slot = Arc::new(Slot {
                    id: connection,
                    connection: OnceCell::new(),
                    cancelled: CancellationToken::new(),
                });
                slots.insert(connection, Arc::clone(&slot));
                Prepared::Connect {
                    id: connection,
                    slot,
                    destination: Destination::Local {
                        endpoint: destination,
                        revision,
                    },
                }
            }
            Operation::Read { connection, limit } => Prepared::Read {
                slot: Arc::clone(slots.get(&connection).ok_or(ErrorCode::Closed)?),
                limit,
            },
            Operation::Write { connection, data } => Prepared::Write {
                slot: Arc::clone(slots.get(&connection).ok_or(ErrorCode::Closed)?),
                data,
            },
            Operation::Close(connection) => {
                let slot = slots.remove(&connection).ok_or(ErrorCode::Closed)?;
                slot.cancelled.cancel();
                Prepared::Close(slot)
            }
        })
    }

    pub(super) async fn execute(
        &self,
        operation: Prepared,
        backend: &NativeNetwork,
        local: Option<&Access>,
    ) -> Result<Payload, ErrorCode> {
        match operation {
            Prepared::LocalCheck {
                destination,
                source,
            } => {
                local
                    .ok_or(ErrorCode::Rejected)?
                    .check(destination, source)
                    .map_err(io_error)?;
                Ok(Payload::Empty)
            }
            Prepared::Resolve(host) => {
                let addresses = backend.resolve_ipv4(&host).await.map_err(network_error)?;
                if addresses.is_empty() || addresses.len() > 16 {
                    return Err(ErrorCode::Rejected);
                }
                Ok(Payload::Addresses(addresses))
            }
            Prepared::Connect {
                id,
                slot,
                destination,
            } => {
                let result = tokio::select! {
                    biased;
                    () = slot.cancelled.cancelled() => Err(ErrorCode::Closed),
                    result = async {
                        let stream: BoxStream = match destination {
                            Destination::Proxy(destination) => Box::new(backend.connect(destination).await.map_err(network_error)?),
                            Destination::Local { endpoint, revision } => Box::new(local.ok_or(ErrorCode::Rejected)?.open_revision(endpoint, revision).await.map_err(io_error)?),
                        };
                        Ok(stream)
                    } => result,
                };
                match result {
                    Ok(stream) if !slot.cancelled.is_cancelled() => {
                        let (reader, writer) = tokio::io::split(stream);
                        slot.connection
                            .set(Connection {
                                reader: AsyncMutex::new(reader),
                                writer: AsyncMutex::new(writer),
                            })
                            .map_err(|_| ErrorCode::Closed)?;
                        Ok(Payload::Empty)
                    }
                    result => {
                        if let Ok(mut slots) = self.slots.lock() {
                            slots.remove(&id);
                        }
                        slot.cancelled.cancel();
                        Err(result.err().unwrap_or(ErrorCode::Closed))
                    }
                }
            }
            Prepared::Read { slot, limit } => {
                tokio::select! {
                    biased;
                    () = slot.cancelled.cancelled() => Err(ErrorCode::Closed),
                    result = async {
                        let connection = slot.connection.get().ok_or(ErrorCode::Unavailable)?;
                        let mut reader = connection.reader.lock().await;
                        let mut data = vec![0; limit];
                        let count = reader.read(&mut data).await.map_err(io_error)?;
                        data.truncate(count);
                        Ok(Payload::Data(data))
                    } => result,
                }
            }
            Prepared::Write { slot, data } => {
                tokio::select! {
                    biased;
                    () = slot.cancelled.cancelled() => Err(ErrorCode::Closed),
                    result = async {
                        let connection = slot.connection.get().ok_or(ErrorCode::Unavailable)?;
                        let mut writer = connection.writer.lock().await;
                        let count = writer.write(&data).await.map_err(io_error)?;
                        Ok(Payload::Count(count))
                    } => result,
                }
            }
            Prepared::Close(slot) => {
                slot.cancelled.cancel();
                Ok(Payload::Empty)
            }
        }
    }

    pub(super) fn close_all(&self) {
        let mut slots = match self.slots.lock() {
            Ok(slots) => slots,
            Err(poisoned) => poisoned.into_inner(),
        };
        for (_, slot) in slots.drain() {
            slot.cancelled.cancel();
        }
    }

    pub(super) fn cancel_connection(&self, id: u32) {
        if let Ok(mut slots) = self.slots.lock()
            && let Some(slot) = slots.remove(&id)
        {
            slot.cancelled.cancel();
        }
    }
}

fn io_error(error: std::io::Error) -> ErrorCode {
    tracing::debug!(kind = ?error.kind(), "native browser stream failed");
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => ErrorCode::Rejected,
        std::io::ErrorKind::WouldBlock => ErrorCode::Unavailable,
        std::io::ErrorKind::TimedOut => ErrorCode::Timeout,
        std::io::ErrorKind::ConnectionAborted
        | std::io::ErrorKind::ConnectionRefused
        | std::io::ErrorKind::ConnectionReset
        | std::io::ErrorKind::BrokenPipe
        | std::io::ErrorKind::NotConnected
        | std::io::ErrorKind::UnexpectedEof => ErrorCode::Closed,
        _ => ErrorCode::Unavailable,
    }
}

fn network_error(error: cm_netstack::NativeError) -> ErrorCode {
    use cm_netstack::{ConnectError, NativeError, Rep};
    tracing::debug!(?error, "native browser network operation failed");
    match error {
        NativeError::Closed | NativeError::Reset => ErrorCode::Closed,
        NativeError::Rejected => ErrorCode::Rejected,
        NativeError::LanOff => ErrorCode::LanOff,
        NativeError::Lan(error) => match error.kind() {
            std::io::ErrorKind::ConnectionRefused => ErrorCode::Refused,
            std::io::ErrorKind::TimedOut => ErrorCode::Timeout,
            // A firewall on this computer.
            std::io::ErrorKind::PermissionDenied => ErrorCode::Rejected,
            _ => ErrorCode::Unreachable,
        },
        NativeError::InvalidHost => ErrorCode::Invalid,
        NativeError::Proxy(ConnectError::Timeout(_)) => ErrorCode::Timeout,
        NativeError::Proxy(ConnectError::Reply(Rep::NotAllowed)) => ErrorCode::Rejected,
        _ => ErrorCode::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use cm_netstack::NativeError;

    use super::*;

    #[test]
    fn lan_failures_keep_their_cause_for_the_core() {
        let lan = |kind: io::ErrorKind| network_error(NativeError::Lan(kind.into()));
        assert_eq!(network_error(NativeError::LanOff), ErrorCode::LanOff);
        assert_eq!(lan(io::ErrorKind::ConnectionRefused), ErrorCode::Refused);
        assert_eq!(lan(io::ErrorKind::TimedOut), ErrorCode::Timeout);
        assert_eq!(lan(io::ErrorKind::PermissionDenied), ErrorCode::Rejected);
        for kind in [
            io::ErrorKind::HostUnreachable,
            io::ErrorKind::NetworkUnreachable,
            io::ErrorKind::Other,
        ] {
            assert_eq!(lan(kind), ErrorCode::Unreachable, "{kind:?}");
        }
        assert_eq!(network_error(NativeError::Rejected), ErrorCode::Rejected);
    }
}
