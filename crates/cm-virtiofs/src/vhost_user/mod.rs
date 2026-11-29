//! The vhost-user backend protocol, for one virtio-fs device per connection.

mod device;
mod in_flight;
mod message;
mod queue;
mod runner;
mod socket;
#[cfg(test)]
mod tests;
mod worker_pool;

use std::io;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use self::device::{Device, Response};
use self::socket::{read_message, send_reply};
use crate::transport::Handler;

/// The largest queue size virtio allows.
const MAX_QUEUE_SIZE: u16 = 1 << 15;

const LOGGED_UNSUPPORTED_MESSAGES: u32 = 8;

const ACK_SUCCESS: u64 = 0;
const ACK_FAILURE: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceConfig {
    /// The largest ring the frontend may set up. A power of two, at least QEMU's `queue-size`.
    pub queue_size: u16,
    /// How many request-queue chains run at once.
    pub workers: usize,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            queue_size: 1024,
            workers: 16,
        }
    }
}

/// Serves one vhost-user connection until the frontend disconnects, then returns `Ok(())`.
/// Blocking. All workers have finished and all guest memory is unmapped when it returns.
///
/// A frontend that breaks the protocol ends the connection with an error.
pub fn serve(
    socket: UnixStream,
    handler: Arc<dyn Handler>,
    config: DeviceConfig,
) -> io::Result<()> {
    if !config.queue_size.is_power_of_two()
        || config.queue_size > MAX_QUEUE_SIZE
        || config.workers == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid virtio-fs device configuration",
        ));
    }
    socket.set_nonblocking(false)?;
    let mut device = Device::new(handler, &config)?;
    let result = run_connection(&socket, &mut device);
    device.shut_down();
    if let Err(error) = &result {
        tracing::warn!(%error, "vhost-user connection failed");
    }
    result
}

fn run_connection(socket: &UnixStream, device: &mut Device) -> io::Result<()> {
    let mut unsupported_messages: u32 = 0;
    while let Some(message) = read_message(socket)? {
        let header = message.header;
        let request = header.request;
        tracing::trace!(request, "vhost-user message");
        let acknowledge = |value: u64| -> io::Result<()> {
            if header.is_reply_needed() {
                send_reply(socket, request, &value.to_ne_bytes())
            } else {
                Ok(())
            }
        };
        match device.handle(message) {
            Ok(Response::Done) => acknowledge(ACK_SUCCESS)?,
            Ok(Response::Payload(payload)) => send_reply(socket, request, &payload)?,
            Ok(Response::Unsupported) => {
                // Nothing bounds how many a frontend sends, and this goes to a file.
                unsupported_messages = unsupported_messages.saturating_add(1);
                if unsupported_messages <= LOGGED_UNSUPPORTED_MESSAGES {
                    tracing::warn!(request, "unsupported vhost-user message");
                }
                acknowledge(ACK_FAILURE)?;
            }
            Err(error) => {
                // The frontend hears why if it is waiting; the connection ends either way.
                if let Err(send_error) = acknowledge(ACK_FAILURE) {
                    tracing::debug!(error = %send_error, "cannot report a failure");
                }
                return Err(error.into());
            }
        }
    }
    Ok(())
}
