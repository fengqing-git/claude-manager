//! A static SOCKS5 exit behind a front node, pasted as one configuration or saved as two
//! proxies: two real hops. The front takes connections to the exit alone, and only by a name
//! this computer cannot look up; the exit alone reaches the services. So any answer has gone
//! through both.

use std::collections::BTreeSet;

use cm_model::{Host, ProxyCredentials, ProxyProtocol};
use cm_proxy_link::{CoreSpec, Hop, LinkSecret};
use serde_json::{Value, json};

use super::exit::{CONNECT, Exit, PASSWORD, Request, Target, USERNAME};
use super::servers::{front, split_exit};
use super::*;
use crate::proxy_upstream::CoreUpstream;

/// How the exit names the node it goes through.
#[derive(Debug, Clone, Copy)]
enum Through {
    DialerProxy,
    /// The older way to write it.
    ProxySettings,
    /// Not in what was pasted: each is a proxy of its own, and one goes through the other.
    SavedProxy,
}

/// What a person pastes: the exit, and the front node it goes through.
fn pasted(mut front: Value, through: Through, password: &str) -> String {
    front["tag"] = json!("front");
    let mut exit = json!({
        "tag": "Static IP", "protocol": "socks",
        "settings": {"servers": [{"address": EXIT_HOST, "port": EXIT_PORT,
            "users": [{"user": USERNAME, "pass": password}]}]},
    });
    match through {
        Through::DialerProxy => {
            exit["streamSettings"] = json!({"sockopt": {"dialerProxy": "front"}});
        }
        Through::ProxySettings => exit["proxySettings"] = json!({"tag": "front"}),
        Through::SavedProxy => unreachable!("not one text"),
    }
    json!({"outbounds": [exit, front]}).to_string()
}

fn spec_of(text: &str, protocol: ProxyProtocol) -> CoreSpec {
    let link = cm_proxy_link::parse(text).unwrap();
    assert_eq!(link.protocol, protocol);
    let LinkSecret::Core(spec) = link.secret else {
        panic!("a node runs in the engine");
    };
    spec
}

/// The node the engine runs for the exit behind `front`.
fn route(front: Value, protocol: Protocol, through: Through, password: &str) -> CoreSpec {
    let spec = if matches!(through, Through::SavedProxy) {
        let protocol = match protocol {
            Protocol::Shadowsocks => ProxyProtocol::Shadowsocks,
            Protocol::Trojan => ProxyProtocol::Trojan,
            _ => ProxyProtocol::Vless,
        };
        let front = spec_of(&json!({ "outbounds": [front] }).to_string(), protocol);
        let host = Host::parse(EXIT_HOST).unwrap();
        let credentials = ProxyCredentials {
            username: USERNAME.to_owned(),
            password: password.to_owned().into(),
        };
        let exit = Hop::Socks {
            host: &host,
            port: EXIT_PORT.try_into().unwrap(),
            credentials: Some(&credentials),
        };
        CoreSpec::join(&[exit, Hop::Node(&front)]).unwrap()
    } else {
        spec_of(&pasted(front, through, password), ProxyProtocol::Socks5)
    };
    let summary = spec.summary();
    assert_eq!(summary.protocol, ProxyProtocol::Socks5);
    assert_eq!(summary.detail.as_deref(), Some("chained"));
    assert_eq!(summary.host.to_string(), EXIT_HOST);
    spec
}

struct Chain {
    /// Its server is the front.
    lab: Lab,
    services: Services,
    exit: Exit,
    /// The front's configuration, to start it again.
    front: Value,
}

impl Chain {
    /// Both hops, and the daemon's side made from the pasted text.
    async fn start(engine: &Path, protocol: Protocol, through: Through, password: &str) -> Self {
        let services = services().await;
        let exit = Exit::start(services).await;
        let (config, outbound) = front(engine, protocol, exit.port);
        let spec = route(outbound, protocol, through, password);
        let server = start_server(engine, &config).await;
        Self {
            lab: Lab::with(engine, server, spec.as_json().to_owned(), &services),
            services,
            exit,
            front: config,
        }
    }

    /// Nothing gets through: the gateway's probes take it down, and the check fails with the
    /// code returned.
    async fn cut_off(&self, net: &NetStack, endpoint: &Endpoint) -> ErrorCode {
        for _ in 0..3 {
            assert!(net.probe().await.is_err(), "nothing gets through");
        }
        assert_eq!(*net.health().borrow(), ProxyHealth::Down);
        self.lab.check(endpoint).await.unwrap_err().code
    }
}

/// An account's gateway through `endpoint`.
fn gateway(endpoint: &Endpoint) -> NetStack {
    let mut config = NetConfig::with_kind(endpoint.config.clone(), endpoint.kind());
    config.dns = DnsConfig {
        resolvers: vec![PROBE_TARGET],
    };
    NetStack::new(config)
}

async fn two_hops(protocol: Protocol, through: Through) {
    let Some(engine) = engine() else {
        return;
    };
    let mut chain = Chain::start(&engine, protocol, through, PASSWORD).await;
    let owner = Owner::Proxy(ProxyId::generate());
    let endpoint = chain.lab.endpoint(owner).await.unwrap();
    assert_eq!(endpoint.kind(), ProxyKind::Relay);

    let found = chain.lab.check(&endpoint).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP, "{protocol:?}");
    let net = gateway(&endpoint);
    net.probe()
        .await
        .expect("the resolver answers through both hops");
    assert_eq!(*net.health().borrow(), ProxyHealth::Healthy);

    let seen = chain.exit.seen();
    assert_eq!(seen.strangers, 0, "only the front connects: {seen:?}");
    assert!(seen.only_logins_with(PASSWORD), "{seen:?}");
    // The services by name, not looked up here; Claude's site by its address; DNS as a TCP
    // connection to the resolver; and no UDP ASSOCIATE.
    let connect = |target, port| Request {
        command: CONNECT,
        target,
        port,
    };
    let service = |name: &str| {
        let host = format!("{name}.cm-test.invalid");
        connect(Target::Name(host), chain.services.http)
    };
    let claude = Target::Address(SERVICES.parse().unwrap());
    let resolver = Target::Address((*PROBE_TARGET.ip()).into());
    assert_eq!(
        seen.requests.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            service("trace"),
            service("geo"),
            connect(claude, chain.services.http),
            connect(resolver, PROBE_TARGET.port()),
        ]),
        "{protocol:?}"
    );

    // Without the front the exit is out of reach: nothing goes around it.
    chain.lab.server.child.kill().await.unwrap();
    let connections = chain.exit.seen().peers.len();
    let code = chain.cut_off(&net, &endpoint).await;
    assert!(is_unreachable(code), "{protocol:?}: {code:?}");
    assert_eq!(chain.exit.seen().peers.len(), connections, "{protocol:?}");

    // The front is back, and everything with it.
    chain.lab.server = start_server(&engine, &chain.front).await;
    let recovered = until(Duration::from_secs(10), async || {
        net.probe().await.is_ok() && *net.health().borrow() == ProxyHealth::Healthy
    });
    assert!(recovered.await, "{protocol:?}");
    let found = chain.lab.check(&endpoint).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP, "{protocol:?}");

    // Without the exit the front alone leads nowhere.
    chain.exit.stop().await;
    let code = chain.cut_off(&net, &endpoint).await;
    assert!(is_unreachable(code), "{protocol:?}: {code:?}");
}

fn is_unreachable(code: ErrorCode) -> bool {
    matches!(code, ErrorCode::ProxyUnreachable | ErrorCode::ProxyTimeout)
}

#[tokio::test]
async fn a_static_exit_behind_shadowsocks() {
    two_hops(Protocol::Shadowsocks, Through::DialerProxy).await;
}

#[tokio::test]
async fn a_static_exit_behind_trojan() {
    two_hops(Protocol::Trojan, Through::ProxySettings).await;
}

#[tokio::test]
async fn a_static_exit_behind_vless_reality() {
    two_hops(Protocol::VlessReality, Through::DialerProxy).await;
}

#[tokio::test]
async fn a_static_exit_through_a_saved_shadowsocks() {
    two_hops(Protocol::Shadowsocks, Through::SavedProxy).await;
}

#[tokio::test]
async fn a_static_exit_through_a_saved_trojan() {
    two_hops(Protocol::Trojan, Through::SavedProxy).await;
}

#[tokio::test]
async fn a_static_exit_through_a_saved_vless_reality() {
    two_hops(Protocol::VlessReality, Through::SavedProxy).await;
}

/// The engine accepts every connection before it has logged in at the exit, so a login the
/// exit turns down looks like one that broke: the check calls the proxy unreachable, not its
/// password wrong.
#[tokio::test]
async fn a_wrong_password_behind_a_front_reads_as_unreachable() {
    let Some(engine) = engine() else {
        return;
    };
    let (front, through) = (Protocol::Shadowsocks, Through::DialerProxy);
    let chain = Chain::start(&engine, front, through, "wrong").await;
    let endpoint = chain.lab.endpoint(Owner::Draft(1)).await.unwrap();
    let code = chain.cut_off(&gateway(&endpoint), &endpoint).await;
    assert_eq!(code, ErrorCode::ProxyUnreachable);
    let seen = chain.exit.seen();
    assert_eq!(seen.strangers, 0, "{seen:?}");
    assert!(seen.only_logins_with("wrong"), "{seen:?}");
    assert!(seen.requests.is_empty(), "{seen:?}");
}

/// Only the front can look the exit up, for the connection the answers come over as well: left
/// to itself, the engine would open that one straight from this computer.
#[tokio::test]
async fn an_exit_that_answers_over_a_second_connection_gets_both_through_the_front() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let (config, port, mut exit) = split_exit(&engine, &services);
    let _exit = start_server(&engine, &config).await;
    let (config, mut front) = front(&engine, Protocol::Shadowsocks, port);
    exit["tag"] = json!("exit");
    exit["proxySettings"] = json!({"tag": "front"});
    front["tag"] = json!("front");
    let link = cm_proxy_link::parse(&json!({"outbounds": [exit, front]}).to_string()).unwrap();
    assert_eq!(link.detail.as_deref(), Some("XHTTP · chained"));
    let LinkSecret::Core(spec) = link.secret else {
        panic!("a node runs in the engine");
    };
    let server = start_server(&engine, &config).await;
    let lab = Lab::with(&engine, server, spec.as_json().to_owned(), &services);
    let endpoint = lab.endpoint(Owner::Draft(1)).await.unwrap();
    assert_eq!(lab.check(&endpoint).await.unwrap().exit_ip, EXIT_IP);

    // One saved before that was written down is stored without it still.
    let older = spec.as_json().replace(r#","penetrate":true"#, "");
    let older = CoreSpec::from_json(&older).unwrap();
    assert!(!older.as_json().contains("penetrate"));
    let older = Upstream::Core(CoreUpstream::alone(older, "older".to_owned(), "older"));
    let endpoint = lab.cores.endpoint(older).await.unwrap();
    assert_eq!(lab.check(&endpoint).await.unwrap().exit_ip, EXIT_IP);
}
