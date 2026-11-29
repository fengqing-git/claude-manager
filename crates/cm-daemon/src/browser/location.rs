use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use cm_instance::{ExitIpError, ExitIpService, GeolocationError, GeolocationService};
use cm_netstack::ProxyConfig;

// GeoIP describes an approximate exit region, not measured GPS accuracy.
const PROXY_ACCURACY_METERS: f64 = 100_000.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BrowserLocation {
    pub(crate) latitude: f64,
    pub(crate) longitude: f64,
    pub(crate) accuracy: f64,
}

impl BrowserLocation {
    pub(crate) fn new(latitude: f64, longitude: f64, accuracy: f64) -> Result<Self, LocationError> {
        let location = Self {
            latitude,
            longitude,
            accuracy,
        };
        location.validate()?;
        Ok(location)
    }

    pub(crate) fn validate(&self) -> Result<(), LocationError> {
        if !self.latitude.is_finite()
            || !self.longitude.is_finite()
            || !self.accuracy.is_finite()
            || !(-90.0..=90.0).contains(&self.latitude)
            || !(-180.0..=180.0).contains(&self.longitude)
            || self.accuracy <= 0.0
        {
            return Err(LocationError::InvalidCoordinates);
        }
        Ok(())
    }
}

#[derive(thiserror::Error)]
pub(crate) enum LocationError {
    #[error("the current proxy exit could not be confirmed")]
    Exit(#[source] ExitIpError),
    #[error("the current proxy exit is not a public address")]
    NonPublicExit,
    #[error("the current proxy exit location could not be determined")]
    Geolocation(#[source] GeolocationError),
    #[error("the location does not match the confirmed proxy exit")]
    ExitMismatch,
    #[error("the browser location contains invalid coordinates or accuracy")]
    InvalidCoordinates,
}

impl fmt::Debug for LocationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sources stay available through Error::source without leaking request URLs in logs.
        fmt::Display::fmt(self, formatter)
    }
}

pub(crate) async fn resolve(
    proxy: &ProxyConfig,
    exit: &ExitIpService,
    geolocation: &GeolocationService,
) -> Result<BrowserLocation, LocationError> {
    let found = cm_instance::check_exit_ip_with(proxy, exit)
        .await
        .map_err(LocationError::Exit)?;
    if !public_exit(found.ip) {
        return Err(LocationError::NonPublicExit);
    }
    let place = geolocation
        .location_for_ip(proxy, found.ip, false)
        .await
        .map_err(LocationError::Geolocation)?;
    if place.ip != found.ip || !public_exit(place.ip) {
        return Err(LocationError::ExitMismatch);
    }
    BrowserLocation::new(place.latitude, place.longitude, PROXY_ACCURACY_METERS)
}

fn public_exit(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && a != 0
        && a < 224
        && !(a == 100 && (64..=127).contains(&b))
        && !(a == 192 && b == 0 && c == 0)
        && !(a == 192 && b == 88 && c == 99)
        && !(a == 198 && matches!(b, 18 | 19))
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let [first, second, ..] = ip.segments();
    first & 0xe000 == 0x2000
        && !(first == 0x2001 && (second & 0xfe00 == 0 || second == 0x0db8))
        && first != 0x2002
        && !(first == 0x3fff && second & 0xf000 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_instance::testing::{MockSocks, SocksReply};
    use std::error::Error;
    use std::time::Duration;
    use url::Url;

    fn services() -> (ExitIpService, GeolocationService) {
        let exit = ExitIpService {
            trace_url: Url::parse("http://trace.cm-test.invalid/").unwrap(),
            fallback_url: Url::parse("http://ip.cm-test.invalid/").unwrap(),
            second_fallback_url: Url::parse("http://checkip.cm-test.invalid/").unwrap(),
        };
        let geolocation = GeolocationService::with_endpoints(
            Url::parse("http://places.cm-test.invalid/").unwrap(),
            Url::parse("http://geo.cm-test.invalid/").unwrap(),
        )
        .unwrap()
        .with_exit_ip_service(exit.clone());
        (exit, geolocation)
    }

    fn replies(socks: &MockSocks, ip: &str, latitude: f64, longitude: f64) {
        socks.reply(
            "trace.cm-test.invalid",
            80,
            SocksReply::Http(format!("ip={ip}\nloc=US\n")),
        );
        socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(format!(
            r#"{{"success":true,"ip":"{ip}","latitude":{latitude},"longitude":{longitude},"country":"United States"}}"#)));
    }

    async fn advance_clock() {
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(2)).await;
        tokio::time::resume();
    }

    #[test]
    fn coordinates_and_accuracy_must_be_finite_and_bounded() {
        assert!(BrowserLocation::new(-90.0, 180.0, PROXY_ACCURACY_METERS).is_ok());
        for (latitude, longitude, accuracy) in [
            (f64::NAN, 0.0, 1.0),
            (0.0, f64::INFINITY, 1.0),
            (90.1, 0.0, 1.0),
            (0.0, -180.1, 1.0),
            (0.0, 0.0, f64::NAN),
            (0.0, 0.0, f64::INFINITY),
            (0.0, 0.0, 0.0),
            (0.0, 0.0, -1.0),
        ] {
            assert!(BrowserLocation::new(latitude, longitude, accuracy).is_err());
        }
    }

    #[test]
    fn only_public_unicast_exits_are_accepted() {
        for ip in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700::1111",
            "2001:4860:4860::8888",
        ] {
            assert!(public_exit(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.1",
            "192.168.1.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "::",
            "::1",
            "::ffff:8.8.8.8",
            "fc00::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "2001:2::1",
            "2002:0808:0808::1",
            "3fff::1",
        ] {
            assert!(!public_exit(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn separate_account_proxies_produce_their_own_locations() {
        let first = MockSocks::with_credentials("first", "first-password").await;
        let second = MockSocks::with_credentials("second", "second-password").await;
        replies(&first, "1.1.1.1", 25.03, 121.56);
        replies(&second, "8.8.8.8", 40.71, -74.0);
        let (exit, service) = services();
        assert_eq!(
            resolve(&first.proxy(), &exit, &service).await.unwrap(),
            BrowserLocation::new(25.03, 121.56, 100_000.0).unwrap()
        );
        advance_clock().await;
        assert_eq!(
            resolve(&second.proxy(), &exit, &service).await.unwrap(),
            BrowserLocation::new(40.71, -74.0, 100_000.0).unwrap()
        );
        for proxy in [&first, &second] {
            assert_eq!(proxy.connects().len(), 3);
            assert!(proxy.connects().iter().all(|request| {
                request.is_domain
                    && request.port == 80
                    && ["trace.cm-test.invalid", "geo.cm-test.invalid"]
                        .contains(&request.host.as_str())
            }));
            assert_eq!(proxy.auth_failures(), 0);
        }
    }

    #[tokio::test]
    async fn fresh_exit_check_ignores_the_service_cached_exit() {
        let proxy = MockSocks::start().await;
        let (exit, service) = services();
        replies(&proxy, "1.1.1.1", 25.03, 121.56);
        assert_eq!(
            service
                .locate_exit(&proxy.proxy())
                .await
                .unwrap()
                .ip
                .to_string(),
            "1.1.1.1"
        );
        replies(&proxy, "8.8.8.8", 40.71, -74.0);
        advance_clock().await;
        let found = resolve(&proxy.proxy(), &exit, &service).await.unwrap();
        assert_eq!(
            (found.latitude, found.longitude, found.accuracy),
            (40.71, -74.0, 100_000.0)
        );
        assert_eq!(
            proxy
                .connects()
                .iter()
                .filter(|request| request.host == "trace.cm-test.invalid")
                .count(),
            4
        );
    }

    #[tokio::test]
    async fn failed_fresh_exit_never_falls_back_to_cached_coordinates() {
        let proxy = MockSocks::start().await;
        let (exit, service) = services();
        replies(&proxy, "1.1.1.1", 25.03, 121.56);
        resolve(&proxy.proxy(), &exit, &service).await.unwrap();
        proxy.reply("trace.cm-test.invalid", 80, SocksReply::Refuse(5));
        let error = resolve(&proxy.proxy(), &exit, &service).await.unwrap_err();
        assert!(matches!(error, LocationError::Exit(_)));
        assert!(error.source().is_some());
        assert_eq!(
            proxy
                .connects()
                .iter()
                .filter(|request| request.host == "geo.cm-test.invalid")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn nonpublic_exit_is_rejected_before_location_lookup() {
        let proxy = MockSocks::start().await;
        let (exit, service) = services();
        replies(&proxy, "127.0.0.1", 0.0, 0.0);
        assert!(matches!(
            resolve(&proxy.proxy(), &exit, &service).await,
            Err(LocationError::NonPublicExit)
        ));
        assert!(
            proxy
                .connects()
                .iter()
                .all(|request| request.host == "trace.cm-test.invalid")
        );
    }

    #[tokio::test]
    async fn mismatched_or_invalid_provider_coordinates_are_rejected() {
        for body in [
            r#"{"success":true,"ip":"8.8.8.8","latitude":25.03,"longitude":121.56,"country":"US"}"#,
            r#"{"success":true,"ip":"1.1.1.1","latitude":91,"longitude":121.56,"country":"US"}"#,
        ] {
            let proxy = MockSocks::start().await;
            let (exit, service) = services();
            replies(&proxy, "1.1.1.1", 25.03, 121.56);
            proxy.reply("geo.cm-test.invalid", 80, SocksReply::Http(body.into()));
            let error = resolve(&proxy.proxy(), &exit, &service).await.unwrap_err();
            assert!(matches!(
                error,
                LocationError::Geolocation(GeolocationError::InvalidResponse)
            ));
            assert!(error.source().is_some());
        }
    }

    #[test]
    fn displayed_errors_do_not_include_provider_urls_or_credentials() {
        let url = Url::parse("http://private-user:private-password@private.invalid/?private-query")
            .unwrap();
        let request = reqwest::Client::new()
            .get(url)
            .header("invalid\nheader", "value")
            .build()
            .unwrap_err();
        let error = LocationError::Exit(ExitIpError::Request(request));
        let displayed = format!("{error} {error:?}");
        for value in [
            "private-user",
            "private-password",
            "private.invalid",
            "private-query",
        ] {
            assert!(!displayed.contains(value));
        }
        assert!(error.source().is_some());
    }
}
