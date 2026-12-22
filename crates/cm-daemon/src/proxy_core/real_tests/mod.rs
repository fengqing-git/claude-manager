//! The real proxy engine, end to end on loopback: an engine server per protocol, the
//! daemon's core in front of it, and the exit check and the gateway through the core. In
//! `chain` such a server is only the front node of a static SOCKS5 exit.
//!
//! Runs only when `CM_PROXY_CORE` names Xray-core, for example
//! `CM_PROXY_CORE=/path/to/xray cargo test -p cm-daemon --lib proxy_core::real_tests`;
//! otherwise every test passes without doing anything. Nothing leaves this computer: the
//! server sends every destination to a local service, and the probe target is a
//! documentation address (192.0.2.0/24) nobody routes.
#![cfg(unix)]

use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::Path;
use std::time::Duration;

use cm_instance::{ExitIpService, ExitWatch, GeolocationService, ProxyHealth};
use cm_netstack::{DnsConfig, NetConfig, NetStack};
use url::Url;

use self::servers::{Server, Services, node, services, start_server};
use super::*;

mod chain;
mod exit;
mod segments;
mod servers;

pub(super) const EXIT_IP: &str = "203.0.113.7";
/// What the gateway probes: its first resolver, rewritten by the server to a local one.
pub(super) const PROBE_TARGET: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 53), 53);
/// The in-tunnel resolver of the WireGuard node, answered by the server itself.
pub(super) const TUNNEL_DNS: &str = "192.0.2.54";
/// Where the server's resolver puts the services' names, sent on to 127.0.0.1.
pub(super) const SERVICES: &str = "192.0.2.80";
/// The static exit's own server: a name only the front node's server knows.
pub(super) const EXIT_HOST: &str = "exit.cm-test.invalid";
pub(super) const EXIT_PORT: u16 = 1080;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Protocol {
    VlessReality,
    Hysteria2,
    Shadowsocks,
    Trojan,
    WireGuard,
}

impl Protocol {
    /// Whether the node is reached over TCP, so a stopped server refuses at once.
    pub(super) fn is_tcp(self) -> bool {
        matches!(self, Self::VlessReality | Self::Shadowsocks | Self::Trojan)
    }
}

fn engine() -> Option<PathBuf> {
    let path = PathBuf::from(cm_platform::env_override(
        cm_platform::EnvOverride::ProxyCore,
    )?);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("CM_PROXY_CORE does not name a file; skipping");
        None
    }
}

struct Lab {
    _dir: tempfile::TempDir,
    pids: PathBuf,
    cores: ProxyCores,
    fragment: String,
    server: Server,
    exit: ExitIpService,
    geolocation: GeolocationService,
}

impl Lab {
    async fn start(engine: &Path, protocol: Protocol) -> Self {
        let services = services().await;
        let (server, fragment) = node(engine, protocol, &services);
        let server = start_server(engine, &server).await;
        Self::with(engine, server, fragment, &services)
    }

    /// The daemon's cores for `fragment`, which reaches `services` through `server`.
    fn with(engine: &Path, server: Server, fragment: String, services: &Services) -> Self {
        let dir = tempfile::TempDir::new().unwrap();
        let pids = dir.path().join("pids");
        std::fs::create_dir(&pids).unwrap();
        let cores = ProxyCores::with(
            Launcher {
                program: Program::At(engine.to_owned()),
                children: Some(ChildRegistry::new(pids.clone())),
                work_dir: dir.path().to_owned(),
            },
            Duration::from_millis(500),
            CancellationToken::new(),
        );
        let base = |host: &str, path: &str| {
            Url::parse(&format!(
                "http://{host}.cm-test.invalid:{}/{path}",
                services.http
            ))
            .unwrap()
        };
        let exit = ExitIpService {
            claude_url: Url::parse(&format!("http://{SERVICES}:{}/", services.http)).unwrap(),
            trace_url: base("trace", "cdn-cgi/trace"),
            fallback_url: base("trace", "ip"),
            second_fallback_url: base("trace", "checkip"),
        };
        let geolocation = GeolocationService::with_endpoints(base("geo", "api/"), base("geo", ""))
            .unwrap()
            .with_exit_ip_service(exit.clone());
        Self {
            _dir: dir,
            pids,
            cores,
            fragment,
            server,
            exit,
            geolocation,
        }
    }

    /// A lease on the core of proxy `owner`, or of a draft.
    async fn endpoint(&self, owner: Owner) -> Result<Endpoint, ApiError> {
        let key = CoreKey {
            owner,
            node: [1; 32],
        };
        self.cores
            .acquire_node(key, Node::from_fragment(&self.fragment))
            .await
    }

    fn pids(&self) -> Vec<u32> {
        std::fs::read_dir(&self.pids)
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                entry
                    .path()
                    .file_stem()
                    .and_then(|stem| stem.to_str()?.parse().ok())
            })
            .collect()
    }

    async fn check(&self, endpoint: &Endpoint) -> Result<cm_proto::ProxyCheck, ApiError> {
        let exits = ExitWatch::new(Duration::MAX);
        let question = crate::proxy_check::Question::test("node", &exits);
        let (exit, geolocation) = (&self.exit, &self.geolocation);
        crate::proxy_check::check_through(endpoint, exit, geolocation, question)
            .await
            .map(|found| found.check)
    }
}

async fn until(limit: Duration, mut condition: impl AsyncFnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < deadline {
        if condition().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn kill(pid: u32) {
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(i32::try_from(pid).unwrap()),
        nix::sys::signal::Signal::SIGKILL,
    )
    .unwrap();
}

async fn scenario(protocol: Protocol) {
    let Some(engine) = engine() else {
        return;
    };
    let mut lab = Lab::start(&engine, protocol).await;
    let id = ProxyId::generate();

    // The exit check, through a shared core.
    let endpoint = lab.endpoint(Owner::Proxy(id)).await.unwrap();
    assert_eq!(endpoint.kind(), ProxyKind::Relay);
    let found = lab.check(&endpoint).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP, "{protocol:?}");
    assert_eq!(found.country.as_deref(), Some("JP"));
    assert_eq!(found.location.unwrap().city.as_deref(), Some("Tokyo"));
    assert_eq!(lab.pids().len(), 1);

    // An account's gateway through the same core.
    let mut config = NetConfig::with_kind(endpoint.config.clone(), endpoint.kind());
    config.dns = DnsConfig {
        resolvers: vec![PROBE_TARGET],
    };
    let net = Arc::new(NetStack::new(config));
    let mut health = net.health();
    net.probe()
        .await
        .expect("the resolver answers through the node");
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Healthy);

    // The engine dies: the gateway fails closed and goes down.
    let pid = lab.pids()[0];
    kill(pid);
    assert!(until(Duration::from_secs(5), async || !lab.pids().contains(&pid)).await);
    for _ in 0..3 {
        assert!(
            net.probe().await.is_err(),
            "{protocol:?}: nothing gets through"
        );
    }
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Down);

    // A draft gets a core of its own, gone with its lease. It can be up before the core that
    // died is started again, which waits a second.
    let draft = lab.endpoint(Owner::Draft(1)).await.unwrap();
    assert!(until(Duration::from_secs(5), async || lab.pids().len() == 2).await);
    assert_eq!(lab.check(&draft).await.unwrap().exit_ip, EXIT_IP);
    drop(draft);
    assert!(until(Duration::from_secs(5), async || lab.pids().len() == 1).await);

    // The node goes down: the engine still accepts every CONNECT and then drops it, which
    // the gateway's probes and the check put on the proxy all the same.
    lab.server.child.kill().await.unwrap();
    let held = lab.endpoint(Owner::Proxy(id)).await.unwrap();
    for _ in 0..3 {
        assert!(net.probe().await.is_err(), "{protocol:?}");
    }
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Down);
    if protocol.is_tcp() {
        // Over QUIC or WireGuard only the request timeouts would tell, which take long.
        let error = lab.check(&held).await.unwrap_err();
        assert!(
            matches!(
                error.code,
                ErrorCode::ProxyUnreachable | ErrorCode::ProxyTimeout
            ),
            "{protocol:?}: {error:?}"
        );
    }

    // Nobody uses the core any more: it stops after the idle time.
    drop(endpoint);
    drop(held);
    drop(net);
    assert!(until(Duration::from_secs(5), async || lab.pids().is_empty()).await);
}

#[tokio::test]
async fn vless_reality_through_the_engine() {
    scenario(Protocol::VlessReality).await;
}

#[tokio::test]
async fn hysteria2_through_the_engine() {
    scenario(Protocol::Hysteria2).await;
}

#[tokio::test]
async fn shadowsocks_through_the_engine() {
    scenario(Protocol::Shadowsocks).await;
}

#[tokio::test]
async fn wireguard_through_the_engine() {
    scenario(Protocol::WireGuard).await;
}
