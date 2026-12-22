//! A relay (the local proxy engine in front of the real server) reports the server being down
//! as an ordinary CONNECT failure: health has to judge it by the probe target instead.

use std::sync::Arc;
use std::time::Duration;

use cm_netstack::{ProxyHealth, ProxyKind, RejectReason};
use hickory_proto::op::ResponseCode;
use hickory_proto::rr::RecordType;
use tokio::sync::{Semaphore, watch};

use crate::harness::*;

async fn relay() -> Vm {
    vm_with(|config| config.proxy_kind = ProxyKind::Relay).await
}

async fn wait_for(health: &mut watch::Receiver<ProxyHealth>, wanted: ProxyHealth) -> bool {
    tokio::time::timeout(
        Duration::from_secs(10),
        health.wait_for(|state| *state == wanted),
    )
    .await
    .is_ok_and(|found| found.is_ok())
}

#[tokio::test]
async fn a_relay_that_cannot_reach_the_first_resolver_goes_down_and_recovers() {
    let vm = relay().await;
    let mut health = vm.stack.health();
    vm.stack.probe().await.expect("the resolver answers");
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Healthy);

    vm.socks.script(RESOLVER_1, Script::Fail(5));
    for _ in 0..3 {
        assert!(vm.stack.probe().await.is_err());
    }
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Down);

    vm.socks
        .script(RESOLVER_1, Script::Dns(Arc::clone(&vm.resolver)));
    assert!(wait_for(&mut health, ProxyHealth::Healthy).await);
}

#[tokio::test]
async fn the_same_refusal_from_a_proxy_server_is_the_destination_s_doing() {
    let vm = vm().await;
    vm.socks.script(RESOLVER_1, Script::Fail(5));
    for _ in 0..3 {
        assert!(vm.stack.probe().await.is_err());
    }
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
}

#[tokio::test]
async fn a_relay_probe_needs_an_answer_from_the_resolver() {
    let vm = relay().await;
    // The CONNECT succeeds but nothing answers the question: the server behind is unusable.
    vm.socks.script(RESOLVER_1, Script::Echo);
    let error = vm.stack.probe().await.unwrap_err();
    assert!(!error.is_auth_failure(), "{error:?}");
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Degraded);

    vm.socks
        .script(RESOLVER_1, Script::Dns(Arc::clone(&vm.resolver)));
    vm.stack.probe().await.expect("the resolver answers");
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
    assert!(vm.resolver.queries() >= 1);
}

#[tokio::test]
async fn guest_lookups_failing_at_the_first_resolver_take_a_relay_down() {
    let mut vm = relay().await;
    vm.socks.script(RESOLVER_1, Script::Fail(1));
    vm.socks.script(RESOLVER_2, Script::Fail(1));
    let mut health = vm.stack.health();
    for (index, port) in (40000..40003).enumerate() {
        let name = format!("down{index}.example.");
        let reply = vm
            .dns(&dns_query(7, &name, RecordType::A, false), port)
            .await;
        assert_eq!(reply.metadata.response_code, ResponseCode::ServFail);
    }
    assert!(wait_for(&mut health, ProxyHealth::Down).await);

    // Down: new connections fail at once, without asking the relay.
    let accepted = vm.socks.accepted();
    vm.guest.connect(public(70, 443));
    let found = vm
        .guest
        .run_until(5 * SECOND, |guest| {
            guest
                .received
                .iter()
                .filter_map(|frame| frames::parse_unreachable(frame))
                .any(|unreachable| unreachable.code == 0)
        })
        .await;
    assert!(found);
    assert_eq!(
        vm.stack.stats().connect_fail[RejectReason::ProxyDown.index()],
        1
    );
    assert_eq!(vm.socks.accepted(), accepted);
}

#[tokio::test]
async fn other_destinations_failing_through_a_relay_leave_health_alone() {
    let mut vm = relay().await;
    let dst = public(71, 443);
    vm.socks.script(dst, Script::Fail(5));
    for _ in 0..4 {
        vm.guest.connect(dst);
    }
    vm.until(5 * SECOND, |socks| socks.connects_to(dst) >= 4)
        .await;
    vm.guest.idle(Duration::from_millis(50)).await;
    assert_ne!(*vm.stack.health().borrow(), ProxyHealth::Down);
}

#[tokio::test]
async fn set_upstream_switches_between_a_server_and_a_relay() {
    let vm = vm().await;
    vm.socks.script(RESOLVER_1, Script::Fail(5));
    let config = vm.socks.config();
    vm.stack.set_upstream(config.clone(), ProxyKind::Relay);
    for _ in 0..3 {
        assert!(vm.stack.probe().await.is_err());
    }
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Down);
    vm.stack.set_upstream(config, ProxyKind::Server);
    assert!(vm.stack.probe().await.is_err());
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
}

#[tokio::test]
async fn a_relay_that_accepts_but_never_reaches_the_resolver_goes_down() {
    let mut vm = relay().await;
    vm.socks.script(RESOLVER_1, Script::Close);
    vm.socks.script(RESOLVER_2, Script::Close);
    let mut health = vm.stack.health();
    for (index, port) in (40100..40103).enumerate() {
        let name = format!("lazy{index}.example.");
        let reply = vm
            .dns(&dns_query(9, &name, RecordType::A, false), port)
            .await;
        assert_eq!(reply.metadata.response_code, ResponseCode::ServFail);
    }
    assert!(wait_for(&mut health, ProxyHealth::Down).await);

    // A proxy server that does the same is only failing these lookups.
    let mut vm = vm_with(|_| {}).await;
    vm.socks.script(RESOLVER_1, Script::Close);
    vm.socks.script(RESOLVER_2, Script::Close);
    for (index, port) in (40200..40203).enumerate() {
        let name = format!("lazy{index}.example.");
        vm.dns(&dns_query(9, &name, RecordType::A, false), port)
            .await;
    }
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
}

#[tokio::test]
async fn one_failed_way_to_the_resolver_takes_no_relay_down_however_many_names_wait() {
    let mut vm = relay().await;
    let gate = Arc::new(Semaphore::new(0));
    let gated = Script::Gate(Arc::clone(&gate), Box::new(Script::Close));
    vm.socks.script(RESOLVER_1, gated);
    for port in 40400..40408 {
        let query = dns_query(12, &format!("n{port}.example."), RecordType::A, false);
        vm.send_udp(std::net::SocketAddrV4::new(GW_IP, 53), port, &query)
            .await;
    }
    let all_wait = vm
        .guest
        .run_until(5 * SECOND, |_| {
            vm.stack.stats().dns_queries == 8 && vm.socks.connects_to(RESOLVER_1) == 1
        })
        .await;
    assert!(all_wait);
    gate.add_permits(1);
    for port in 40400..40408 {
        let reply = vm.dns_reply(port).await;
        assert_eq!(reply.metadata.response_code, ResponseCode::NXDomain);
    }
    assert_eq!(vm.socks.connects_to(RESOLVER_1), 2, "retried once for all");
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Degraded);
}

#[tokio::test]
async fn a_relay_that_is_slow_to_reach_the_resolver_is_not_at_fault() {
    let mut vm = relay().await;
    vm.resolver.set_delay(7 * SECOND);
    let query = dns_query(13, "slow.example.", RecordType::A, false);
    vm.send_udp(std::net::SocketAddrV4::new(GW_IP, 53), 40500, &query)
        .await;
    let resolver = Arc::clone(&vm.resolver);
    assert!(vm.until(5 * SECOND, |_| resolver.queries() == 1).await);
    skip(6 * SECOND).await;
    vm.guest.idle(Duration::from_millis(50)).await;
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Unknown);
    skip(SECOND).await;
    let reply = vm.dns_reply(40500).await;
    assert_eq!(reply.metadata.response_code, ResponseCode::NXDomain);
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
}

#[tokio::test]
async fn a_slow_relay_that_went_down_is_found_again() {
    let mut vm = relay().await;
    let mut health = vm.stack.health();
    vm.socks.script(RESOLVER_1, Script::Fail(1));
    for _ in 0..3 {
        assert!(vm.stack.probe().await.is_err());
    }
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Down);

    vm.resolver.set_delay(7 * SECOND);
    vm.socks
        .script(RESOLVER_1, Script::Dns(Arc::clone(&vm.resolver)));
    skip(SECOND).await;
    let resolver = Arc::clone(&vm.resolver);
    assert!(vm.until(5 * SECOND, |_| resolver.queries() == 1).await);
    skip(7 * SECOND).await;
    assert!(wait_for(&mut health, ProxyHealth::Healthy).await);
}

#[tokio::test]
async fn an_answer_from_the_first_resolver_is_what_makes_a_relay_healthy() {
    let mut vm = relay().await;
    let accepted = vm.guest.connect(public(72, 443));
    vm.until(5 * SECOND, |socks| socks.connects_to(public(72, 443)) == 1)
        .await;
    vm.guest.idle(Duration::from_millis(50)).await;
    vm.guest.tcp(accepted).abort();
    assert_eq!(
        *vm.stack.health().borrow(),
        ProxyHealth::Unknown,
        "an accepted CONNECT proves nothing"
    );
    vm.resolver.add(
        "answered.example",
        &[std::net::Ipv4Addr::new(93, 184, 216, 1)],
    );
    let reply = vm
        .dns(
            &dns_query(11, "answered.example.", RecordType::A, false),
            40300,
        )
        .await;
    assert_eq!(reply.metadata.response_code, ResponseCode::NoError);
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
}
