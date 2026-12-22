use super::*;

pub(super) const METADATA: &str = r#"{"success":true,"ip":"203.0.113.7","latitude":41.8781,"longitude":-87.6298,"city":"Chicago","region":"Illinois","country":"United States","country_code":"us","timezone":{"id":"america/chicago"}}"#;

#[test]
fn metadata_preserves_the_provider_and_canonicalizes_country_and_timezone() {
    let location = parse::exit(METADATA.as_bytes(), "ipwho.is").unwrap();
    assert_eq!(location.country_code.as_deref(), Some("US"));
    assert_eq!(location.timezone.as_deref(), Some("America/Chicago"));
    assert_eq!(location.city.as_deref(), Some("Chicago"));
    assert_eq!(location.region.as_deref(), Some("Illinois"));
    assert_eq!(location.source, "ipwho.is");
    let older = parse::exit(EXIT.as_bytes(), "provider.test").unwrap();
    assert!(older.country_code.is_none());
    assert!(older.timezone.is_none());
    assert_eq!(older.source, "provider.test");
}

#[test]
fn malformed_metadata_is_rejected_before_it_can_change_an_environment() {
    for body in [
        METADATA.replace("\"us\"", "\"USA\""),
        METADATA.replace("\"us\"", "\"1S\""),
        METADATA.replace("\"us\"", "\"臺灣\""),
        METADATA.replace("Chicago\",", "Bad\\nCity\","),
        METADATA.replace("Illinois", &"x".repeat(257)),
    ] {
        assert!(
            matches!(
                parse::exit(body.as_bytes(), "ipwho.is"),
                Err(GeolocationError::InvalidResponse)
            ),
            "{body}"
        );
    }
    for source in ["", "bad\nsource", &"s".repeat(257)] {
        assert!(parse::exit(METADATA.as_bytes(), source).is_err());
    }
}

#[test]
fn a_time_zone_nobody_knows_leaves_the_country_and_city() {
    for zone in [
        "Mars/Chicago",
        "../../etc/passwd",
        "",
        "Bad\\nZone",
        &"x".repeat(257),
    ] {
        let body = METADATA.replace("america/chicago", zone);
        let location = parse::exit(body.as_bytes(), "ipwho.is").unwrap();
        assert_eq!(location.timezone, None, "{zone}");
        assert_eq!(location.country_code.as_deref(), Some("US"), "{zone}");
        assert_eq!(location.city.as_deref(), Some("Chicago"), "{zone}");
    }
}

#[tokio::test]
async fn confirmed_ip_metadata_is_shared_with_gps_without_rechecking_the_exit() {
    let socks = MockSocks::start().await;
    trace(&socks, "203.0.113.7");
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(METADATA.into()));
    let lookup = service();
    let confirmed_ip = "203.0.113.7".parse().unwrap();
    let first = lookup
        .location_for_ip(&socks.proxy(), confirmed_ip, false)
        .await
        .unwrap();
    assert_eq!(socks.connects().len(), 1);
    assert_eq!(socks.connects()[0].host, "geo.cm-test.invalid");
    assert_eq!(lookup.locate_exit(&socks.proxy()).await.unwrap(), first);
    assert_eq!(socks.connects().len(), 3);
    assert_eq!(
        lookup
            .location_for_ip(&socks.proxy(), confirmed_ip, false)
            .await
            .unwrap(),
        first
    );
    assert_eq!(socks.connects().len(), 3);
}

#[tokio::test]
async fn explicit_refresh_replaces_the_cached_metadata_and_preserves_proxy_routing() {
    let socks = MockSocks::with_credentials("account", "private-password").await;
    let lookup = service();
    let ip = "203.0.113.7".parse().unwrap();
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(METADATA.into()));
    let first = lookup
        .location_for_ip(&socks.proxy(), ip, false)
        .await
        .unwrap();
    let changed = METADATA.replace("Chicago", "Updated City");
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(changed));
    assert_eq!(
        lookup
            .location_for_ip(&socks.proxy(), ip, false)
            .await
            .unwrap(),
        first
    );
    let updated = lookup
        .location_for_ip(&socks.proxy(), ip, true)
        .await
        .unwrap();
    assert_eq!(updated.city.as_deref(), Some("Updated City"));
    assert_eq!(
        lookup
            .location_for_ip(&socks.proxy(), ip, false)
            .await
            .unwrap(),
        updated
    );
    assert_eq!(socks.connects().len(), 2);
    assert!(
        socks
            .connects()
            .iter()
            .all(|request| request.is_domain && request.host == "geo.cm-test.invalid")
    );
}

#[tokio::test]
async fn refreshing_wrong_ip_does_not_replace_a_valid_cached_location() {
    let socks = MockSocks::start().await;
    let lookup = service();
    let ip = "203.0.113.7".parse().unwrap();
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(METADATA.into()));
    let first = lookup
        .location_for_ip(&socks.proxy(), ip, false)
        .await
        .unwrap();
    socks.reply(
        "geo.cm-test.invalid",
        80,
        SocksReply::Http(METADATA.replace("203.0.113.7", "198.51.100.9")),
    );
    assert!(matches!(
        lookup.location_for_ip(&socks.proxy(), ip, true).await,
        Err(GeolocationError::InvalidResponse)
    ));
    assert_eq!(
        lookup
            .location_for_ip(&socks.proxy(), ip, false)
            .await
            .unwrap(),
        first
    );
    assert_eq!(socks.connects().len(), 2);
}
