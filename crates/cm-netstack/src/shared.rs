//! State shared by all links of one account.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::{Mutex, RwLock};
use tokio::sync::{Semaphore, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::config::{DnsConfig, NetConfig, ProxyConfig, ProxyKind};
use crate::dialer::Dialer;
use crate::dns::{DnsProxy, Upstreams};
use crate::events::EventHub;
use crate::flow::{FlowId, FlowInfo, FlowLimiter};
use crate::health::Health;
use crate::lan::Lan;
use crate::runner::LinkCore;
use crate::stats::Stats;

/// Probed when no resolver is configured.
const FALLBACK_PROBE_TARGET: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 53);

pub(crate) struct Shared {
    pub(crate) stats: Arc<Stats>,
    pub(crate) events: Arc<EventHub>,
    pub(crate) health: Arc<Health>,
    pub(crate) dns: DnsProxy,
    pub(crate) flow_limit: Arc<FlowLimiter>,
    pub(crate) connect_permits: Arc<Semaphore>,
    pub(crate) dns_permits: Arc<Semaphore>,
    pub(crate) token: CancellationToken,
    pub(crate) runners: TaskTracker,
    pub(crate) lan: Lan,
    dialer: RwLock<Arc<Dialer>>,
    settings: Mutex<Settings>,
    /// Bumped on every proxy change; links reset flows from older epochs.
    epoch: watch::Sender<u64>,
    next_flow: AtomicU64,
    next_link: AtomicU64,
    links: Mutex<HashMap<u64, LinkEntry>>,
}

struct Settings {
    epoch: u64,
    resolvers: Vec<SocketAddrV4>,
}

struct LinkEntry {
    name: Arc<str>,
    core: Arc<Mutex<LinkCore>>,
}

impl Shared {
    pub(crate) fn new(config: NetConfig) -> Self {
        let stats = Arc::new(Stats::default());
        let events = Arc::new(EventHub::new());
        let health = Arc::new(Health::new(Arc::clone(&events), 0));
        let upstream = config.proxy.map(|proxy| (proxy, config.proxy_kind));
        let target = first_resolver(&config.dns.resolvers);
        let dialer = Arc::new(Dialer::new(upstream, target, 0, Arc::clone(&health)));
        let upstreams = Upstreams::new(&config.dns.resolvers, &dialer);
        let limits = config.limits;
        Self {
            dns: DnsProxy::new(upstreams, Arc::clone(&stats)),
            flow_limit: FlowLimiter::new(limits.max_flows, Arc::clone(&stats)),
            connect_permits: Arc::new(Semaphore::new(limits.max_pending_connects)),
            dns_permits: Arc::new(Semaphore::new(limits.max_dns_queries)),
            token: CancellationToken::new(),
            runners: TaskTracker::new(),
            dialer: RwLock::new(dialer),
            settings: Mutex::new(Settings {
                epoch: 0,
                resolvers: config.dns.resolvers,
            }),
            epoch: watch::channel(0).0,
            next_flow: AtomicU64::new(0),
            next_link: AtomicU64::new(0),
            links: Mutex::new(HashMap::new()),
            lan: Lan::new(),
            stats,
            events,
            health,
        }
    }

    pub(crate) fn dialer(&self) -> Arc<Dialer> {
        Arc::clone(&self.dialer.read())
    }

    pub(crate) fn subscribe_epoch(&self) -> watch::Receiver<u64> {
        self.epoch.subscribe()
    }

    pub(crate) fn next_flow_id(&self) -> FlowId {
        self.next_flow.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// New flows use the new upstream at once (none: they fail at once); existing ones are
    /// reset by their links, and DNS starts over.
    pub(crate) fn set_upstream(&self, upstream: Option<(ProxyConfig, ProxyKind)>) {
        let mut settings = self.settings.lock();
        settings.epoch += 1;
        let epoch = settings.epoch;
        self.health.reset(epoch);
        let target = first_resolver(&settings.resolvers);
        let dialer = Arc::new(Dialer::new(
            upstream,
            target,
            epoch,
            Arc::clone(&self.health),
        ));
        *self.dialer.write() = Arc::clone(&dialer);
        self.dns
            .replace_upstreams(Upstreams::new(&settings.resolvers, &dialer));
        self.epoch.send_replace(epoch);
    }

    pub(crate) fn set_dns(&self, config: DnsConfig) {
        let mut settings = self.settings.lock();
        let mut dialer = self.dialer();
        let target = first_resolver(&config.resolvers);
        if dialer.probe_target() != target {
            dialer = Arc::new(dialer.retarget(target));
            *self.dialer.write() = Arc::clone(&dialer);
        }
        self.dns
            .replace_upstreams(Upstreams::new(&config.resolvers, &dialer));
        settings.resolvers = config.resolvers;
    }

    /// Same resolvers, fresh connections, empty cache.
    pub(crate) fn reset_dns(&self) {
        let settings = self.settings.lock();
        let dialer = self.dialer();
        self.dns
            .replace_upstreams(Upstreams::new(&settings.resolvers, &dialer));
    }

    /// Where probes CONNECT to: the first resolver, which DNS needs anyway.
    pub(crate) fn probe_target(&self) -> SocketAddrV4 {
        first_resolver(&self.settings.lock().resolvers)
    }

    pub(crate) fn register_link(&self, name: Arc<str>, core: Arc<Mutex<LinkCore>>) -> u64 {
        let id = self.next_link.fetch_add(1, Ordering::Relaxed);
        self.links.lock().insert(id, LinkEntry { name, core });
        id
    }

    pub(crate) fn unregister_link(&self, id: u64) {
        self.links.lock().remove(&id);
    }

    pub(crate) fn flows(&self) -> Vec<FlowInfo> {
        let links: Vec<_> = self
            .links
            .lock()
            .values()
            .map(|link| (Arc::clone(&link.name), Arc::clone(&link.core)))
            .collect();
        let now = Instant::now();
        links
            .iter()
            .flat_map(|(name, core)| core.lock().flow_infos(name, now))
            .collect()
    }
}

fn first_resolver(resolvers: &[SocketAddrV4]) -> SocketAddrV4 {
    resolvers.first().copied().unwrap_or(FALLBACK_PROBE_TARGET)
}
