use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, sleep, timeout};

use super::metadata::METADATA;
use super::*;

const PROVIDER: &str = "geo.cm-test.invalid";
const SECOND: Duration = Duration::from_secs(1);
/// Longer than any answer takes here, and much shorter than a provider may.
const SOON: Duration = Duration::from_secs(5);

type Found = Result<IpLocation, GeolocationError>;

fn ip(address: &str) -> IpAddr {
    address.parse().unwrap()
}

fn spawn(service: &GeolocationService, proxy: ProxyConfig, address: &str) -> JoinHandle<Found> {
    let (service, ip) = (service.clone(), ip(address));
    tokio::spawn(async move { service.location_for_ip(&proxy, ip, false).await })
}

#[tokio::test]
async fn a_provider_that_hangs_holds_up_nobody_else() {
    let hanging = Fixture::stalled().await;
    hanging.stall("trace.cm-test.invalid");
    let service = service();
    let mut stuck = JoinSet::new();
    for kind in 0..3 {
        let (service, proxy) = (service.clone(), hanging.proxy());
        stuck.spawn(async move {
            match kind {
                0 => service.search(&proxy, "address").await.is_ok(),
                1 => service.locate_exit(&proxy).await.is_ok(),
                _ => service
                    .location_for_ip(&proxy, ip("203.0.113.7"), false)
                    .await
                    .is_ok(),
            }
        });
        hanging.wait_for_request().await;
        advance_clock(SECOND).await;
    }

    // Another address, and the same one through another proxy.
    for address in ["198.51.100.9", "203.0.113.7"] {
        let socks = MockSocks::start().await;
        let body = METADATA.replace("203.0.113.7", address);
        socks.reply(PROVIDER, 80, SocksReply::Http(body));
        let asked = timeout(SOON, spawn(&service, socks.proxy(), address)).await;
        let found = asked.unwrap().unwrap().unwrap();
        assert_eq!(found.ip, ip(address));
        // What is kept needs no request, so it waits for none.
        let again = spawn(&service, socks.proxy(), address);
        let kept = timeout(Duration::from_millis(500), again).await;
        assert_eq!(kept.unwrap().unwrap().unwrap(), found);
        assert_eq!(socks.connects().len(), 1);
    }
    assert!(stuck.try_join_next().is_none());
}

#[tokio::test]
async fn callers_who_want_the_same_answer_share_one_request() {
    let socks = MockSocks::start().await;
    socks.reply(PROVIDER, 80, SocksReply::Http(METADATA.into()));
    let (service, proxy) = (service(), socks.proxy());
    let clone = service.clone();
    let address = ip("203.0.113.7");
    for (refresh, requests) in [(false, 1), (true, 2), (true, 3)] {
        let (first, second) = tokio::join!(
            service.location_for_ip(&proxy, address, refresh),
            clone.location_for_ip(&proxy, address, refresh)
        );
        assert_eq!(first.unwrap(), second.unwrap());
        assert_eq!(socks.connects().len(), requests);
    }
}

#[tokio::test]
async fn a_caller_that_gives_up_leaves_the_turn_to_the_next() {
    let fixture = Fixture::stalled().await;
    let service = service();
    let first = spawn(&service, fixture.proxy(), "203.0.113.7");
    fixture.wait_for_request().await;
    let second = spawn(&service, fixture.proxy(), "203.0.113.7");
    sleep(Duration::from_millis(50)).await;
    assert_eq!(fixture.requests().len(), 1);
    fixture.reply(PROVIDER, "200 OK", &[], METADATA);
    first.abort();
    let found = timeout(SOON, second).await.unwrap().unwrap().unwrap();
    assert_eq!(found.city.as_deref(), Some("Chicago"));
    assert_eq!(fixture.requests().len(), 2);
}

#[tokio::test]
async fn clones_ask_about_different_addresses_a_second_apart() {
    let fixture = Fixture::start("200 OK", &[], METADATA.into()).await;
    let service = service();
    let addresses = ["203.0.113.7", "198.51.100.9", "192.0.2.5"];
    let lookups = addresses.map(|address| spawn(&service, fixture.proxy(), address));
    for lookup in lookups {
        // Two of them get the answer to another question, which is refused.
        let _ = lookup.await.unwrap();
    }
    let requests = fixture.requests();
    assert_eq!(requests.len(), 3);
    for pair in requests.windows(2) {
        assert!(pair[1].at.duration_since(pair[0].at) >= Duration::from_millis(900));
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_gives_up_takes_no_moment_from_the_others() {
    let pace = Pace::default();
    let started = Instant::now();
    pace.wait().await;
    assert_eq!(started.elapsed().as_secs(), 0);
    for _ in 0..5 {
        let given_up = timeout(Duration::from_millis(100), pace.wait()).await;
        assert!(given_up.is_err());
    }
    pace.wait().await;
    assert_eq!(started.elapsed().as_secs(), 1);
    tokio::join!(pace.wait(), pace.wait());
    assert_eq!(started.elapsed().as_secs(), 3);
}
