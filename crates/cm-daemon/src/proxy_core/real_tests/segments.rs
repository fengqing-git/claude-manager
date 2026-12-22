//! What a person is told about a route that does not work: a static exit behind one or two
//! front nodes, with another part of the way broken each time.

use cm_model::{Host, ProxyCredentials};
use cm_proxy_link::{CoreSpec, Hop, LinkSecret};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::Instant;

use super::exit::{Exit, PASSWORD, USERNAME};
use super::servers::front;
use super::*;
use crate::proxy_check::{locate_failure, locate_within};
use crate::proxy_upstream::{CoreUpstream, ServerName, key_of};

const NAME: &str = "Home IP";
const WRONG_PASSWORD: &str = "wrong-secret";
/// The far front node's own server: a name only the near one's server knows.
const FAR_HOST: &str = "far.cm-test.invalid";
const SERVICE_HOST: &str = "trace.cm-test.invalid";
/// The discard port, where nothing listens.
const CLOSED_PORT: u16 = 9;

/// A front node that takes connections to the exit, and to each host of `others`, which it
/// sends to a port on this computer. With the outbound that reaches it.
async fn start_front(engine: &Path, exit: u16, others: &[(&str, u16)]) -> (Server, Value) {
    let (mut server, outbound) = front(engine, Protocol::Shadowsocks, exit);
    for (host, port) in others {
        let way = json!({"tag": host, "protocol": "freedom", "settings": {
            "redirect": format!("127.0.0.1:{port}"),
            "finalRules": [{"action": "allow", "ip": ["127.0.0.1/32"]}]}});
        let rule = json!({"type": "field", "domain": [format!("full:{host}")],
            "outboundTag": host});
        server["outbounds"].as_array_mut().unwrap().push(way);
        let rules = server["routing"]["rules"].as_array_mut().unwrap();
        rules.insert(0, rule);
    }
    (start_server(engine, &server).await, outbound)
}

fn node_of(outbounds: &[Value]) -> CoreSpec {
    let text = json!({ "outbounds": outbounds }).to_string();
    let LinkSecret::Core(spec) = cm_proxy_link::parse(&text).unwrap().secret else {
        panic!("a node runs in the engine");
    };
    spec
}

fn route(spec: CoreSpec, fronts: impl IntoIterator<Item = ServerName>) -> CoreUpstream {
    let mut servers = vec![ServerName::Proxy(NAME.to_owned())];
    servers.extend(fronts);
    assert_eq!(spec.server_count(), servers.len());
    CoreUpstream {
        key: key_of(&spec),
        spec,
        label: NAME.to_owned(),
        servers,
    }
}

/// The exit behind other saved proxies, the one next to it first.
fn saved(password: &str, fronts: &[(&str, &Value)]) -> CoreUpstream {
    let host = Host::parse(EXIT_HOST).unwrap();
    let credentials = ProxyCredentials {
        username: USERNAME.to_owned(),
        password: password.to_owned().into(),
    };
    let nodes: Vec<CoreSpec> = fronts
        .iter()
        .map(|(_, outbound)| node_of(&[(*outbound).clone()]))
        .collect();
    let mut hops = vec![Hop::Socks {
        host: &host,
        port: EXIT_PORT.try_into().unwrap(),
        credentials: Some(&credentials),
    }];
    hops.extend(nodes.iter().map(Hop::Node));
    let names = fronts
        .iter()
        .map(|(name, _)| ServerName::Proxy((*name).to_owned()));
    route(CoreSpec::join(&hops).unwrap(), names)
}

/// The exit and its front node, pasted as one configuration.
fn pasted(mut front: Value) -> CoreUpstream {
    front["tag"] = json!("front");
    let exit = json!({
        "tag": "exit", "protocol": "socks",
        "settings": {"address": EXIT_HOST, "port": EXIT_PORT, "user": USERNAME, "pass": PASSWORD},
        "streamSettings": {"sockopt": {"dialerProxy": "front"}},
    });
    route(node_of(&[exit, front]), [ServerName::Pasted])
}

async fn check_whole(lab: &Lab, route: &CoreUpstream) -> Result<cm_proto::ProxyCheck, ApiError> {
    let whole = Upstream::Core(route.clone());
    let endpoint = lab.cores.endpoint(whole).await.unwrap();
    lab.check(&endpoint).await
}

/// What the check says about `route`, which does not work: the code, and the front node.
async fn told(lab: &Lab, route: &CoreUpstream) -> (ErrorCode, Option<String>) {
    let error = check_whole(lab, route).await.unwrap_err();
    let error = locate_failure(&lab.cores, &lab.exit, route, NAME, error).await;
    let are_stopped = until(Duration::from_secs(5), async || lab.pids().is_empty()).await;
    assert!(are_stopped, "no engine outlives the search");
    shown(&error)
}

fn shown(error: &ApiError) -> (ErrorCode, Option<String>) {
    let text = format!("{error:?}");
    for private in [
        USERNAME,
        PASSWORD,
        WRONG_PASSWORD,
        EXIT_HOST,
        FAR_HOST,
        "127.0.0.1",
    ] {
        assert!(!text.contains(private), "{text}");
    }
    assert_eq!(error.param("proxy"), Some(NAME), "{text}");
    (error.code, error.param("front").map(str::to_owned))
}

fn front_unreachable(name: &str) -> (ErrorCode, Option<String>) {
    (ErrorCode::ProxyFrontUnreachable, Some(name.to_owned()))
}

#[tokio::test]
async fn a_front_node_that_is_down_is_named() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let exit = Exit::start(services).await;
    let (server, near) = start_front(&engine, exit.port, &[]).await;
    let mut lab = Lab::with(&engine, server, String::new(), &services);
    let route = saved(PASSWORD, &[("Near", &near)]);
    let found = check_whole(&lab, &route).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP);

    lab.server.child.kill().await.unwrap();
    let connections = exit.seen().peers.len();
    assert_eq!(told(&lab, &route).await, front_unreachable("Near"));
    let seen = exit.seen();
    assert_eq!(seen.peers.len(), connections, "nothing goes around it");
}

#[tokio::test]
async fn an_exit_that_is_down_is_told_from_the_front_node_that_works() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let mut exit = Exit::start(services).await;
    let others = [(SERVICE_HOST, services.http)];
    let (server, near) = start_front(&engine, exit.port, &others).await;
    let lab = Lab::with(&engine, server, String::new(), &services);
    let route = saved(PASSWORD, &[("Near", &near)]);
    let found = check_whole(&lab, &route).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP);

    exit.stop().await;
    assert_eq!(
        told(&lab, &route).await,
        (ErrorCode::ProxyExitUnreachable, Some("Near".to_owned()))
    );
}

/// The front node takes connections to the exit alone, so on its own it seems not to work.
#[tokio::test]
async fn a_password_the_exit_refuses_is_called_wrong() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let exit = Exit::start(services).await;
    let (server, near) = start_front(&engine, exit.port, &[]).await;
    let lab = Lab::with(&engine, server, String::new(), &services);
    let route = saved(WRONG_PASSWORD, &[("Near", &near)]);

    assert_eq!(told(&lab, &route).await, (ErrorCode::ProxyAuthFailed, None));
    let seen = exit.seen();
    assert_eq!(seen.strangers, 0, "only the front connects: {seen:?}");
    assert!(seen.only_logins_with(WRONG_PASSWORD), "{seen:?}");
}

#[tokio::test]
async fn an_exit_that_leads_nowhere_is_told_by_its_login() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let nowhere = Services {
        http: CLOSED_PORT,
        dns: CLOSED_PORT,
    };
    let exit = Exit::start(nowhere).await;
    let others = [(SERVICE_HOST, services.http)];
    let (server, near) = start_front(&engine, exit.port, &others).await;
    let lab = Lab::with(&engine, server, String::new(), &services);
    let route = saved(PASSWORD, &[("Near", &near)]);

    assert_eq!(
        told(&lab, &route).await,
        (ErrorCode::ProxyExitNoInternet, None)
    );
    let seen = exit.seen();
    assert_eq!(seen.strangers, 0, "only the front connects: {seen:?}");
}

#[tokio::test]
async fn of_two_front_nodes_the_first_one_that_is_down_is_named() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let exit = Exit::start(services).await;
    let others = [(SERVICE_HOST, services.http)];
    let (mut far_server, mut far) = start_front(&engine, exit.port, &others).await;
    let dialed = &mut far["settings"]["servers"][0];
    dialed["address"] = json!(FAR_HOST);
    let port = u16::try_from(dialed["port"].as_u64().unwrap()).unwrap();
    let others = [(SERVICE_HOST, services.http), (FAR_HOST, port)];
    let (server, near) = start_front(&engine, CLOSED_PORT, &others).await;
    let mut lab = Lab::with(&engine, server, String::new(), &services);
    let route = saved(PASSWORD, &[("Far", &far), ("Near", &near)]);
    let found = check_whole(&lab, &route).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP);

    far_server.child.kill().await.unwrap();
    assert_eq!(told(&lab, &route).await, front_unreachable("Far"));
    lab.server.child.kill().await.unwrap();
    assert_eq!(told(&lab, &route).await, front_unreachable("Near"));
}

#[tokio::test]
async fn a_front_node_pasted_with_the_exit_has_no_name() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let exit = Exit::start(services).await;
    let (server, front) = start_front(&engine, exit.port, &[]).await;
    let mut lab = Lab::with(&engine, server, String::new(), &services);
    let route = pasted(front);
    let found = check_whole(&lab, &route).await.unwrap();
    assert_eq!(found.exit_ip, EXIT_IP);

    lab.server.child.kill().await.unwrap();
    assert_eq!(
        told(&lab, &route).await,
        (ErrorCode::ProxyFrontUnreachable, None)
    );
}

/// The way a blocked server looks: it is connected to, and no word comes back.
#[tokio::test]
async fn a_front_node_that_never_answers_is_named_when_the_time_is_up() {
    let Some(engine) = engine() else {
        return;
    };
    let services = services().await;
    let (server, mut near) = start_front(&engine, CLOSED_PORT, &[]).await;
    let lab = Lab::with(&engine, server, String::new(), &services);
    let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    near["settings"]["servers"][0]["port"] = json!(silent.local_addr().unwrap().port());
    let route = saved(PASSWORD, &[("Near", &near)]);
    let failure = ApiError::new(ErrorCode::ProxyTimeout, "no answer").with_param("proxy", NAME);
    let located = async |limit: Duration| {
        let started = Instant::now();
        let error = failure.clone();
        let error = locate_within(limit, &lab.cores, &lab.exit, &route, NAME, error).await;
        assert!(started.elapsed() < limit + Duration::from_secs(1));
        error
    };

    assert_eq!(
        located(Duration::from_millis(1)).await,
        failure,
        "nothing is known yet"
    );
    let error = located(Duration::from_secs(5)).await;
    assert_eq!(shown(&error), front_unreachable("Near"));
}
