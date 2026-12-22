//! A name looked up from this computer, the way an account behind the same proxy gets it.

use std::net::Ipv4Addr;

use cm_netstack::{ConnectError, LookupError, look_up};

use crate::harness::*;

const NAME: &str = "claude.example";
const IP: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 10);

#[tokio::test]
async fn asks_the_accounts_resolver_through_the_proxy() {
    let socks = MockSocks::start(Some(("alice", "s3cret"))).await;
    let resolver = MockResolver::new();
    resolver.add(NAME, &[IP]);
    socks.script(RESOLVER_1, Script::Dns(resolver));
    let found = look_up(&socks.config(), NAME).await.expect("found");
    assert_eq!(found, [IP]);
    assert_eq!(socks.connects(), [RESOLVER_1]);
    assert!(socks.domain_connects().is_empty());
}

#[tokio::test]
async fn the_second_resolver_stands_in_for_the_first() {
    let socks = MockSocks::start(None).await;
    let resolver = MockResolver::new();
    resolver.add(NAME, &[IP]);
    socks.script(RESOLVER_1, Script::Fail(5));
    socks.script(RESOLVER_2, Script::Dns(resolver));
    let found = look_up(&socks.config(), NAME).await.expect("found");
    assert_eq!(found, [IP]);
    assert_eq!(socks.connects(), [RESOLVER_1, RESOLVER_2]);
}

#[tokio::test]
async fn failures_say_whether_the_proxy_or_the_name_is_to_blame() {
    let socks = MockSocks::start(Some(("alice", "s3cret"))).await;
    let resolver = MockResolver::new();
    for address in [RESOLVER_1, RESOLVER_2] {
        socks.script(address, Script::Dns(resolver.clone()));
    }
    let error = look_up(&socks.config(), NAME).await.expect_err("unknown");
    assert!(matches!(error, LookupError::NoAddress), "{error:?}");

    let mut config = socks.config();
    config.auth = None;
    let error = look_up(&config, NAME).await.expect_err("refused");
    assert!(
        matches!(
            error,
            LookupError::Connect(ConnectError::NoAcceptableMethod)
        ),
        "{error:?}"
    );
}
