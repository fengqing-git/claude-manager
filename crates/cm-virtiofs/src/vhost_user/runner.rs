//! One running queue: a thread that takes chains from the ring, and what finishes them.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::unistd::{pipe, read, write};
use parking_lot::Mutex;

use super::in_flight::InFlight;
use crate::transport::{Handler, ReplyBody};
use crate::virtio::body::{GuestReplyBody, GuestRequestBody};
use crate::virtio::chain::{DescriptorChain, parse_chain};
use crate::virtio::guest_memory::GuestMemory;
use crate::virtio::ring::{AvailRing, RingError, RingParts, UsedRing};

/// A guest can produce invalid chains forever, so only the first few are logged one by one.
const LOGGED_INVALID_CHAINS: u64 = 8;

/// The value of a call notification. Eventfds and QEMU's pipes both take eight bytes.
const CALL_VALUE: u64 = 1;

/// The guest's interrupt line for a queue. QEMU swaps it while the queue runs, to mask interrupts,
/// and relies on the old one being out of use by the time the swap is acknowledged.
#[derive(Default)]
pub(super) struct CallNotifier {
    fd: Mutex<Option<OwnedFd>>,
}

impl CallNotifier {
    pub(super) fn replace(&self, fd: Option<OwnedFd>) {
        *self.fd.lock() = fd;
    }

    fn notify(&self) {
        let fd = self.fd.lock();
        let Some(fd) = fd.as_ref() else { return };
        loop {
            match write(fd, &CALL_VALUE.to_ne_bytes()) {
                Err(Errno::EINTR) => {}
                // A full pipe already has a notification waiting. A closed one means the device is
                // being reset and QEMU no longer listens.
                Ok(_) | Err(Errno::EAGAIN | Errno::EPIPE) => return,
                Err(error) => {
                    tracing::warn!(%error, "writing the call descriptor failed");
                    return;
                }
            }
        }
    }
}

/// How a queue gets its chains run.
#[derive(Clone)]
pub(super) enum Dispatch {
    /// One at a time on the queue's own thread.
    Inline,
    /// On the worker pool, with at most `limit` taken from the ring at once.
    Pool {
        sender: mpsc::Sender<Job>,
        limit: usize,
    },
}

impl Dispatch {
    fn limit(&self) -> usize {
        match self {
            Dispatch::Inline => 1,
            Dispatch::Pool { limit, .. } => *limit,
        }
    }
}

/// What the thread, the workers and the control thread share while a queue runs.
struct Shared {
    queue_index: usize,
    memory: Arc<GuestMemory>,
    handler: Arc<dyn Handler>,
    used: Mutex<UsedRing>,
    call: Arc<CallNotifier>,
}

impl Shared {
    fn finish(&self, head: u16, used_len: u32) {
        let result = self.used.lock().push(head, used_len);
        match result {
            Ok(true) => self.call.notify(),
            Ok(false) => {}
            Err(error) => tracing::error!(queue = self.queue_index, %error, "used ring failure"),
        }
    }

    fn serve(&self, chain: DescriptorChain) -> u32 {
        let DescriptorChain {
            readable, writable, ..
        } = chain;
        let mut request = GuestRequestBody::new(&self.memory, readable);
        let mut reply = GuestReplyBody::new(&self.memory, writable);
        // A bug in one request must not take the device down or leave the chain unfinished.
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.handler.handle(&mut request, &mut reply)
        }));
        match result {
            // The chain limit keeps every reply well inside u32.
            Ok(true) => u32::try_from(reply.written()).unwrap_or(0),
            Ok(false) => 0,
            Err(_) => {
                tracing::error!(queue = self.queue_index, "the request handler panicked");
                0
            }
        }
    }
}

/// One chain on its way to the handler.
pub(super) struct Job {
    shared: Arc<Shared>,
    in_flight: Arc<InFlight>,
    chain: DescriptorChain,
}

impl Job {
    pub(super) fn run(self) {
        let Job {
            shared,
            in_flight,
            chain,
        } = self;
        let head = chain.head;
        let used_len = shared.serve(chain);
        shared.finish(head, used_len);
        // Before the release, so a drained queue has no reference left to the old guest memory.
        drop(shared);
        in_flight.release();
    }
}

pub(super) struct RunParameters {
    pub(super) queue_index: usize,
    pub(super) memory: Arc<GuestMemory>,
    pub(super) parts: RingParts,
    pub(super) next_avail: u16,
    pub(super) kick: Arc<OwnedFd>,
    pub(super) call: Arc<CallNotifier>,
    pub(super) handler: Arc<dyn Handler>,
    pub(super) dispatch: Dispatch,
    pub(super) allow_indirect: bool,
}

pub(super) struct RunOutcome {
    pub(super) next_avail: u16,
    pub(super) has_fault: bool,
}

pub(super) struct Runner {
    in_flight: Arc<InFlight>,
    wake: OwnedFd,
    thread: JoinHandle<RunOutcome>,
    start_next_avail: u16,
}

impl Runner {
    pub(super) fn start(parameters: RunParameters) -> Result<Self, RunnerError> {
        let RunParameters {
            queue_index,
            memory,
            parts,
            next_avail,
            kick,
            call,
            handler,
            dispatch,
            allow_indirect,
        } = parameters;
        let used = UsedRing::new(Arc::clone(&memory), parts).map_err(RunnerError::Ring)?;
        let (wake_read, wake) = pipe().map_err(RunnerError::Pipe)?;
        for fd in [&wake_read, &wake] {
            fcntl(fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC)).map_err(RunnerError::Pipe)?;
        }
        let in_flight = Arc::new(InFlight::new(dispatch.limit()));
        let poller = Poller {
            avail: AvailRing::new(Arc::clone(&memory), parts, next_avail),
            parts,
            shared: Arc::new(Shared {
                queue_index,
                memory,
                handler,
                used: Mutex::new(used),
                call,
            }),
            in_flight: Arc::clone(&in_flight),
            kick,
            wake: wake_read,
            dispatch,
            allow_indirect,
            invalid_chains: 0,
        };
        let thread = thread::Builder::new()
            .name(format!("virtiofs-queue-{queue_index}"))
            .spawn(move || poller.run())
            .map_err(RunnerError::Thread)?;
        Ok(Self {
            in_flight,
            wake,
            thread,
            start_next_avail: next_avail,
        })
    }

    /// Stops taking chains and waits until every chain taken has finished.
    pub(super) fn stop(self) -> RunOutcome {
        self.in_flight.request_stop();
        if let Err(error) = write(&self.wake, &[1]) {
            tracing::error!(%error, "cannot wake a queue thread");
        }
        let outcome = self.thread.join().unwrap_or_else(|_| {
            tracing::error!("a queue thread panicked");
            RunOutcome {
                next_avail: self.start_next_avail,
                has_fault: true,
            }
        });
        self.in_flight.wait_until_idle();
        outcome
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum RunnerError {
    #[error("cannot read the used ring")]
    Ring(#[source] RingError),
    #[error("cannot create the wake pipe")]
    Pipe(#[source] Errno),
    #[error("cannot start the queue thread")]
    Thread(#[source] io::Error),
}

enum Progress {
    RingIsEmpty,
    Stopping,
}

struct Poller {
    avail: AvailRing,
    parts: RingParts,
    shared: Arc<Shared>,
    in_flight: Arc<InFlight>,
    kick: Arc<OwnedFd>,
    wake: OwnedFd,
    dispatch: Dispatch,
    allow_indirect: bool,
    invalid_chains: u64,
}

impl Poller {
    fn run(mut self) -> RunOutcome {
        let queue = self.shared.queue_index;
        let mut is_kick_open = true;
        let mut has_fault = false;
        loop {
            match self.take_available() {
                Ok(Progress::RingIsEmpty) => {
                    if !self.wait_for_kick(&mut is_kick_open) {
                        break;
                    }
                }
                Ok(Progress::Stopping) => break,
                Err(error) => {
                    tracing::error!(queue, %error, "stopping the queue on a device error");
                    has_fault = true;
                    break;
                }
            }
        }
        if self.invalid_chains > LOGGED_INVALID_CHAINS {
            tracing::warn!(
                queue,
                count = self.invalid_chains,
                "invalid chains in total"
            );
        }
        RunOutcome {
            next_avail: self.avail.next_avail(),
            has_fault,
        }
    }

    /// Runs chains until the ring is empty. A chain is only taken when there is room for it, so
    /// the rest stay in guest memory instead of piling up here.
    fn take_available(&mut self) -> Result<Progress, RingError> {
        loop {
            if !self.in_flight.acquire() {
                return Ok(Progress::Stopping);
            }
            let head = match self.avail.pop() {
                Ok(Some(head)) => head,
                Ok(None) => {
                    self.in_flight.release();
                    return Ok(Progress::RingIsEmpty);
                }
                Err(error) => {
                    self.in_flight.release();
                    return Err(error);
                }
            };
            match parse_chain(&self.shared.memory, &self.parts, head, self.allow_indirect) {
                Ok(chain) => self.dispatch(chain),
                Err(error) => {
                    self.invalid_chains += 1;
                    if self.invalid_chains <= LOGGED_INVALID_CHAINS {
                        let queue = self.shared.queue_index;
                        tracing::warn!(queue, head, %error, "rejecting an invalid chain");
                    }
                    self.shared.finish(head, 0);
                    self.in_flight.release();
                }
            }
        }
    }

    fn dispatch(&self, chain: DescriptorChain) {
        let job = Job {
            shared: Arc::clone(&self.shared),
            in_flight: Arc::clone(&self.in_flight),
            chain,
        };
        match &self.dispatch {
            Dispatch::Inline => job.run(),
            Dispatch::Pool { sender, .. } => {
                if let Err(mpsc::SendError(job)) = sender.send(job) {
                    job.run();
                }
            }
        }
    }

    /// Returns true when the ring may have new chains, false when the queue has to stop.
    fn wait_for_kick(&self, is_kick_open: &mut bool) -> bool {
        loop {
            let mut waited = vec![PollFd::new(self.wake.as_fd(), PollFlags::POLLIN)];
            if *is_kick_open {
                waited.push(PollFd::new(self.kick.as_fd(), PollFlags::POLLIN));
            }
            match poll(&mut waited, PollTimeout::NONE) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => {
                    tracing::error!(%error, "waiting for a kick failed");
                    return false;
                }
            }
            if waited[0].any().unwrap_or(true) {
                return false;
            }
            if *is_kick_open && waited[1].any().unwrap_or(true) {
                *is_kick_open = drain_kick(&self.kick);
                if !*is_kick_open {
                    tracing::debug!(queue = self.shared.queue_index, "the kick pipe closed");
                }
                return true;
            }
        }
    }
}

/// Empties the kick pipe, because each kick is only a hint to look at the ring. Returns false
/// when no more kicks can ever arrive.
fn drain_kick(kick: &OwnedFd) -> bool {
    let mut buffer = [0u8; 512];
    loop {
        match read(kick, &mut buffer) {
            Ok(0) => return false,
            Ok(_) | Err(Errno::EINTR) => {}
            Err(Errno::EAGAIN) => return true,
            Err(error) => {
                tracing::warn!(%error, "reading the kick descriptor failed");
                return false;
            }
        }
    }
}

/// Keeps call and kick operations from blocking a thread. QEMU's pipes are already non-blocking.
pub(super) fn set_nonblocking(fd: &OwnedFd) -> Result<(), Errno> {
    let flags = fcntl(fd, FcntlArg::F_GETFL)?;
    let flags = OFlag::from_bits_retain(flags) | OFlag::O_NONBLOCK;
    fcntl(fd, FcntlArg::F_SETFL(flags))?;
    Ok(())
}
