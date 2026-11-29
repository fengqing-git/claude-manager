//! The smoltcp interface, sockets and flow table of one link, shared between the
//! runner and the flow tasks behind one mutex. Every method is short and never awaits.

mod flows;

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Arc;
use std::time::Duration;

use smoltcp::iface::{Config, Interface, PollResult, SocketSet};
use smoltcp::socket::tcp;
use smoltcp::wire::{HardwareAddress, IpCidr};
use tokio::sync::mpsc;
use tokio::time::Instant;

pub(crate) use self::flows::NewFlow;
use super::device::LinkDevice;
use crate::addressing::Addressing;
use crate::flow::{FlowId, FlowTable, SocketSlot};
use crate::link::Frame;
use crate::stats::Stats;

/// Each egress pass sends at most one segment per socket.
const EGRESS_PASSES: usize = 64;

pub(crate) struct LinkCore {
    iface: Interface,
    device: LinkDevice,
    /// Sockets smoltcp polls.
    active: SocketSet<'static>,
    /// Sockets holding a guest SYN until the proxy has connected. smoltcp reports a
    /// paused socket as always ready to send, so polling it would make the runner spin.
    pending: SocketSet<'static>,
    flows: FlowTable,
    addressing: Arc<Addressing>,
    stats: Arc<Stats>,
    started: Instant,
}

pub(crate) struct Egress {
    /// smoltcp has more to send than the queue to the guest can take.
    pub(crate) is_blocked: bool,
    /// When smoltcp next needs to be polled, if at all.
    pub(crate) next_poll: Option<Duration>,
    pub(crate) has_sent: bool,
}

impl LinkCore {
    pub(crate) fn new(
        addressing: Arc<Addressing>,
        to_guest: mpsc::Sender<Frame>,
        stats: Arc<Stats>,
    ) -> Self {
        let started = Instant::now();
        let mut device = LinkDevice::new(to_guest, addressing.mtu, Arc::clone(&stats));
        let mut config = Config::new(HardwareAddress::Ethernet(addressing.gw_mac));
        // Seeds initial sequence numbers; RandomState is randomly keyed per process.
        config.random_seed = RandomState::new().hash_one(started);
        let mut iface = Interface::new(config, &mut device, smoltcp::time::Instant::ZERO);
        iface.update_ip_addrs(|addrs| {
            addrs
                .push(IpCidr::new(addressing.gw_ip.into(), addressing.prefix))
                .expect("a fresh interface has room for one address");
        });
        // Accept segments for any destination; only the default route makes that work.
        iface.set_any_ip(true);
        iface
            .routes_mut()
            .add_default_ipv4_route(addressing.gw_ip)
            .expect("a fresh interface has room for one route");
        Self {
            iface,
            device,
            active: SocketSet::new(Vec::new()),
            pending: SocketSet::new(Vec::new()),
            flows: FlowTable::default(),
            addressing,
            stats,
            started,
        }
    }

    fn now(&self) -> smoltcp::time::Instant {
        let elapsed = self.started.elapsed().as_micros();
        smoltcp::time::Instant::from_micros(i64::try_from(elapsed).unwrap_or(i64::MAX))
    }

    fn sockets(&mut self, pending: bool) -> &mut SocketSet<'static> {
        if pending {
            &mut self.pending
        } else {
            &mut self.active
        }
    }

    /// Hands one frame to smoltcp with the active sockets.
    pub(crate) fn ingress(&mut self, frame: Frame) {
        self.ingress_into(frame, false);
    }

    fn ingress_into(&mut self, frame: Frame, to_pending: bool) {
        let now = self.now();
        self.device.stage(frame);
        let sockets = if to_pending {
            &mut self.pending
        } else {
            &mut self.active
        };
        self.iface
            .poll_ingress_single(now, &mut self.device, sockets);
        self.device.clear_staged();
    }

    pub(crate) fn egress(&mut self) -> Egress {
        let now = self.now();
        let mut has_sent = false;
        for _ in 0..EGRESS_PASSES {
            let result = self
                .iface
                .poll_egress(now, &mut self.device, &mut self.active);
            if result == PollResult::None {
                break;
            }
            has_sent = true;
        }
        let is_blocked = self.device.take_exhausted();
        let next_poll = self
            .iface
            .poll_delay(now, &self.active)
            .map(|delay| Duration::from_micros(delay.total_micros()));
        Egress {
            is_blocked,
            next_poll,
            has_sent,
        }
    }

    /// The guest side of an established flow, for the flow's own stream.
    pub(crate) fn guest_socket(&mut self, id: FlowId) -> Option<&mut tcp::Socket<'static>> {
        match self.flows.get(id)?.socket {
            SocketSlot::Active(handle) => Some(self.active.get_mut(handle)),
            SocketSlot::Pending(_) => None,
        }
    }
}
