//! The public face of the gateway: one `NetStack` per account.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::addressing::{Addressing, AttachError};
use crate::config::{DnsConfig, LinkSpec, NetConfig, ProxyConfig, ProxyKind};
use crate::events::{NetEvent, Rejection};
use crate::flow::FlowInfo;
use crate::health::ProxyHealth;
use crate::link::{FrameLink, spawn_pumps};
use crate::prober;
use crate::runner::{LinkCore, LinkRunner, RunnerParts};
use crate::shared::Shared;
use crate::socks5::ConnectError;
use crate::stats::{NetStats, Traffic};

/// Gateway for one account: shared proxy client, DNS, health and limits, plus one
/// runner per attached link.
pub struct NetStack {
    shared: Arc<Shared>,
    prober: JoinHandle<()>,
}

impl fmt::Debug for NetStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetStack")
            .field("health", &self.shared.health.current())
            .finish_non_exhaustive()
    }
}

impl NetStack {
    /// Must be called inside a Tokio runtime.
    pub fn new(config: NetConfig) -> Self {
        let shared = Arc::new(Shared::new(config));
        let prober = tokio::spawn(prober::run(Arc::clone(&shared)));
        Self { shared, prober }
    }

    /// Starts serving a guest NIC. Dropping the handle detaches the link.
    pub fn attach(&self, spec: LinkSpec, link: FrameLink) -> Result<LinkHandle, AttachError> {
        if self.shared.token.is_cancelled() {
            return Err(AttachError::ShutDown);
        }
        let addressing = Arc::new(Addressing::from_spec(&spec)?);
        if link.mtu != spec.mtu {
            return Err(AttachError::InvalidSpec(
                "link MTU differs from the specification",
            ));
        }
        let stats = Arc::clone(&self.shared.stats);
        let pumps = spawn_pumps(link, Arc::clone(&stats));
        let core = LinkCore::new(Arc::clone(&addressing), pumps.to_guest.clone(), stats);
        let core = Arc::new(Mutex::new(core));
        let name: Arc<str> = Arc::from(spec.name.as_str());
        let link_id = self
            .shared
            .register_link(Arc::clone(&name), Arc::clone(&core));
        let token = self.shared.token.child_token();
        let runner = LinkRunner::new(RunnerParts {
            link_id,
            name,
            addressing,
            shared: Arc::clone(&self.shared),
            core,
            pumps,
            token: token.clone(),
        });
        let task = self.shared.runners.spawn(runner.run());
        Ok(LinkHandle {
            name: spec.name,
            token,
            task: Some(task),
        })
    }

    /// A private native-process channel sharing this account's proxy, DNS and limits.
    pub fn native(&self) -> crate::NativeNetwork {
        crate::native::NativeNetwork::new(Arc::clone(&self.shared))
    }

    /// Switches proxies: every existing flow is reset, cached DNS answers are
    /// dropped and health starts over.
    pub fn set_proxy(&self, proxy: ProxyConfig) {
        self.set_upstream(proxy, ProxyKind::Server);
    }

    /// [`NetStack::set_proxy`] for a proxy of the given kind.
    pub fn set_upstream(&self, proxy: ProxyConfig, kind: ProxyKind) {
        self.shared.set_upstream(Some((proxy, kind)));
    }

    /// Drops the upstream: every existing flow is reset and cached DNS answers are dropped,
    /// as with [`NetStack::set_proxy`]; from then on new connections fail at once, DNS
    /// answers SERVFAIL and nothing is dialed until the next `set_proxy`.
    pub fn clear_proxy(&self) {
        self.shared.set_upstream(None);
    }

    /// Whether a proxy is set.
    pub fn has_proxy(&self) -> bool {
        self.shared.dialer().has_upstream()
    }

    /// Completes once the stack is shut down or dropped, so whatever keeps its upstream
    /// running can let go.
    pub fn closed(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        self.shared.token.clone().cancelled_owned()
    }

    /// Lets the guest reach private (LAN) addresses directly from this computer, or stops
    /// it; turning it off resets every LAN connection. See `docs/netstack.md`.
    pub fn set_lan_access(&self, enabled: bool) {
        self.shared.lan.set_enabled(enabled);
    }

    pub fn lan_access(&self) -> bool {
        self.shared.lan.current().enabled
    }

    /// Replaces how LAN destinations are dialed, so tests can stand in for a real LAN.
    #[cfg(feature = "test-util")]
    pub fn set_lan_connector(&self, connector: Arc<dyn crate::LanConnector>) {
        self.shared.lan.set_connector(connector);
    }

    pub fn set_dns(&self, dns: DnsConfig) {
        self.shared.set_dns(dns);
    }

    /// Closes pooled resolver connections and forgets cached answers, keeping
    /// the resolvers. Meant for after the host slept: pooled connections may
    /// be dead, and cached TTLs did not age while the monotonic clock stood still.
    pub fn reset_dns(&self) {
        self.shared.reset_dns();
    }

    pub fn health(&self) -> watch::Receiver<ProxyHealth> {
        self.shared.health.subscribe()
    }

    pub fn events(&self) -> broadcast::Receiver<NetEvent> {
        self.shared.events.subscribe()
    }

    pub fn stats(&self) -> NetStats {
        self.shared.stats.snapshot()
    }

    /// Bytes exchanged with the outside world so far, both links together; see [`Traffic`].
    pub fn traffic(&self) -> Traffic {
        self.shared.stats.traffic()
    }

    pub fn flows(&self) -> Vec<FlowInfo> {
        self.shared.flows()
    }

    /// The last 100 refused connections and datagrams, oldest first.
    pub fn recent_rejections(&self) -> Vec<Rejection> {
        self.shared.events.recent_rejections()
    }

    /// One CONNECT through the proxy to the first resolver; the outcome updates health.
    pub async fn probe(&self) -> Result<Duration, ConnectError> {
        let target = self.shared.probe_target();
        self.shared.dialer().probe(target).await
    }

    /// Detaches every link and closes all proxy connections.
    pub async fn shutdown(&self) {
        self.shared.token.cancel();
        self.shared.runners.close();
        self.shared.runners.wait().await;
        self.prober.abort();
        self.shared.dns.close();
    }
}

impl Drop for NetStack {
    fn drop(&mut self) {
        self.shared.token.cancel();
        self.prober.abort();
        self.shared.dns.close();
    }
}

/// An attached link. Dropping it detaches the link without waiting.
pub struct LinkHandle {
    name: String,
    token: CancellationToken,
    task: Option<JoinHandle<()>>,
}

impl fmt::Debug for LinkHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkHandle")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl LinkHandle {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Stops the link and waits until its flows and pumps are gone.
    pub async fn detach(mut self) {
        self.token.cancel();
        if let Some(task) = self.task.take() {
            // A runner that panicked has nothing left to clean up.
            let _ = task.await;
        }
    }
}

impl Drop for LinkHandle {
    fn drop(&mut self) {
        self.token.cancel();
    }
}
