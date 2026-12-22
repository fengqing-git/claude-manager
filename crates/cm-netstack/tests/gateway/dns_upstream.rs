//! DNS through a proxy that needs time to get anywhere, to resolvers that drop connections:
//! the first lookup after a pause has to open a connection before it can be answered.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use hickory_proto::op::ResponseCode;
use hickory_proto::rr::RecordType;
use tokio::sync::Semaphore;

use crate::harness::resolver::Limits;
use crate::harness::*;

const IP: Ipv4Addr = Ipv4Addr::new(93, 184, 216, 34);
/// What 8.8.8.8 does.
const LIMITS: Limits = Limits {
    idle: Duration::from_secs(2),
    questions: 64,
};

async fn ask(vm: &mut Vm, name: &str, port: u16) {
    let query = dns_query(port, name, RecordType::A, false);
    vm.send_udp(SocketAddrV4::new(GW_IP, 53), port, &query)
        .await;
}

/// Asks for `names` new names at once, from as many source ports.
async fn ask_new_names(vm: &mut Vm, names: u16, first_port: u16) {
    for port in first_port..first_port + names {
        let name = format!("n{port}.example");
        vm.resolver.add(&name, &[IP]);
        ask(vm, &name, port).await;
    }
}

async fn is_resolved(vm: &mut Vm, port: u16) -> bool {
    let reply = vm.dns_reply(port).await;
    reply.metadata.response_code == ResponseCode::NoError && addresses(&reply) == [IP]
}

async fn until_asked(vm: &mut Vm, questions: usize) {
    let resolver = Arc::clone(&vm.resolver);
    vm.until(5 * SECOND, |_| resolver.queries() >= questions)
        .await;
    assert_eq!(resolver.queries(), questions);
}

#[tokio::test]
async fn a_resolver_that_is_slow_to_answer_is_not_given_up_on() {
    let mut vm = vm().await;
    // The proxy accepts at once, but both resolvers are far behind it.
    vm.resolver.set_delay(7 * SECOND);
    ask_new_names(&mut vm, 1, 30000).await;
    until_asked(&mut vm, 1).await;
    skip(Duration::from_millis(2500)).await;
    until_asked(&mut vm, 2).await;
    skip(Duration::from_millis(4500)).await;
    assert!(is_resolved(&mut vm, 30000).await);
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_2]);
}

#[tokio::test]
async fn time_spent_connecting_is_not_taken_from_the_answer() {
    let mut vm = vm().await;
    let gate = Arc::new(Semaphore::new(0));
    let resolver = Script::Dns(Arc::clone(&vm.resolver));
    vm.socks.script(
        RESOLVER_1,
        Script::Gate(Arc::clone(&gate), Box::new(resolver)),
    );
    vm.socks.script(RESOLVER_2, Script::Hang);
    ask_new_names(&mut vm, 1, 30010).await;
    assert!(
        vm.until(5 * SECOND, |s| s.connects_to(RESOLVER_1) == 1)
            .await
    );
    skip(4 * SECOND).await;
    assert!(
        vm.until(5 * SECOND, |s| s.connects_to(RESOLVER_2) == 1)
            .await
    );
    gate.add_permits(1);
    assert!(is_resolved(&mut vm, 30010).await);
    assert_eq!(vm.socks.connects_to(RESOLVER_1), 1);
}

#[tokio::test]
async fn a_page_of_new_names_survives_a_slow_start() {
    let mut vm = vm().await;
    // Longer than a connection in use may stay silent.
    vm.resolver.set_delay(6 * SECOND);
    ask_new_names(&mut vm, 8, 30020).await;
    until_asked(&mut vm, 8).await;
    skip(Duration::from_millis(2500)).await;
    until_asked(&mut vm, 16).await;
    skip(Duration::from_millis(3500)).await;
    for port in 30020..30028 {
        assert!(is_resolved(&mut vm, port).await, "{port}");
    }
    assert_eq!(vm.stack.stats().dns_fail, 0);
    // However many names wait, they share one connection to each resolver.
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_2]);
}

#[tokio::test]
async fn a_pause_leaves_no_question_on_a_connection_the_resolver_dropped() {
    let mut vm = vm().await;
    vm.resolver.set_limits(LIMITS);
    ask_new_names(&mut vm, 1, 30030).await;
    assert!(is_resolved(&mut vm, 30030).await);
    skip(Duration::from_millis(2500)).await;
    assert!(vm.until(SECOND, |s| s.open_connections() == 0).await);
    ask_new_names(&mut vm, 8, 30031).await;
    for port in 30031..30039 {
        assert!(is_resolved(&mut vm, port).await, "{port}");
    }
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_1]);
}

#[tokio::test]
async fn no_question_goes_beyond_what_a_resolver_answers_on_one_connection() {
    let mut vm = vm().await;
    vm.resolver.set_limits(LIMITS);
    for first_port in [30100, 30200, 30300] {
        ask_new_names(&mut vm, 40, first_port).await;
        for port in first_port..first_port + 40 {
            assert!(is_resolved(&mut vm, port).await, "{port}");
        }
    }
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_1]);
}

#[tokio::test]
async fn a_connection_that_may_be_asked_nothing_more_is_closed_at_once() {
    let mut vm = vm().await;
    ask_new_names(&mut vm, 64, 30400).await;
    for port in 30400..30464 {
        assert!(is_resolved(&mut vm, port).await, "{port}");
    }
    assert!(vm.until(SECOND, |s| s.open_connections() == 0).await);
}

#[tokio::test]
async fn questions_on_a_dead_connection_share_its_replacement() {
    let mut vm = vm().await;
    ask_new_names(&mut vm, 1, 30040).await;
    assert!(is_resolved(&mut vm, 30040).await);
    vm.resolver.drop_next_query();
    ask_new_names(&mut vm, 8, 30041).await;
    for port in 30041..30049 {
        assert!(is_resolved(&mut vm, port).await, "{port}");
    }
    assert_eq!(vm.socks.connects(), [RESOLVER_1, RESOLVER_1]);
}

#[tokio::test]
async fn a_connection_that_went_silent_is_replaced_in_time() {
    let mut vm = vm().await;
    ask_new_names(&mut vm, 1, 30050).await;
    assert!(is_resolved(&mut vm, 30050).await);
    // Nothing more comes back on this connection; only a new one would be answered.
    let silent = Arc::clone(&vm.resolver);
    silent.set_delay(3600 * SECOND);
    vm.resolver = MockResolver::new();
    vm.socks
        .script(RESOLVER_1, Script::Dns(Arc::clone(&vm.resolver)));
    vm.socks.script(RESOLVER_2, Script::Hang);
    ask_new_names(&mut vm, 1, 30051).await;
    assert!(vm.until(5 * SECOND, |_| silent.queries() == 2).await);
    skip(5 * SECOND).await;
    assert!(is_resolved(&mut vm, 30051).await);
}
