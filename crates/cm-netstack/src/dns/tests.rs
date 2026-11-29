use std::net::{Ipv4Addr, SocketAddrV4};

use hickory_proto::op::{Message, ResponseCode};
use hickory_proto::rr::RecordType;

use super::testutil::*;
use super::*;
use crate::config::{ProxyConfig, ProxyKind};
use crate::dialer::Dialer;
use crate::events::EventHub;
use crate::health::Health;

/// A proxy whose upstream points at a closed local port; tests here never reach it.
fn proxy() -> DnsProxy {
    let health = Arc::new(Health::new(Arc::new(EventHub::new()), 0));
    let config = ProxyConfig {
        host: "127.0.0.1".into(),
        port: 9,
        auth: None,
    };
    let resolvers = [SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 53)];
    let dialer = Arc::new(Dialer::new(
        Some((config, ProxyKind::Server)),
        resolvers[0],
        0,
        health,
    ));
    DnsProxy::new(
        Upstreams::new(&resolvers, &dialer),
        Arc::new(Stats::default()),
    )
}

fn udp() -> Transport {
    Transport::Udp { max_reply: 1472 }
}

fn seed(proxy: &DnsProxy, name: &str, ip: Ipv4Addr) {
    let query = message::parse_query(&query_wire(1, name, RecordType::A, None)).expect("query");
    let wire = response_wire(
        query.wire(),
        ResponseCode::NoError,
        vec![a_record(name, 300, ip)],
        vec![],
    );
    let answer = Arc::new(message::parse_answer(wire, &query).expect("answer"));
    proxy.cache.lock().insert(query.key, answer, Instant::now());
}

#[tokio::test]
async fn aaaa_and_local_names_are_answered_without_upstream() {
    let proxy = proxy();
    let aaaa = query_wire(7, "example.com.", RecordType::AAAA, Some((1232, false)));
    let reply = proxy
        .handle(&aaaa, udp(), ProxyHealth::Healthy)
        .await
        .expect("reply");
    let message = Message::from_vec(&reply).expect("valid");
    assert_eq!(message.metadata.response_code, ResponseCode::NoError);
    assert!(message.answers.is_empty());
    assert!(message.edns.is_some());

    let local = query_wire(8, "nas.home.arpa.", RecordType::A, None);
    let reply = proxy
        .handle(&local, udp(), ProxyHealth::Healthy)
        .await
        .expect("reply");
    assert_eq!(rcode_of(&reply), ResponseCode::NXDomain);
    assert_eq!(proxy.stats.dns_queries.get(), 2);
}

#[tokio::test]
async fn cached_answers_are_served_even_when_the_proxy_is_down() {
    let proxy = proxy();
    let ip = Ipv4Addr::new(93, 184, 216, 34);
    seed(&proxy, "example.com.", ip);

    let query = query_wire(0x4242, "EXAMPLE.com.", RecordType::A, None);
    let reply = proxy
        .handle(&query, udp(), ProxyHealth::Down)
        .await
        .expect("reply");
    let message = Message::from_vec(&reply).expect("valid");
    assert_eq!(message.metadata.id, 0x4242);
    assert_eq!(message.queries[0].name().to_ascii(), "EXAMPLE.com.");
    assert_eq!(message.answers.len(), 1);
    assert_eq!(proxy.stats.dns_hits.get(), 1);
}

#[tokio::test]
async fn uncached_questions_fail_fast_while_the_proxy_is_unusable() {
    let proxy = proxy();
    for health in [ProxyHealth::Down, ProxyHealth::AuthFailed] {
        let query = query_wire(9, "example.org.", RecordType::A, None);
        let reply = proxy.handle(&query, udp(), health).await.expect("reply");
        assert_eq!(rcode_of(&reply), ResponseCode::ServFail);
    }
    assert_eq!(proxy.stats.dns_fail.get(), 2);
}

#[tokio::test]
async fn udp_replies_respect_the_link_limit() {
    let proxy = proxy();
    let query = message::parse_query(&query_wire(
        1,
        "big.example.",
        RecordType::TXT,
        Some((4096, false)),
    ))
    .expect("query");
    let records = (0..40)
        .map(|i| txt_record("big.example.", 300, &format!("{i:0>60}")))
        .collect();
    let wire = response_wire(query.wire(), ResponseCode::NoError, records, vec![]);
    let answer = Arc::new(message::parse_answer(wire, &query).expect("answer"));
    proxy
        .cache
        .lock()
        .insert(query.key.clone(), answer, Instant::now());

    let reply = proxy
        .handle(query.wire(), udp(), ProxyHealth::Healthy)
        .await
        .expect("reply");
    let message = Message::from_vec(&reply).expect("valid");
    assert!(message.metadata.truncation, "larger than one frame");

    let reply = proxy
        .handle(query.wire(), Transport::Tcp, ProxyHealth::Healthy)
        .await
        .expect("reply");
    assert_eq!(Message::from_vec(&reply).expect("valid").answers.len(), 40);
}

#[tokio::test]
async fn replacing_upstreams_flushes_the_cache() {
    let proxy = proxy();
    seed(&proxy, "example.com.", Ipv4Addr::new(1, 2, 3, 4));
    let health = Arc::new(Health::new(Arc::new(EventHub::new()), 0));
    let config = ProxyConfig {
        host: "127.0.0.1".into(),
        port: 9,
        auth: None,
    };
    let target = SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 53);
    let dialer = Arc::new(Dialer::new(
        Some((config, ProxyKind::Server)),
        target,
        1,
        health,
    ));
    proxy.replace_upstreams(Upstreams::new(&[], &dialer));

    let query = query_wire(3, "example.com.", RecordType::A, None);
    let reply = proxy
        .handle(&query, udp(), ProxyHealth::Healthy)
        .await
        .expect("reply");
    assert_eq!(
        rcode_of(&reply),
        ResponseCode::ServFail,
        "no resolvers left"
    );
}

#[tokio::test]
async fn non_queries_get_no_reply() {
    let proxy = proxy();
    let mut response = query_wire(1, "example.com.", RecordType::A, None);
    response[2] |= 0x80;
    assert!(
        proxy
            .handle(&response, udp(), ProxyHealth::Healthy)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn a_non_recursive_answer_is_never_served_to_recursive_questions() {
    let proxy = proxy();
    // What an RD=0 question may bring back: the resolver knew nothing yet.
    let mut wire = query_wire(1, "victim.example.", RecordType::A, None);
    wire[2] &= !0x01;
    let probe = message::parse_query(&wire).expect("query");
    let empty = response_wire(probe.wire(), ResponseCode::NoError, vec![], vec![]);
    let answer = Arc::new(message::parse_answer(empty, &probe).expect("answer"));
    proxy
        .cache
        .lock()
        .insert(probe.key.clone(), answer, Instant::now());

    let query = query_wire(2, "victim.example.", RecordType::A, None);
    let reply = proxy
        .handle(&query, udp(), ProxyHealth::Down)
        .await
        .expect("reply");
    assert_eq!(
        rcode_of(&reply),
        ResponseCode::ServFail,
        "not from the cache"
    );
    assert_eq!(proxy.stats.dns_hits.get(), 0);
}

#[tokio::test]
async fn questions_with_a_client_subnet_bypass_the_cache() {
    let proxy = proxy();
    seed(&proxy, "example.com.", Ipv4Addr::new(1, 2, 3, 4));
    let reply = proxy
        .handle(
            &subnet_query_wire(5, "example.com."),
            udp(),
            ProxyHealth::Down,
        )
        .await
        .expect("reply");
    assert_eq!(
        rcode_of(&reply),
        ResponseCode::ServFail,
        "not from the cache"
    );
    assert_eq!(proxy.stats.dns_hits.get(), 0);
}
