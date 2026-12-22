#![allow(clippy::unwrap_used)]

mod fallback;
mod metadata;
mod waiting;
mod wire;

use crate::testing::{MockSocks, SocksReply};

use super::*;
use wire::Fixture;

const PLACES: &str = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[-111.114,44.662]},"properties":{"housenumber":"39","street":"Pitchstone Drive","city":"West Yellowstone","state":"Montana","postcode":"59758","country":"United States"}}]}"#;
const EXIT: &str = r#"{"success":true,"ip":"203.0.113.7","latitude":44.662,"longitude":-111.114,"city":"West Yellowstone","region":"Montana","country":"United States"}"#;
const CENSUS: &str = r#"{"result":{"addressMatches":[{"matchedAddress":"39 PITCHSTONE DR, WEST YELLOWSTONE, MT, 59758","coordinates":{"x":-111.095094899349,"y":44.655648595555}}]}}"#;

fn service() -> GeolocationService {
    GeolocationService::with_endpoints(
        Url::parse("http://places.cm-test.invalid/api/").unwrap(),
        Url::parse("http://geo.cm-test.invalid/").unwrap(),
    )
    .unwrap()
    .with_exit_ip_service(crate::ExitIpService {
        claude_url: Url::parse("http://claude.cm-test.invalid/cdn-cgi/trace").unwrap(),
        trace_url: Url::parse("http://trace.cm-test.invalid/cdn-cgi/trace").unwrap(),
        fallback_url: Url::parse("http://ip.cm-test.invalid/").unwrap(),
        second_fallback_url: Url::parse("http://checkip.cm-test.invalid/").unwrap(),
    })
}

fn trace(socks: &MockSocks, ip: &str) {
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Http(format!("ip={ip}\nloc=US\n")),
    );
}

#[tokio::test]
async fn authenticated_requests_resolve_only_at_the_account_proxy() {
    let socks = MockSocks::with_credentials("someone", "private password").await;
    trace(&socks, "203.0.113.7");
    socks.reply(
        "places.cm-test.invalid",
        80,
        SocksReply::Http(PLACES.into()),
    );
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    let service = service();
    let places = service
        .search(&socks.proxy(), "39 Pitchstone Drive")
        .await
        .unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!(
        (places[0].latitude, places[0].longitude),
        (44.662, -111.114)
    );
    assert_eq!(
        places[0].label,
        "39 Pitchstone Drive, West Yellowstone, Montana, 59758, United States"
    );
    let exit = service.locate_exit(&socks.proxy()).await.unwrap();
    assert_eq!(exit.ip.to_string(), "203.0.113.7");
    assert_eq!(exit.city.as_deref(), Some("West Yellowstone"));
    assert_eq!(socks.connects().len(), 4);
    assert!(socks.connects().iter().all(|connect| {
        connect.is_domain
            && connect.port == 80
            && [
                "places.cm-test.invalid",
                "geo.cm-test.invalid",
                "trace.cm-test.invalid",
            ]
            .contains(&connect.host.as_str())
    }));
    for (host, request) in socks.requests() {
        let headers: Vec<_> = request.trim_end().lines().skip(1).collect();
        assert_eq!(headers, ["accept: */*", &format!("host: {host}")]);
    }
}

#[tokio::test]
async fn concurrent_clones_cache_results_without_repeated_provider_requests() {
    let socks = MockSocks::start().await;
    trace(&socks, "203.0.113.7");
    socks.reply(
        "places.cm-test.invalid",
        80,
        SocksReply::Http(PLACES.into()),
    );
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    let service = service();
    let clone = service.clone();
    let proxy = socks.proxy();
    let (first, second) = tokio::join!(
        service.search(&proxy, "Pitchstone Drive"),
        clone.search(&proxy, "  Pitchstone Drive  ")
    );
    assert_eq!(first.unwrap(), second.unwrap());
    let (first, second) = tokio::join!(service.locate_exit(&proxy), clone.locate_exit(&proxy));
    assert_eq!(first.unwrap(), second.unwrap());
    assert_eq!(socks.connects().len(), 4);
}

#[tokio::test]
async fn changing_the_proxy_does_not_reuse_another_exit_location() {
    let first = MockSocks::start().await;
    let second = MockSocks::start().await;
    trace(&first, "203.0.113.7");
    trace(&second, "198.51.100.9");
    first.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    second.reply(
        "geo.cm-test.invalid",
        80,
        SocksReply::Http(EXIT.replace("203.0.113.7", "198.51.100.9")),
    );
    let service = service();
    assert_eq!(
        service
            .locate_exit(&first.proxy())
            .await
            .unwrap()
            .ip
            .to_string(),
        "203.0.113.7"
    );
    assert_eq!(
        service
            .locate_exit(&second.proxy())
            .await
            .unwrap()
            .ip
            .to_string(),
        "198.51.100.9"
    );
    assert_eq!(first.connects().len(), 3);
    assert_eq!(second.connects().len(), 3);
}

#[tokio::test]
async fn a_relay_s_exit_is_cached_under_the_caller_s_key_not_its_launch() {
    let first_launch = MockSocks::start().await;
    let second_launch = MockSocks::start().await;
    let other_node = MockSocks::start().await;
    for socks in [&first_launch, &second_launch, &other_node] {
        trace(socks, "203.0.113.7");
        socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    }
    let service = service();
    let node = [7; 32];
    service
        .locate_exit_keyed(&first_launch.proxy(), node)
        .await
        .unwrap();
    service
        .locate_exit_keyed(&second_launch.proxy(), node)
        .await
        .unwrap();
    assert!(second_launch.connects().is_empty());
    service
        .locate_exit_keyed(&other_node.proxy(), [8; 32])
        .await
        .unwrap();
    assert!(
        other_node
            .connects()
            .iter()
            .any(|connect| connect.host == "trace.cm-test.invalid")
    );
}

#[tokio::test]
async fn rotating_exit_is_refetched_after_the_short_cache_expires() {
    let socks = MockSocks::start().await;
    trace(&socks, "203.0.113.7");
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    let service = service();
    service.locate_exit(&socks.proxy()).await.unwrap();
    trace(&socks, "198.51.100.9");
    socks.reply(
        "geo.cm-test.invalid",
        80,
        SocksReply::Http(EXIT.replace("203.0.113.7", "198.51.100.9")),
    );
    assert_eq!(
        service
            .locate_exit(&socks.proxy())
            .await
            .unwrap()
            .ip
            .to_string(),
        "203.0.113.7"
    );
    tokio::time::pause();
    tokio::time::advance(EXIT_TTL + Duration::from_secs(1)).await;
    tokio::time::resume();
    assert_eq!(
        service
            .locate_exit(&socks.proxy())
            .await
            .unwrap()
            .ip
            .to_string(),
        "198.51.100.9"
    );
    assert_eq!(socks.connects().len(), 6);
}

async fn advance_clock(duration: Duration) {
    tokio::time::pause();
    tokio::time::advance(duration).await;
    tokio::time::resume();
}

#[tokio::test]
async fn minute_exit_checks_do_not_repeat_the_daily_geoip_lookup() {
    let socks = MockSocks::start().await;
    trace(&socks, "203.0.113.7");
    // Only an answer that names the time zone is kept for a day.
    socks.reply(
        "geo.cm-test.invalid",
        80,
        SocksReply::Http(metadata::METADATA.into()),
    );
    let service = service();
    for _ in 0..4 {
        assert_eq!(
            service
                .locate_exit(&socks.proxy())
                .await
                .unwrap()
                .ip
                .to_string(),
            "203.0.113.7"
        );
        advance_clock(EXIT_TTL + Duration::from_secs(1)).await;
    }
    let connects = socks.connects();
    assert_eq!(
        connects
            .iter()
            .filter(|connect| connect.host == "geo.cm-test.invalid")
            .count(),
        1
    );
    assert_eq!(
        connects
            .iter()
            .filter(|connect| connect.host == "trace.cm-test.invalid")
            .count(),
        8
    );
    advance_clock(GEOIP_TTL).await;
    service.locate_exit(&socks.proxy()).await.unwrap();
    assert_eq!(
        socks
            .connects()
            .iter()
            .filter(|connect| connect.host == "geo.cm-test.invalid")
            .count(),
        2
    );
}

#[tokio::test]
async fn proxies_with_the_same_confirmed_public_ip_share_only_geoip_metadata() {
    let first = MockSocks::start().await;
    let second = MockSocks::start().await;
    trace(&first, "203.0.113.7");
    trace(&second, "203.0.113.7");
    first.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    let service = service();
    let first_location = service.locate_exit(&first.proxy()).await.unwrap();
    assert_eq!(
        service.locate_exit(&second.proxy()).await.unwrap(),
        first_location
    );
    assert_eq!(second.connects().len(), 2);
    assert!(
        second
            .connects()
            .iter()
            .all(|connect| connect.host == "trace.cm-test.invalid")
    );
}

#[tokio::test]
async fn geoip_must_match_the_independently_confirmed_exit_and_uses_an_explicit_path() {
    let socks = MockSocks::start().await;
    trace(&socks, "203.0.113.7");
    socks.reply(
        "geo.cm-test.invalid",
        80,
        SocksReply::Http(EXIT.replace("203.0.113.7", "198.51.100.9")),
    );
    let lookup = service();
    assert!(matches!(
        lookup.locate_exit(&socks.proxy()).await,
        Err(GeolocationError::InvalidResponse)
    ));
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(EXIT.into()));
    lookup.locate_exit(&socks.proxy()).await.unwrap();
    assert_eq!(
        socks
            .connects()
            .iter()
            .filter(|connect| connect.host == "geo.cm-test.invalid")
            .count(),
        2
    );
    let fixture = Fixture::start("200 OK", &[], EXIT.as_bytes().to_vec()).await;
    service().locate_exit(&fixture.proxy()).await.unwrap();
    let requests = fixture.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].path.starts_with("/203.0.113.7?fields="));
}

#[tokio::test]
async fn explicit_us_address_prefers_the_census_match_and_caches_both_requests() {
    let socks = MockSocks::start().await;
    socks.reply(
        "places.cm-test.invalid",
        80,
        SocksReply::Http(PLACES.replace("Pitchstone Drive", "Montana Drive")),
    );
    socks.reply(
        "census.cm-test.invalid",
        80,
        SocksReply::Http(CENSUS.into()),
    );
    let service = service()
        .with_census_endpoint(Url::parse("http://census.cm-test.invalid/onelineaddress").unwrap())
        .unwrap();
    let query = "39 Pitchstone Drive, West Yellowstone, MT 59758";
    let places = service.search(&socks.proxy(), query).await.unwrap();
    assert_eq!(
        places[0].label,
        "39 PITCHSTONE DR, WEST YELLOWSTONE, MT, 59758"
    );
    assert_eq!(
        (places[0].latitude, places[0].longitude),
        (44.655648595555, -111.095094899349)
    );
    assert_eq!(
        service.clone().search(&socks.proxy(), query).await.unwrap(),
        places
    );
    assert_eq!(socks.connects().len(), 2);
    assert!(socks.connects().iter().all(|connect| connect.is_domain));
}

#[tokio::test]
async fn census_outages_preserve_the_real_photon_candidates() {
    let socks = MockSocks::start().await;
    socks.reply(
        "places.cm-test.invalid",
        80,
        SocksReply::Http(PLACES.into()),
    );
    let service = service()
        .with_census_endpoint(Url::parse("http://census.cm-test.invalid/onelineaddress").unwrap())
        .unwrap();
    let places = service
        .search(
            &socks.proxy(),
            "39 Pitchstone Drive, West Yellowstone, MT 59758",
        )
        .await
        .unwrap();
    assert_eq!(places, parse::places(PLACES.as_bytes()).unwrap());
    assert_eq!(socks.connects().len(), 2);
}

#[test]
fn census_is_limited_to_explicit_us_structural_addresses_and_valid_results() {
    assert!(is_us_address(
        "39 Pitchstone Drive, West Yellowstone, MT 59758"
    ));
    assert!(is_us_address(
        "39 Pitchstone Drive West Yellowstone mt 59758-1234"
    ));
    for query in [
        "West Yellowstone",
        "Montana 59758",
        "39 Pitchstone Drive",
        "10 Downing Street London SW1A 2AA",
        "39 street ZZ 12345",
        "39 street MT 1234",
        "39 street MT 12345-12x4",
    ] {
        assert!(!is_us_address(query), "{query}");
    }
    for body in [
        CENSUS.replace("44.655648595555", "91"),
        CENSUS.replace("39 PITCHSTONE DR", "Bad\nAddress"),
        "{}".into(),
    ] {
        assert!(matches!(
            parse::census(body.as_bytes()),
            Err(GeolocationError::InvalidResponse)
        ));
    }
    assert!(
        parse::census(br#"{"result":{"addressMatches":[]}}"#)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn rejects_invalid_queries_before_any_network_request() {
    let socks = MockSocks::start().await;
    let service = service();
    for query in [
        String::new(),
        " \n ".into(),
        "a\nb".into(),
        "address\n".into(),
        "地".repeat(257),
    ] {
        assert!(matches!(
            service.search(&socks.proxy(), &query).await,
            Err(GeolocationError::InvalidQuery)
        ));
    }
    assert!(socks.connects().is_empty());
}

#[tokio::test]
async fn query_is_encoded_and_the_provider_cannot_raise_the_result_limit() {
    let fixture = Fixture::start("200 OK", &[], PLACES.as_bytes().to_vec()).await;
    let service = service();
    service
        .search(&fixture.proxy(), "地址 &limit=999#? =+ %")
        .await
        .unwrap();
    let requests = fixture.requests();
    assert_eq!(requests.len(), 1);
    let url = Url::parse(&format!(
        "http://places.cm-test.invalid{}",
        requests[0].path
    ))
    .unwrap();
    let query: Vec<_> = url.query_pairs().collect();
    assert_eq!(
        query,
        [
            ("q".into(), "地址 &limit=999#? =+ %".into()),
            ("limit".into(), "5".into())
        ]
    );
    assert!(requests[0].domain);
    assert_eq!(requests[0].host, "places.cm-test.invalid");
}

#[tokio::test]
async fn service_clones_rate_limit_distinct_requests() {
    let fixture = Fixture::start("200 OK", &[], PLACES.as_bytes().to_vec()).await;
    let service = service();
    let clone = service.clone();
    let proxy = fixture.proxy();
    let (first, second) = tokio::join!(service.search(&proxy, "one"), clone.search(&proxy, "two"));
    first.unwrap();
    second.unwrap();
    let requests = fixture.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].at.duration_since(requests[0].at) >= Duration::from_millis(990));
}

#[tokio::test]
async fn a_refused_proxy_has_no_direct_fallback_and_errors_hide_private_input() {
    let socks = MockSocks::with_credentials("someone", "private-password-secret").await;
    let mut proxy = socks.proxy();
    if let Some(auth) = &mut proxy.auth {
        auth.password = "wrong-password-secret".to_owned().into();
    }
    let error = service()
        .search(&proxy, "private-address-secret")
        .await
        .unwrap_err();
    assert!(matches!(error, GeolocationError::Request(_)));
    let mut message = format!("{error:?} {error}");
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        message.push_str(&format!(" {cause:?} {cause}"));
        source = cause.source();
    }
    assert!(!message.contains("private-address-secret"));
    assert!(!message.contains("password-secret"));
    assert_eq!(socks.auth_failures(), 1);
    assert!(socks.connects().is_empty());
}

#[tokio::test]
async fn an_available_origin_is_never_contacted_directly_when_the_proxy_refuses() {
    let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = Url::parse(&format!("http://{}/", origin.local_addr().unwrap())).unwrap();
    let service = GeolocationService::with_endpoints(endpoint.clone(), endpoint).unwrap();
    let socks = MockSocks::start().await;
    assert!(matches!(
        service.search(&socks.proxy(), "address").await,
        Err(GeolocationError::Request(_))
    ));
    assert_eq!(socks.connects().len(), 1);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), origin.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn redirects_are_refused_without_visiting_the_target() {
    let fixture = Fixture::start(
        "302 Found",
        &[("Location", "http://unexpected.cm-test.invalid/")],
        Vec::new(),
    )
    .await;
    assert!(matches!(
        service().locate_exit(&fixture.proxy()).await,
        Err(GeolocationError::Status(302))
    ));
    assert_eq!(fixture.requests().len(), 2);
    assert_eq!(fixture.requests()[1].host, "geo.cm-test.invalid");
}

#[tokio::test]
async fn rate_limit_status_preserves_only_the_retry_duration() {
    let fixture = Fixture::start(
        "429 Too Many Requests",
        &[("Retry-After", "120")],
        Vec::new(),
    )
    .await;
    assert!(matches!(
        service().locate_exit(&fixture.proxy()).await,
        Err(GeolocationError::RateLimited {
            retry_after_seconds: Some(120)
        })
    ));
}

#[tokio::test]
async fn timeout_is_reported_without_service_or_address_details() {
    let fixture = Fixture::stalled().await;
    let request = service();
    let proxy = fixture.proxy();
    let task = tokio::spawn(async move { request.search(&proxy, "private-address-secret").await });
    fixture.wait_for_request().await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(16)).await;
    let error = task.await.unwrap().unwrap_err();
    tokio::time::resume();
    assert!(matches!(error, GeolocationError::Timeout), "{error:?}");
}

#[tokio::test]
async fn oversize_content_length_and_streamed_bodies_are_rejected() {
    for declared in [true, false] {
        let fixture = Fixture::oversized(declared).await;
        assert!(matches!(
            service().locate_exit(&fixture.proxy()).await,
            Err(GeolocationError::TooLarge)
        ));
    }
}

#[test]
fn validates_provider_shapes_and_coordinates_instead_of_trusting_json() {
    for bad in [
        PLACES.replace("FeatureCollection", "other"),
        PLACES.replace("Point", "Polygon"),
        PLACES.replace("[-111.114,44.662]", "[44.662,-111.114]"),
        PLACES.replace("[-111.114,44.662]", "[-111.114,44.662,10]"),
        PLACES.replace("[-111.114,44.662]", "[1e400,44.662]"),
        PLACES.replace("Pitchstone Drive", "Pitchstone\\nDrive"),
        "{}".into(),
        "not json".into(),
    ] {
        assert!(
            matches!(
                parse::places(bad.as_bytes()),
                Err(GeolocationError::InvalidResponse)
            ),
            "{bad}"
        );
    }
    for bad in [
        EXIT.replace("44.662", "91"),
        EXIT.replace("-111.114", "-181"),
        EXIT.replace("203.0.113.7", "not an IP"),
        EXIT.replace("United States", ""),
        EXIT.replace("Montana", "Bad\\nRegion"),
        "{}".into(),
    ] {
        assert!(
            matches!(
                parse::exit(bad.as_bytes(), "ipwho.is"),
                Err(GeolocationError::InvalidResponse)
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        parse::exit(br#"{"success":false,"message":"not public"}"#, "ipwho.is"),
        Err(GeolocationError::ServiceRejected)
    ));
    assert!(
        parse::places(br#"{"type":"FeatureCollection","features":[]}"#)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn results_are_capped_and_credentials_do_not_share_cache_keys() {
    let mut places: serde_json::Value = serde_json::from_str(PLACES).unwrap();
    let feature = places["features"][0].clone();
    places["features"] = serde_json::Value::Array(vec![feature; 20]);
    assert_eq!(
        parse::places(&serde_json::to_vec(&places).unwrap())
            .unwrap()
            .len(),
        5
    );
    let first = ProxyConfig {
        host: "proxy.invalid".into(),
        port: 1080,
        auth: None,
    };
    let mut second = first.clone();
    second.auth = Some(cm_netstack::ProxyAuth {
        username: "".into(),
        password: String::new().into(),
    });
    assert_ne!(proxy_cache_key(&first), proxy_cache_key(&second));
    let mut third = second.clone();
    third.auth.as_mut().unwrap().password = "changed".to_owned().into();
    assert_ne!(proxy_cache_key(&second), proxy_cache_key(&third));
}
