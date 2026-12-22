use tokio::net::TcpListener;
use tokio::task::JoinSet;

use super::metadata::METADATA;
use super::*;

const FIRST: &str = "geo.cm-test.invalid";
const SECOND: &str = "second.cm-test.invalid";

/// The first provider when it knows nothing but the country.
const COUNTRY: &str = r#"{"success":true,"ip":"203.0.113.7","latitude":37.751,"longitude":-97.822,"city":"","region":"","country":"United States","country_code":"US","timezone":{"id":""}}"#;
const GEOJS: &str = r#"{"accuracy":5,"area_code":"0","asn":64500,"city":"Berkeley","continent_code":"NA","country":"United States","country_code":"US","country_code3":"USA","ip":"203.0.113.7","latitude":"37.8637","longitude":"-122.276","organization":"AS64500 Example","organization_name":"Example","region":"California","timezone":"America\/Los_Angeles"}"#;
const GEOJS_COUNTRY: &str = r#"{"accuracy":1000,"area_code":"0","asn":64500,"continent_code":"NA","country":"United States","country_code":"US","country_code3":"USA","ip":"203.0.113.7","latitude":"37.751","longitude":"-97.822","organization":"AS64500 Example","organization_name":"Example","timezone":"America\/Chicago"}"#;
const GEOJS_NOWHERE: &str = r#"{"area_code":"0","asn":64500,"ip":"203.0.113.7","latitude":"nil","longitude":"nil","organization":"AS64500 Example","organization_name":"Example"}"#;

fn lookup() -> GeolocationService {
    service()
        .with_fallback_endpoint(Url::parse("http://second.cm-test.invalid/v1/ip/geo/").unwrap())
        .unwrap()
}

/// Both providers answer in full until told otherwise.
async fn both() -> Fixture {
    let fixture = Fixture::start("200 OK", &[], Vec::new()).await;
    fixture.reply(FIRST, "200 OK", &[], METADATA);
    fixture.reply(SECOND, "200 OK", &[], GEOJS);
    fixture
}

async fn ask(
    service: &GeolocationService,
    fixture: &Fixture,
    refresh: bool,
) -> Result<IpLocation, GeolocationError> {
    let ip = "203.0.113.7".parse().unwrap();
    service.location_for_ip(&fixture.proxy(), ip, refresh).await
}

fn elsewhere(body: &str) -> String {
    body.replace("203.0.113.7", "198.51.100.9")
}

#[tokio::test]
async fn a_full_answer_of_the_first_provider_is_enough() {
    let fixture = both().await;
    let location = ask(&lookup(), &fixture, false).await.unwrap();
    assert_eq!(location.source, FIRST);
    assert_eq!(fixture.hosts(), [FIRST]);
}

#[tokio::test]
async fn the_second_provider_answers_whatever_is_wrong_with_the_first() {
    let wrong_address = elsewhere(METADATA);
    let mut lookups = JoinSet::new();
    for (status, body) in [
        ("429 Too Many Requests", ""),
        ("500 Internal Server Error", METADATA),
        ("302 Found", ""),
        ("200 OK", "not json"),
        ("200 OK", r#"{"success":false,"message":"limit"}"#),
        ("200 OK", COUNTRY),
        ("200 OK", wrong_address.as_str()),
    ] {
        let fixture = both().await;
        fixture.reply(FIRST, status, &[], body);
        let case = format!("{status} {body}");
        lookups.spawn(async move {
            let location = ask(&lookup(), &fixture, false).await;
            (case, location, fixture.requests())
        });
    }
    while let Some(lookup) = lookups.join_next().await {
        let (case, location, requests) = lookup.unwrap();
        let location = location.unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(location.source, SECOND, "{case}");
        assert_eq!(location.city.as_deref(), Some("Berkeley"), "{case}");
        assert_eq!(
            location.timezone.as_deref(),
            Some("America/Los_Angeles"),
            "{case}"
        );
        assert_eq!(requests.len(), 2, "{case}");
        assert_eq!(requests[0].host, FIRST, "{case}");
        assert_eq!(requests[1].host, SECOND, "{case}");
        assert_eq!(requests[1].path, "/v1/ip/geo/203.0.113.7.json", "{case}");
    }
}

#[tokio::test]
async fn the_first_answer_stands_when_the_second_provider_says_no_more() {
    let wrong_address = elsewhere(GEOJS);
    let mut lookups = JoinSet::new();
    for (status, body) in [
        ("429 Too Many Requests", ""),
        ("200 OK", "not json"),
        ("200 OK", GEOJS_NOWHERE),
        ("200 OK", GEOJS_COUNTRY),
        ("200 OK", wrong_address.as_str()),
    ] {
        let fixture = both().await;
        fixture.reply(FIRST, "200 OK", &[], COUNTRY);
        fixture.reply(SECOND, status, &[], body);
        let case = format!("{status} {body}");
        lookups.spawn(async move {
            let location = ask(&lookup(), &fixture, false).await;
            (case, location, fixture.hosts())
        });
    }
    while let Some(lookup) = lookups.join_next().await {
        let (case, location, hosts) = lookup.unwrap();
        let location = location.unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(location.source, FIRST, "{case}");
        assert_eq!(location.country_code.as_deref(), Some("US"), "{case}");
        assert_eq!(location.timezone, None, "{case}");
        assert_eq!(hosts, [FIRST, SECOND], "{case}");
    }
}

#[tokio::test]
async fn of_two_answers_without_a_time_zone_the_one_that_says_more_counts() {
    let fixture = both().await;
    fixture.reply(FIRST, "200 OK", &[], COUNTRY);
    let unknown_zone = GEOJS.replace("Los_Angeles", "Olympus_Mons");
    fixture.reply(SECOND, "200 OK", &[], &unknown_zone);
    let location = ask(&lookup(), &fixture, false).await.unwrap();
    assert_eq!(location.source, SECOND);
    assert_eq!(location.city.as_deref(), Some("Berkeley"));
    assert_eq!(location.timezone, None);
}

#[tokio::test]
async fn when_both_fail_the_error_is_the_first_provider_s() {
    let fixture = both().await;
    fixture.reply(FIRST, "503 Service Unavailable", &[], "");
    fixture.reply(SECOND, "502 Bad Gateway", &[], "");
    let service = lookup();
    for _ in 0..2 {
        // The second time both rest, which is no reason to ask nobody.
        assert!(matches!(
            ask(&service, &fixture, false).await,
            Err(GeolocationError::Status(503))
        ));
    }
    assert_eq!(fixture.hosts(), [FIRST, SECOND, FIRST, SECOND]);
}

#[tokio::test]
async fn a_provider_that_failed_rests_as_long_as_the_other_answers() {
    let fixture = both().await;
    fixture.reply(FIRST, "503 Service Unavailable", &[], "");
    let service = lookup();
    ask(&service, &fixture, true).await.unwrap();
    ask(&service, &fixture, true).await.unwrap();
    assert_eq!(fixture.hosts(), [FIRST, SECOND, SECOND]);

    fixture.reply(SECOND, "502 Bad Gateway", &[], "");
    assert!(matches!(
        ask(&service, &fixture, true).await,
        Err(GeolocationError::Status(503))
    ));
    assert_eq!(fixture.hosts()[3..], [SECOND, FIRST]);

    fixture.reply(FIRST, "200 OK", &[], METADATA);
    advance_clock(Duration::from_secs(61)).await;
    assert_eq!(ask(&service, &fixture, true).await.unwrap().source, FIRST);
    assert_eq!(fixture.hosts()[5..], [FIRST]);
}

#[tokio::test]
async fn a_provider_that_failed_is_asked_again_when_the_other_names_no_time_zone() {
    let fixture = both().await;
    fixture.reply(FIRST, "503 Service Unavailable", &[], "");
    fixture.reply(SECOND, "200 OK", &[], GEOJS_COUNTRY);
    let service = lookup();
    let vague = ask(&service, &fixture, true).await.unwrap();
    assert_eq!(vague.timezone, None);
    fixture.reply(FIRST, "200 OK", &[], METADATA);
    assert_eq!(ask(&service, &fixture, true).await.unwrap().source, FIRST);
    assert_eq!(fixture.hosts(), [FIRST, SECOND, SECOND, FIRST]);
}

#[tokio::test]
async fn a_provider_over_its_limit_rests_for_as_long_as_it_says() {
    let fixture = both().await;
    let limit = [("Retry-After", "120")];
    fixture.reply(FIRST, "429 Too Many Requests", &limit, "");
    fixture.reply(SECOND, "200 OK", &[], GEOJS_COUNTRY);
    let service = lookup();
    ask(&service, &fixture, true).await.unwrap();
    advance_clock(Duration::from_secs(100)).await;
    // Even though the other one names no time zone.
    ask(&service, &fixture, true).await.unwrap();
    assert_eq!(fixture.hosts(), [FIRST, SECOND, SECOND]);
    advance_clock(Duration::from_secs(21)).await;
    ask(&service, &fixture, true).await.unwrap();
    assert_eq!(fixture.hosts()[3..], [FIRST, SECOND]);
}

#[test]
fn no_provider_can_ask_for_an_endless_rest() {
    let limited = |retry_after_seconds| {
        Rest::after(&GeolocationError::RateLimited {
            retry_after_seconds,
        })
    };
    let hour = Duration::from_secs(60 * 60);
    assert_eq!(limited(Some(u64::MAX)), (Rest::RateLimited, hour));
    assert_eq!(limited(None).1, Duration::from_secs(60));
    assert_eq!(
        Rest::after(&GeolocationError::Timeout),
        (Rest::Failed, Duration::from_secs(60))
    );
}

#[tokio::test]
async fn a_rest_is_about_one_address_only() {
    let fixture = both().await;
    fixture.reply(FIRST, "503 Service Unavailable", &[], "");
    let service = lookup();
    ask(&service, &fixture, false).await.unwrap();
    let other = elsewhere(METADATA);
    fixture.reply(FIRST, "200 OK", &[], &other);
    let location = service
        .location_for_ip(&fixture.proxy(), "198.51.100.9".parse().unwrap(), false)
        .await
        .unwrap();
    assert_eq!(location.source, FIRST);
}

#[tokio::test]
async fn an_answer_without_a_time_zone_is_kept_for_a_minute_and_a_full_one_for_a_day() {
    let fixture = both().await;
    fixture.reply(FIRST, "200 OK", &[], COUNTRY);
    let service = service();
    let vague = ask(&service, &fixture, false).await.unwrap();
    assert_eq!(ask(&service, &fixture, false).await.unwrap(), vague);
    assert_eq!(fixture.requests().len(), 1);

    fixture.reply(FIRST, "200 OK", &[], METADATA);
    advance_clock(VAGUE_TTL).await;
    let full = ask(&service, &fixture, false).await.unwrap();
    assert_eq!(full.timezone.as_deref(), Some("America/Chicago"));
    advance_clock(GEOIP_TTL - Duration::from_secs(60)).await;
    assert_eq!(ask(&service, &fixture, false).await.unwrap(), full);
    assert_eq!(fixture.requests().len(), 2);
    advance_clock(Duration::from_secs(60)).await;
    ask(&service, &fixture, false).await.unwrap();
    assert_eq!(fixture.requests().len(), 3);
}

#[tokio::test]
async fn a_refresh_that_learns_less_keeps_what_is_known_of_the_same_country() {
    let fixture = both().await;
    let service = lookup();
    let full = ask(&service, &fixture, false).await.unwrap();
    fixture.reply(FIRST, "503 Service Unavailable", &[], "");
    fixture.reply(SECOND, "200 OK", &[], GEOJS_COUNTRY);
    assert_eq!(ask(&service, &fixture, true).await.unwrap(), full);

    let moved = GEOJS_COUNTRY.replace(r#""country_code":"US""#, r#""country_code":"CA""#);
    fixture.reply(SECOND, "200 OK", &[], &moved);
    let moved = ask(&service, &fixture, true).await.unwrap();
    assert_eq!(moved.country_code.as_deref(), Some("CA"));
    assert_eq!(moved.timezone, None);
    assert_eq!(ask(&service, &fixture, false).await.unwrap(), moved);
}

#[tokio::test]
async fn an_ipv6_exit_is_asked_about_in_the_same_way() {
    let fixture = both().await;
    fixture.reply(FIRST, "503 Service Unavailable", &[], "");
    let body = GEOJS.replace("203.0.113.7", "2001:db8::7");
    fixture.reply(SECOND, "200 OK", &[], &body);
    let ip = "2001:db8::7".parse().unwrap();
    let location = lookup()
        .location_for_ip(&fixture.proxy(), ip, false)
        .await
        .unwrap();
    assert_eq!(location.ip, ip);
    let requests = fixture.requests();
    assert!(requests[0].path.starts_with("/2001:db8::7?fields="));
    assert_eq!(requests[1].path, "/v1/ip/geo/2001:db8::7.json");
}

#[tokio::test]
async fn both_providers_are_reached_only_through_the_account_s_proxy() {
    let socks = MockSocks::with_credentials("account", "private-password").await;
    socks.reply(SECOND, 80, SocksReply::Http(GEOJS.into()));
    let ip = "203.0.113.7".parse().unwrap();
    let location = lookup()
        .location_for_ip(&socks.proxy(), ip, false)
        .await
        .unwrap();
    assert_eq!(location.source, SECOND);
    let connects = socks.connects();
    assert_eq!(connects.len(), 2);
    for (connect, host) in connects.iter().zip([FIRST, SECOND]) {
        assert_eq!((connect.host.as_str(), connect.port), (host, 80));
        assert!(connect.is_domain);
    }

    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = Url::parse(&format!("http://{}/", origin.local_addr().unwrap())).unwrap();
    let service = service().with_fallback_endpoint(endpoint).unwrap();
    let refusing = MockSocks::start().await;
    assert!(matches!(
        service.location_for_ip(&refusing.proxy(), ip, false).await,
        Err(GeolocationError::Request(_))
    ));
    assert_eq!(refusing.connects().len(), 2);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), origin.accept())
            .await
            .is_err()
    );
}

#[test]
fn a_second_provider_s_address_is_checked_like_the_others() {
    for endpoint in [
        "ftp://second.cm-test.invalid/",
        "http://someone@second.cm-test.invalid/",
        "http://second.cm-test.invalid/?key=1",
        "http://second.cm-test.invalid/#part",
    ] {
        assert!(matches!(
            service().with_fallback_endpoint(Url::parse(endpoint).unwrap()),
            Err(GeolocationError::InvalidEndpoint)
        ));
    }
}

#[test]
fn geojs_answers_are_read_as_they_come_and_checked_like_the_others() {
    let location = parse::geojs(GEOJS.as_bytes(), "get.geojs.io").unwrap();
    assert_eq!(location.ip.to_string(), "203.0.113.7");
    assert_eq!((location.latitude, location.longitude), (37.8637, -122.276));
    assert_eq!(location.city.as_deref(), Some("Berkeley"));
    assert_eq!(location.region.as_deref(), Some("California"));
    assert_eq!(location.country, "United States");
    assert_eq!(location.country_code.as_deref(), Some("US"));
    assert_eq!(location.timezone.as_deref(), Some("America/Los_Angeles"));
    assert_eq!(location.source, "get.geojs.io");
    for bad in [
        GEOJS.replace("\"37.8637\"", "\"91\""),
        GEOJS.replace("\"37.8637\"", "\"NaN\""),
        GEOJS.replace("\"37.8637\"", "\"\""),
        GEOJS.replace("\"37.8637\"", "37.8637"),
        GEOJS.replace("\"-122.276\"", "\"nil\""),
        GEOJS.replace("203.0.113.7", "not an address"),
        GEOJS.replace("\"US\"", "\"U1\""),
        GEOJS.replace("United States", ""),
        GEOJS.replace("Berkeley", "Bad\\nCity"),
        "{}".into(),
        "not json".into(),
    ] {
        assert!(
            matches!(
                parse::geojs(bad.as_bytes(), "get.geojs.io"),
                Err(GeolocationError::InvalidResponse)
            ),
            "{bad}"
        );
    }
}

#[test]
fn geojs_knows_no_time_zone_where_it_knows_only_the_country() {
    let location = parse::geojs(GEOJS_COUNTRY.as_bytes(), "get.geojs.io").unwrap();
    assert_eq!(location.country_code.as_deref(), Some("US"));
    assert_eq!(location.timezone, None);
    assert!(matches!(
        parse::geojs(GEOJS_NOWHERE.as_bytes(), "get.geojs.io"),
        Err(GeolocationError::ServiceRejected)
    ));
}
