//! One task per link: classifies guest frames, drives smoltcp, and owns the link's
//! flow tasks. Event driven: it sleeps until a frame arrives, a flow task reads or
//! writes, a smoltcp timer is due, the proxy changes, or the link is detached.

mod device;
mod ingress;
mod link_core;

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::{self, JoinError, JoinSet};
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

pub(crate) use self::link_core::LinkCore;
use crate::addressing::Addressing;
use crate::events::NetEvent;
use crate::flow::FlowId;
use crate::lan::LanSwitch;
use crate::lan::udp::UdpRelays;
use crate::limiter::TokenBucket;
use crate::link::{Frame, Pumps};
use crate::shared::Shared;

/// Frames handled per wake-up before other tasks get a turn.
const MAX_BATCH: usize = 64;
/// Unsolicited ICMP errors (port and protocol unreachable) per link.
const ICMP_RATE: u32 = 100;
const ICMP_BURST: u32 = 200;
/// Fallback when smoltcp asks to be polled again without having made progress.
const MIN_REPOLL: Duration = Duration::from_millis(1);
/// How often finished flows are checked for removal; scanning them on every
/// wake-up would cost too much with many connections in TIME-WAIT.
const REAP_INTERVAL: Duration = Duration::from_millis(100);

pub(crate) struct LinkRunner {
    link_id: u64,
    name: Arc<str>,
    addressing: Arc<Addressing>,
    shared: Arc<Shared>,
    core: Arc<Mutex<LinkCore>>,
    pumps: Pumps,
    notify: Arc<Notify>,
    tasks: JoinSet<()>,
    task_flows: HashMap<task::Id, FlowId>,
    epoch: watch::Receiver<u64>,
    lan: watch::Receiver<LanSwitch>,
    lan_udp: UdpRelays,
    token: CancellationToken,
    icmp_budget: TokenBucket,
    deadline: Option<Instant>,
    next_reap: Instant,
    is_tx_blocked: bool,
}

pub(crate) struct RunnerParts {
    pub(crate) link_id: u64,
    pub(crate) name: Arc<str>,
    pub(crate) addressing: Arc<Addressing>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) core: Arc<Mutex<LinkCore>>,
    pub(crate) pumps: Pumps,
    pub(crate) token: CancellationToken,
}

impl LinkRunner {
    pub(crate) fn new(parts: RunnerParts) -> Self {
        let epoch = parts.shared.subscribe_epoch();
        let lan = parts.shared.lan.subscribe();
        Self {
            link_id: parts.link_id,
            name: parts.name,
            addressing: parts.addressing,
            shared: parts.shared,
            core: parts.core,
            pumps: parts.pumps,
            notify: Arc::new(Notify::new()),
            tasks: JoinSet::new(),
            task_flows: HashMap::new(),
            epoch,
            lan,
            lan_udp: UdpRelays::default(),
            token: parts.token,
            icmp_budget: TokenBucket::new(ICMP_RATE, ICMP_BURST, Instant::now()),
            deadline: None,
            next_reap: Instant::now(),
            is_tx_blocked: false,
        }
    }

    pub(crate) async fn run(mut self) {
        debug!(link = %self.name, "link attached");
        let failure = loop {
            let mut is_busy = false;
            tokio::select! {
                biased;
                () = self.token.cancelled() => break None,
                error = &mut self.pumps.reader => break Some(error),
                error = &mut self.pumps.writer => break Some(error),
                changed = self.epoch.changed() => {
                    if changed.is_err() {
                        break None;
                    }
                    let epoch = *self.epoch.borrow_and_update();
                    self.reset_flows_before(epoch);
                }
                changed = self.lan.changed() => {
                    if changed.is_err() {
                        break None;
                    }
                    let generation = self.lan.borrow_and_update().generation;
                    self.reset_lan_before(generation);
                }
                Some(joined) = self.tasks.join_next_with_id() => self.task_done(joined),
                Some(frame) = self.pumps.from_guest.recv() => is_busy = self.ingress_batch(frame),
                () = self.notify.notified() => {}
                Ok(()) = has_room(&self.pumps.to_guest), if self.is_tx_blocked => {}
                () = sleep_until(self.deadline.unwrap_or_else(Instant::now)), if self.deadline.is_some() => {}
            }
            self.egress();
            if is_busy {
                task::yield_now().await;
            }
        };
        self.shutdown(failure).await;
    }

    fn ingress_batch(&mut self, first: Frame) -> bool {
        self.ingress(first);
        for _ in 1..MAX_BATCH {
            match self.pumps.from_guest.try_recv() {
                Ok(frame) => self.ingress(frame),
                Err(_) => return false,
            }
        }
        true
    }

    fn egress(&mut self) {
        let now = Instant::now();
        let is_reap_due = now >= self.next_reap;
        let (egress, lingering) = {
            let mut core = self.core.lock();
            let egress = core.egress();
            let lingering = if is_reap_due {
                core.reap(now)
            } else {
                core.finished_flows()
            };
            (egress, lingering)
        };
        if is_reap_due {
            self.next_reap = now + REAP_INTERVAL;
            self.lan_udp.reap();
        }
        self.is_tx_blocked = egress.is_blocked;
        let smoltcp = match egress.next_poll {
            // While the queue is full, wait for room rather than for smoltcp.
            _ if egress.is_blocked => None,
            Some(delay) if delay.is_zero() && !egress.has_sent => Some(now + MIN_REPOLL),
            Some(delay) => Some(now + delay),
            None => None,
        };
        let reap = (lingering > 0 || !self.lan_udp.is_empty()).then_some(self.next_reap);
        self.deadline = smoltcp.into_iter().chain(reap).min();
    }

    fn task_done(&mut self, joined: Result<(task::Id, ()), JoinError>) {
        let id = match &joined {
            Ok((id, ())) => *id,
            Err(error) => {
                if error.is_panic() {
                    warn!(link = %self.name, "flow task panicked");
                }
                error.id()
            }
        };
        if let Some(flow) = self.task_flows.remove(&id) {
            self.core.lock().task_finished(flow, Instant::now());
        }
    }

    fn reset_flows_before(&mut self, epoch: u64) {
        let tasks = self.core.lock().reset_flows_before(epoch);
        debug!(link = %self.name, flows = tasks.len(), "proxy changed: resetting flows");
        for task in tasks {
            task.abort();
        }
    }

    /// LAN access was switched: whatever was opened under the previous setting ends.
    fn reset_lan_before(&mut self, generation: u64) {
        let tasks = self.core.lock().reset_lan_flows_before(generation);
        debug!(link = %self.name, flows = tasks.len(), "LAN access changed: resetting LAN flows");
        for task in tasks {
            task.abort();
        }
        self.lan_udp.reset_before(generation);
    }

    async fn shutdown(mut self, failure: Option<io::Error>) {
        // Aborting the flow tasks drops their proxy connections.
        self.tasks.shutdown().await;
        self.shared.unregister_link(self.link_id);
        match failure {
            Some(error) => {
                warn!(link = %self.name, %error, "link down");
                self.shared.events.emit(NetEvent::LinkDown {
                    link: self.name.to_string(),
                    error: error.to_string(),
                });
            }
            None => debug!(link = %self.name, "link detached"),
        }
    }
}

/// Resolves once the queue to the guest has room again; the slot is handed back
/// for smoltcp to use.
async fn has_room(to_guest: &mpsc::Sender<Frame>) -> Result<(), mpsc::error::SendError<()>> {
    to_guest.reserve().await.map(drop)
}
