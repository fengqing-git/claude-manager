//! The virtio-fs device behind the vhost-user control messages.

use std::io;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use super::DeviceConfig;
use super::message::{
    GET_FEATURES, GET_PROTOCOL_FEATURES, GET_QUEUE_NUM, GET_VRING_BASE, ProtocolError, RESET_OWNER,
    SET_FEATURES, SET_MEM_TABLE, SET_OWNER, SET_PROTOCOL_FEATURES, SET_VRING_ADDR, SET_VRING_BASE,
    SET_VRING_CALL, SET_VRING_ENABLE, SET_VRING_ERR, SET_VRING_KICK, SET_VRING_NUM, VringAddress,
    VringFile, VringState, expect_empty, parse_memory_table, parse_u64,
};
use super::queue::{RunEnvironment, VirtQueue};
use super::runner::{Dispatch, RunnerError, set_nonblocking};
use super::socket::Message;
use super::worker_pool::WorkerPool;
use crate::transport::Handler;
use crate::virtio::guest_memory::GuestMemory;
use crate::virtio::ring::RingAddresses;

const VIRTIO_RING_F_INDIRECT_DESC: u64 = 1 << 28;
const VHOST_USER_F_PROTOCOL_FEATURES: u64 = 1 << 30;
const VIRTIO_F_VERSION_1: u64 = 1 << 32;
const OFFERED_FEATURES: u64 =
    VIRTIO_F_VERSION_1 | VIRTIO_RING_F_INDIRECT_DESC | VHOST_USER_F_PROTOCOL_FEATURES;

const VHOST_USER_PROTOCOL_F_MQ: u64 = 1 << 0;
const VHOST_USER_PROTOCOL_F_REPLY_ACK: u64 = 1 << 3;
const OFFERED_PROTOCOL_FEATURES: u64 = VHOST_USER_PROTOCOL_F_MQ | VHOST_USER_PROTOCOL_F_REPLY_ACK;

/// Queue 0 is hiprio (FORGET, INTERRUPT); queue 1 is the one request queue.
const HIPRIO_QUEUE: usize = 0;
const REQUEST_QUEUE: usize = 1;
const QUEUE_COUNT: usize = 2;

/// What to send back for a message.
pub(super) enum Response {
    /// Nothing, unless the frontend asked for an acknowledgement.
    Done,
    /// A payload the message always gets; it also serves as the acknowledgement.
    Payload(Vec<u8>),
    /// A message this device does not know.
    Unsupported,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum DeviceError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("cannot run a queue")]
    Runner(#[from] RunnerError),
    #[error("cannot configure a descriptor")]
    Descriptor(#[from] nix::Error),
}

impl From<DeviceError> for io::Error {
    fn from(error: DeviceError) -> Self {
        match error {
            DeviceError::Protocol(error) => error.into(),
            error => io::Error::other(error),
        }
    }
}

pub(super) struct Device {
    handler: Arc<dyn Handler>,
    pool: WorkerPool,
    queues: [VirtQueue; QUEUE_COUNT],
    memory: Option<Arc<GuestMemory>>,
    acked_features: u64,
}

impl Device {
    pub(super) fn new(handler: Arc<dyn Handler>, config: &DeviceConfig) -> io::Result<Self> {
        let pool = WorkerPool::new(config.workers)?;
        let queues = [HIPRIO_QUEUE, REQUEST_QUEUE].map(|index| {
            let dispatch = match index {
                HIPRIO_QUEUE => Dispatch::Inline,
                _ => Dispatch::Pool {
                    sender: pool.sender(),
                    limit: config.workers,
                },
            };
            VirtQueue::new(index, config.queue_size, dispatch)
        });
        Ok(Self {
            handler,
            pool,
            queues,
            memory: None,
            acked_features: 0,
        })
    }

    pub(super) fn handle(&mut self, message: Message) -> Result<Response, DeviceError> {
        let Message {
            header,
            payload,
            mut fds,
        } = message;
        let request = header.request;
        let expect_no_fds = |fds: &[OwnedFd]| -> Result<(), ProtocolError> {
            if fds.is_empty() {
                Ok(())
            } else {
                Err(ProtocolError::InvalidDescriptorCount {
                    request,
                    actual: fds.len(),
                })
            }
        };
        match request {
            SET_MEM_TABLE => return self.set_memory_table(&payload, fds),
            SET_VRING_KICK | SET_VRING_CALL | SET_VRING_ERR => {
                let file = VringFile::parse(request, &payload)?;
                let fd = take_vring_fd(request, file, &mut fds)?;
                return self.set_vring_file(request, file.index, fd);
            }
            // Unknown messages may legitimately carry descriptors; they simply get closed.
            GET_FEATURES
            | SET_FEATURES
            | GET_PROTOCOL_FEATURES
            | SET_PROTOCOL_FEATURES
            | SET_OWNER
            | RESET_OWNER
            | GET_QUEUE_NUM
            | SET_VRING_NUM
            | SET_VRING_ADDR
            | SET_VRING_BASE
            | GET_VRING_BASE
            | SET_VRING_ENABLE => expect_no_fds(&fds)?,
            _ => {}
        }
        match request {
            GET_FEATURES => {
                expect_empty(request, &payload)?;
                Ok(u64_reply(OFFERED_FEATURES))
            }
            SET_FEATURES => self.set_features(parse_u64(request, &payload)?),
            GET_PROTOCOL_FEATURES => {
                expect_empty(request, &payload)?;
                Ok(u64_reply(OFFERED_PROTOCOL_FEATURES))
            }
            SET_PROTOCOL_FEATURES => {
                let requested = parse_u64(request, &payload)?;
                if requested & !OFFERED_PROTOCOL_FEATURES != 0 {
                    return Err(ProtocolError::UnofferedFeatures { requested }.into());
                }
                tracing::debug!(
                    features = %format_args!("{requested:#x}"),
                    "vhost-user protocol features acknowledged"
                );
                Ok(Response::Done)
            }
            SET_OWNER => {
                expect_empty(request, &payload)?;
                Ok(Response::Done)
            }
            RESET_OWNER => {
                expect_empty(request, &payload)?;
                for queue in &mut self.queues {
                    queue.pause();
                    queue.set_enabled(false);
                }
                Ok(Response::Done)
            }
            GET_QUEUE_NUM => {
                expect_empty(request, &payload)?;
                Ok(u64_reply(QUEUE_COUNT as u64))
            }
            SET_VRING_NUM => {
                let state = VringState::parse(request, &payload)?;
                self.reconfigure(state.index, |queue| queue.set_size(state.num))
            }
            SET_VRING_BASE => {
                let state = VringState::parse(request, &payload)?;
                let next_avail =
                    u16::try_from(state.num).map_err(|_| ProtocolError::InvalidVringValue {
                        value: u64::from(state.num),
                    })?;
                self.reconfigure(state.index, |queue| queue.set_next_avail(next_avail))
            }
            GET_VRING_BASE => {
                let state = VringState::parse(request, &payload)?;
                let next_avail = self.queue_mut(state.index)?.stop_ring();
                let reply = VringState {
                    index: state.index,
                    num: u32::from(next_avail),
                };
                Ok(Response::Payload(reply.encode()))
            }
            SET_VRING_ADDR => self.set_vring_addresses(VringAddress::parse(request, &payload)?),
            SET_VRING_ENABLE => {
                let state = VringState::parse(request, &payload)?;
                let is_enabled = match state.num {
                    0 => false,
                    1 => true,
                    value => {
                        return Err(ProtocolError::InvalidVringValue {
                            value: u64::from(value),
                        }
                        .into());
                    }
                };
                self.reconfigure(state.index, |queue| queue.set_enabled(is_enabled))
            }
            _ => Ok(Response::Unsupported),
        }
    }

    fn set_features(&mut self, requested: u64) -> Result<Response, DeviceError> {
        if requested & !OFFERED_FEATURES != 0 {
            return Err(ProtocolError::UnofferedFeatures { requested }.into());
        }
        tracing::debug!(
            features = %format_args!("{requested:#x}"),
            "virtio features acknowledged"
        );
        for queue in &mut self.queues {
            queue.pause();
            // The spec: without this feature there is no enable message, so rings start enabled.
            if requested & VHOST_USER_F_PROTOCOL_FEATURES == 0 {
                queue.set_enabled(true);
            }
        }
        self.acked_features = requested;
        self.resume_queues()?;
        Ok(Response::Done)
    }

    fn set_memory_table(
        &mut self,
        payload: &[u8],
        fds: Vec<OwnedFd>,
    ) -> Result<Response, DeviceError> {
        let layouts = parse_memory_table(SET_MEM_TABLE, payload)?;
        let memory = GuestMemory::map(&layouts, fds).map_err(ProtocolError::from)?;
        // QEMU can replace the table while rings run. Pausing waits for every chain that uses
        // the old mappings, so dropping the old table below really unmaps them.
        for queue in &mut self.queues {
            queue.pause();
        }
        let memory = Arc::new(memory);
        GuestMemory::keep_charged_once(&memory);
        self.memory = Some(memory);
        self.resume_queues()?;
        Ok(Response::Done)
    }

    fn set_vring_addresses(&mut self, address: VringAddress) -> Result<Response, DeviceError> {
        // The only flag is for dirty logging, which needs a feature that is never offered.
        if address.flags != 0 {
            return Err(ProtocolError::UnsupportedVringFlags {
                flags: address.flags,
            }
            .into());
        }
        let addresses = RingAddresses {
            descriptor_table: address.descriptor_table,
            avail: address.avail,
            used: address.used,
        };
        self.reconfigure(address.index, |queue| queue.set_addresses(addresses))
    }

    fn set_vring_file(
        &mut self,
        request: u32,
        index: u32,
        fd: Option<OwnedFd>,
    ) -> Result<Response, DeviceError> {
        match request {
            SET_VRING_KICK => {
                let kick = fd.ok_or(ProtocolError::PollingNotSupported)?;
                set_nonblocking(&kick)?;
                self.reconfigure(index, |queue| queue.set_kick(kick))
            }
            SET_VRING_CALL => {
                if let Some(call) = &fd {
                    set_nonblocking(call)?;
                }
                self.queue_mut(index)?.set_call(fd);
                Ok(Response::Done)
            }
            // QEMU passes the read end of its pipe here on macOS (see vhost_virtqueue_init), so
            // there is nothing this side could signal with. Device errors go to the log.
            _ => {
                self.queue_mut(index)?;
                Ok(Response::Done)
            }
        }
    }

    fn queue_mut(&mut self, index: u32) -> Result<&mut VirtQueue, ProtocolError> {
        self.queues
            .get_mut(index as usize)
            .ok_or(ProtocolError::InvalidVringIndex {
                index: u64::from(index),
            })
    }

    /// Changes a queue's configuration with its thread out of the way.
    fn reconfigure(
        &mut self,
        index: u32,
        apply: impl FnOnce(&mut VirtQueue),
    ) -> Result<Response, DeviceError> {
        let allow_indirect = self.allow_indirect();
        let queue =
            self.queues
                .get_mut(index as usize)
                .ok_or(ProtocolError::InvalidVringIndex {
                    index: u64::from(index),
                })?;
        queue.pause();
        apply(queue);
        queue.resume(&RunEnvironment {
            memory: self.memory.as_ref(),
            handler: &self.handler,
            allow_indirect,
        })?;
        Ok(Response::Done)
    }

    fn resume_queues(&mut self) -> Result<(), RunnerError> {
        let allow_indirect = self.allow_indirect();
        for queue in &mut self.queues {
            queue.resume(&RunEnvironment {
                memory: self.memory.as_ref(),
                handler: &self.handler,
                allow_indirect,
            })?;
        }
        Ok(())
    }

    fn allow_indirect(&self) -> bool {
        self.acked_features & VIRTIO_RING_F_INDIRECT_DESC != 0
    }

    /// Stops everything and waits. After this, no thread is left and guest memory is unmapped.
    pub(super) fn shut_down(mut self) {
        for queue in &mut self.queues {
            queue.shut_down();
        }
        self.memory = None;
        self.pool.join();
    }

    #[cfg(test)]
    pub(super) fn memory(&self) -> Option<&Arc<GuestMemory>> {
        self.memory.as_ref()
    }
}

fn u64_reply(value: u64) -> Response {
    Response::Payload(value.to_ne_bytes().to_vec())
}

/// A vring file message must carry a descriptor exactly when its value says it does.
fn take_vring_fd(
    request: u32,
    file: VringFile,
    fds: &mut Vec<OwnedFd>,
) -> Result<Option<OwnedFd>, ProtocolError> {
    let expected = usize::from(file.has_fd);
    if fds.len() != expected {
        return Err(ProtocolError::InvalidDescriptorCount {
            request,
            actual: fds.len(),
        });
    }
    Ok(fds.pop())
}
