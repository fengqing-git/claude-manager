//! The state of one virtqueue on the control thread.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use super::runner::{CallNotifier, Dispatch, RunParameters, Runner, RunnerError};
use crate::transport::Handler;
use crate::virtio::guest_memory::GuestMemory;
use crate::virtio::ring::{RingAddresses, RingParts};

/// What a queue needs from the device in order to run.
pub(super) struct RunEnvironment<'a> {
    pub(super) memory: Option<&'a Arc<GuestMemory>>,
    pub(super) handler: &'a Arc<dyn Handler>,
    pub(super) allow_indirect: bool,
}

pub(super) struct VirtQueue {
    index: usize,
    max_size: u16,
    dispatch: Option<Dispatch>,
    size: Option<u16>,
    addresses: Option<RingAddresses>,
    next_avail: u16,
    kick: Option<Arc<OwnedFd>>,
    call: Arc<CallNotifier>,
    is_started: bool,
    is_enabled: bool,
    has_fault: bool,
    runner: Option<Runner>,
}

impl VirtQueue {
    pub(super) fn new(index: usize, max_size: u16, dispatch: Dispatch) -> Self {
        Self {
            index,
            max_size,
            dispatch: Some(dispatch),
            size: None,
            addresses: None,
            next_avail: 0,
            kick: None,
            call: Arc::new(CallNotifier::default()),
            is_started: false,
            is_enabled: false,
            has_fault: false,
            runner: None,
        }
    }

    /// The driver picks this value, so a bad one breaks the queue, not the connection.
    pub(super) fn set_size(&mut self, size: u32) {
        let valid = u16::try_from(size)
            .ok()
            .filter(|size| size.is_power_of_two() && *size <= self.max_size);
        if valid.is_none() {
            tracing::warn!(queue = self.index, size, "ignoring an invalid queue size");
        }
        self.size = valid;
        self.has_fault = false;
    }

    pub(super) fn set_addresses(&mut self, addresses: RingAddresses) {
        self.addresses = Some(addresses);
        self.has_fault = false;
    }

    pub(super) fn set_next_avail(&mut self, next_avail: u16) {
        self.next_avail = next_avail;
        self.has_fault = false;
    }

    /// A kick descriptor starts the ring, as the spec says.
    pub(super) fn set_kick(&mut self, kick: OwnedFd) {
        self.kick = Some(Arc::new(kick));
        self.is_started = true;
        self.has_fault = false;
    }

    pub(super) fn set_enabled(&mut self, is_enabled: bool) {
        self.is_enabled = is_enabled;
    }

    /// Takes effect immediately, without stopping the queue. When this returns, no notification
    /// goes to the old descriptor.
    pub(super) fn set_call(&self, call: Option<OwnedFd>) {
        self.call.replace(call);
    }

    /// Stops the thread and waits for every chain taken so far to finish.
    pub(super) fn pause(&mut self) {
        if let Some(runner) = self.runner.take() {
            let outcome = runner.stop();
            self.next_avail = outcome.next_avail;
            self.has_fault |= outcome.has_fault;
            tracing::debug!(
                queue = self.index,
                next_avail = self.next_avail,
                "queue paused"
            );
        }
    }

    /// GET_VRING_BASE: stops the ring until the next kick descriptor arrives.
    pub(super) fn stop_ring(&mut self) -> u16 {
        self.pause();
        self.is_started = false;
        self.has_fault = false;
        self.kick = None;
        self.next_avail
    }

    /// Starts the thread if the queue is now fully set up and allowed to run.
    pub(super) fn resume(&mut self, environment: &RunEnvironment<'_>) -> Result<(), RunnerError> {
        if self.runner.is_some() || !self.is_started || !self.is_enabled || self.has_fault {
            return Ok(());
        }
        let (Some(memory), Some(size), Some(addresses), Some(kick), Some(dispatch)) = (
            environment.memory,
            self.size,
            self.addresses,
            self.kick.as_ref(),
            self.dispatch.as_ref(),
        ) else {
            return Ok(());
        };
        let parts = match RingParts::resolve(memory, size, addresses) {
            Ok(parts) => parts,
            Err(error) => {
                // These addresses come from the driver. Only this queue suffers.
                tracing::error!(queue = self.index, %error, "cannot start the queue");
                self.has_fault = true;
                return Ok(());
            }
        };
        let parameters = RunParameters {
            queue_index: self.index,
            memory: Arc::clone(memory),
            parts,
            next_avail: self.next_avail,
            kick: Arc::clone(kick),
            call: Arc::clone(&self.call),
            handler: Arc::clone(environment.handler),
            dispatch: dispatch.clone(),
            allow_indirect: environment.allow_indirect,
        };
        self.runner = Some(Runner::start(parameters)?);
        tracing::debug!(
            queue = self.index,
            size,
            next_avail = self.next_avail,
            "queue running"
        );
        Ok(())
    }

    /// Stops the queue for good and lets go of the worker pool.
    pub(super) fn shut_down(&mut self) {
        self.pause();
        self.dispatch = None;
    }
}
