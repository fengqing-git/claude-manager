use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use cm_netstack::ProxyHealth;
use hickory_proto::op::{Message, ResponseCode};
use hickory_proto::rr::{RData, RecordType};

use crate::harness::resolver::BIG_NAME;
use crate::harness::*;

const EXAMPLE_IP: Ipv4Addr = Ipv4Addr::new(93, 184, 216, 34);

fn addresses(message: &Message) -> Vec<Ipv4Addr> {
    message
        .answers
        .iter()
        .filter_map(|record| match record.data {
            RData::A(a) => Some(a.0),
            _ => None,
        })
        .collect()
}

/// Moves virtual time forward by `by` while nothing but timers can make progress.
async fn skip(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

#[tokio::test]
async fn answers_from_upstream_then_from_cache() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    let first = vm
        .dns(&dns_query(1, "example.com.", RecordType::A, true), 10001)
        .await;
    assert_eq!(addresses(&first), [EXAMPLE_IP]);
    assert_eq!(first.metadata.id, 1);
    let fetched = vm.stack.traffic();
    assert!(fetched.up > 0 && fetched.down > fetched.up, "{fetched:?}");

    let second = vm
        .dns(&dns_query(2, "EXAMPLE.com.", RecordType::A, true), 10002)
        .await;
    assert_eq!(addresses(&second), [EXAMPLE_IP]);
    assert_eq!(second.metadata.id, 2);
    assert_eq!(second.queries[0].name().to_ascii(), "EXAMPLE.com.");
    assert_eq!(vm.resolver.queries(), 1);
    let stats = vm.stack.stats();
    assert_eq!((stats.dns_queries, stats.dns_hits), (2, 1));
    assert!(stats.dns_latency_p50.is_some());
    // Only what went to the resolver counts; the cached answer never left the gateway.
    assert_eq!(vm.stack.traffic(), fetched);
    assert_eq!(
        (stats.dns_bytes_up, stats.dns_bytes_down),
        (fetched.up, fetched.down)
    );
    assert_eq!((stats.bytes_up, stats.bytes_down), (0, 0));
    // The only proxy connection carries DNS to the first resolver.
    assert_eq!(vm.socks.connects(), [RESOLVER_1]);
}

#[tokio::test]
async fn reset_dns_forgets_answers_and_reconnects() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    vm.dns(&dns_query(1, "example.com.", RecordType::A, true), 10001)
        .await;
    vm.stack.reset_dns();
    let again = vm
        .dns(&dns_query(2, "example.com.", RecordType::A, true), 10002)
        .await;
    assert_eq!(addresses(&again), [EXAMPLE_IP]);
    assert_eq!(vm.resolver.queries(), 2);
    // The old pooled connection was closed; the second query needed a new one.
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_1]);
}

#[tokio::test]
async fn aaaa_and_local_names_never_leave_the_gateway() {
    let mut vm = vm().await;
    let aaaa = vm
        .dns(&dns_query(3, "example.com.", RecordType::AAAA, true), 10003)
        .await;
    assert_eq!(aaaa.metadata.response_code, ResponseCode::NoError);
    assert!(aaaa.answers.is_empty());
    assert!(aaaa.edns.is_some());

    let local = vm
        .dns(&dns_query(4, "printer.local.", RecordType::A, false), 10004)
        .await;
    assert_eq!(local.metadata.response_code, ResponseCode::NXDomain);
    let reverse = vm
        .dns(
            &dns_query(5, "1.1.168.192.in-addr.arpa.", RecordType::PTR, false),
            10005,
        )
        .await;
    assert_eq!(reverse.metadata.response_code, ResponseCode::NXDomain);
    assert_eq!(vm.resolver.queries(), 0);
    assert!(vm.socks.connects().is_empty());
}

#[tokio::test]
async fn queries_to_any_address_are_answered_by_the_gateway_in_its_name() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    let quad9 = SocketAddrV4::new(Ipv4Addr::new(9, 9, 9, 9), 53);
    let query = dns_query(6, "example.com.", RecordType::A, false);
    vm.send_udp(quad9, 10006, &query).await;
    let reply = vm.udp_reply(10006).await.expect("reply");
    assert_eq!(reply.src, quad9);
    assert!(!vm.socks.connects().contains(&quad9));
}

#[tokio::test]
async fn identical_queries_in_flight_share_one_upstream_exchange() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    vm.resolver.set_delay(Duration::from_millis(300));
    let dst = SocketAddrV4::new(GW_IP, 53);
    for (id, port) in [(7, 10007), (8, 10008)] {
        vm.send_udp(
            dst,
            port,
            &dns_query(id, "example.com.", RecordType::A, false),
        )
        .await;
    }
    for port in [10007, 10008] {
        assert_eq!(addresses(&vm.dns_reply(port).await), [EXAMPLE_IP]);
    }
    assert_eq!(vm.resolver.queries(), 1);
}

#[tokio::test]
async fn fails_over_when_the_first_resolver_is_refused() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    vm.socks.script(RESOLVER_1, Script::Fail(5));
    let answer = vm
        .dns(&dns_query(9, "example.com.", RecordType::A, false), 10009)
        .await;
    assert_eq!(addresses(&answer), [EXAMPLE_IP]);
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_2]);
}

#[tokio::test]
async fn fails_over_when_the_first_resolver_does_not_answer() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    vm.socks.script(RESOLVER_1, Script::Hang);
    let query = dns_query(10, "example.com.", RecordType::A, false);
    vm.send_udp(SocketAddrV4::new(GW_IP, 53), 10010, &query)
        .await;
    assert!(
        vm.until(5 * SECOND, |s| s.connects_to(RESOLVER_1) == 1)
            .await
    );
    skip(Duration::from_millis(2500)).await;
    assert_eq!(addresses(&vm.dns_reply(10010).await), [EXAMPLE_IP]);
    assert_eq!(vm.socks.connects_to(RESOLVER_2), 1);
}

#[tokio::test]
async fn answers_servfail_when_every_resolver_times_out() {
    let mut vm = vm().await;
    vm.socks.script(RESOLVER_1, Script::Hang);
    vm.socks.script(RESOLVER_2, Script::Hang);
    let query = dns_query(12, "example.com.", RecordType::A, false);
    vm.send_udp(SocketAddrV4::new(GW_IP, 53), 10012, &query)
        .await;
    assert!(
        vm.until(5 * SECOND, |s| s.connects_to(RESOLVER_1) == 1)
            .await
    );
    skip(Duration::from_millis(2500)).await;
    assert!(
        vm.until(5 * SECOND, |s| s.connects_to(RESOLVER_2) == 1)
            .await
    );
    skip(Duration::from_millis(2500)).await;
    let reply = vm.dns_reply(10012).await;
    assert_eq!(reply.metadata.response_code, ResponseCode::ServFail);
    assert_eq!(vm.stack.stats().dns_fail, 1);
}

#[tokio::test]
async fn truncates_large_udp_answers_and_serves_them_over_tcp() {
    let mut vm = vm().await;
    let name = format!("{BIG_NAME}.");
    let query = dns_query(14, &name, RecordType::TXT, false);
    let truncated = vm.dns(&query, 10014).await;
    assert!(truncated.metadata.truncation);
    assert!(truncated.answers.is_empty());
    assert_eq!(truncated.queries.len(), 1);

    let handle = vm.guest.open(SocketAddrV4::new(GW_IP, 53)).await;
    let mut framed = (query.len() as u16).to_be_bytes().to_vec();
    framed.extend_from_slice(&query);
    vm.guest.write_all(handle, &framed).await;
    let len = vm.guest.read_exact(handle, 2).await;
    let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
    let full = Message::from_vec(&vm.guest.read_exact(handle, len).await).expect("valid");
    assert!(!full.metadata.truncation);
    assert_eq!(full.answers.len(), 30);
    assert_eq!(
        vm.resolver.queries(),
        1,
        "the TCP retry was served from cache"
    );
}

#[tokio::test]
async fn cached_answers_are_served_while_the_proxy_is_down() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    let cached = vm
        .dns(&dns_query(15, "example.com.", RecordType::A, false), 10015)
        .await;
    assert_eq!(addresses(&cached), [EXAMPLE_IP]);

    vm.socks.set_mode(Mode::CloseMidHandshake);
    for port in 1..=3 {
        vm.guest.connect(public(50, port));
    }
    let mut health = vm.stack.health();
    let down = vm
        .guest
        .run_until(5 * SECOND, |_| {
            *health.borrow_and_update() == ProxyHealth::Down
        })
        .await;
    assert!(down);

    let accepted = vm.socks.accepted();
    let still_cached = vm
        .dns(&dns_query(16, "example.com.", RecordType::A, false), 10016)
        .await;
    assert_eq!(addresses(&still_cached), [EXAMPLE_IP]);
    let uncached = vm
        .dns(&dns_query(17, "new.example.", RecordType::A, false), 10017)
        .await;
    assert_eq!(uncached.metadata.response_code, ResponseCode::ServFail);
    assert_eq!(
        vm.socks.accepted(),
        accepted,
        "DNS tried the proxy while it was down"
    );
}

#[tokio::test]
async fn a_dead_pooled_connection_is_retried_once_on_a_new_one() {
    let mut vm = vm().await;
    vm.resolver.add("a.example", &[EXAMPLE_IP]);
    vm.resolver.add("b.example", &[EXAMPLE_IP]);
    vm.dns(&dns_query(20, "a.example.", RecordType::A, false), 10020)
        .await;
    assert_eq!(vm.socks.connects_to(RESOLVER_1), 1);

    vm.resolver.drop_next_query();
    let answer = vm
        .dns(&dns_query(21, "b.example.", RecordType::A, false), 10021)
        .await;
    assert_eq!(addresses(&answer), [EXAMPLE_IP]);
    assert_eq!(
        vm.socks.connects_to(RESOLVER_1),
        2,
        "retried on a fresh connection"
    );
    assert_eq!(vm.socks.connects_to(RESOLVER_2), 0, "no failover needed");
}

#[tokio::test]
async fn a_second_connection_opens_when_many_queries_are_in_flight() {
    let mut vm = vm().await;
    vm.resolver.set_delay(Duration::from_millis(300));
    let dst = SocketAddrV4::new(GW_IP, 53);
    for i in 0..70u16 {
        let query = dns_query(100 + i, &format!("q{i}.example."), RecordType::A, false);
        vm.send_udp(dst, 20000 + i, &query).await;
    }
    for i in 0..70u16 {
        let reply = vm.dns_reply(20000 + i).await;
        assert_eq!(reply.metadata.response_code, ResponseCode::NXDomain);
    }
    assert_eq!(vm.socks.connects_to(RESOLVER_1), 2);
    assert_eq!(vm.resolver.queries(), 70, "pipelined, not repeated");
}

#[tokio::test]
async fn idle_resolver_connections_are_closed() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    vm.dns(&dns_query(22, "example.com.", RecordType::A, false), 10022)
        .await;
    assert_eq!(vm.socks.open_connections(), 1);
    skip(Duration::from_secs(31)).await;
    assert!(vm.until(5 * SECOND, |s| s.open_connections() == 0).await);
}

/// A recursive A query whose OPT record carries a client subnet (RFC 7871).
fn subnet_query(id: u16, name: &str) -> Vec<u8> {
    use hickory_proto::rr::rdata::opt::{ClientSubnet, EdnsOption};

    let mut message = Message::from_vec(&dns_query(id, name, RecordType::A, true)).expect("valid");
    if let Some(edns) = message.edns.as_mut() {
        edns.options_mut()
            .insert(EdnsOption::Subnet(ClientSubnet::new(
                Ipv4Addr::new(198, 51, 100, 0).into(),
                24,
                0,
            )));
    }
    message.to_vec().expect("encodable query")
}

#[tokio::test]
async fn answers_to_client_subnet_questions_are_never_cached() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    for (id, port) in [(1, 10001), (2, 10002)] {
        let reply = vm.dns(&subnet_query(id, "example.com."), port).await;
        assert_eq!(addresses(&reply), [EXAMPLE_IP]);
    }
    assert_eq!(vm.resolver.queries(), 2);
    // Nothing they brought back answers an ordinary question either.
    let plain = vm
        .dns(&dns_query(3, "example.com.", RecordType::A, true), 10003)
        .await;
    assert_eq!(addresses(&plain), [EXAMPLE_IP]);
    assert_eq!(vm.resolver.queries(), 3);
    assert_eq!(vm.stack.stats().dns_hits, 0);
}

#[tokio::test]
async fn non_recursive_questions_do_not_answer_recursive_ones() {
    let mut vm = vm().await;
    vm.resolver.add("example.com", &[EXAMPLE_IP]);
    let mut probe = dns_query(1, "example.com.", RecordType::A, true);
    probe[2] &= !0x01;
    vm.dns(&probe, 10001).await;
    let recursive = vm
        .dns(&dns_query(2, "example.com.", RecordType::A, true), 10002)
        .await;
    assert_eq!(addresses(&recursive), [EXAMPLE_IP]);
    assert_eq!(vm.resolver.queries(), 2, "the RD=0 answer was not reused");
    // Each kind is still cached for itself.
    vm.dns(&dns_query(3, "example.com.", RecordType::A, true), 10003)
        .await;
    assert_eq!(vm.resolver.queries(), 2);
}
