//! Address and exit-IP locations, reached only through the account proxy.

mod parse;
mod providers;
mod shared;

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use cm_netstack::ProxyConfig;
use sha2::{Digest, Sha256};
use url::Url;

use self::providers::{Provider, Rest};
use self::shared::{Answer, Answers, Pace};

const MAX_BODY: usize = 64 * 1024;
const MAX_QUERY: usize = 256;
const MAX_RESULTS: usize = 5;
const SEARCH_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const EXIT_TTL: Duration = Duration::from_secs(60);
const GEOIP_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// For an answer without a time zone, so that a better one is asked for soon.
const VAGUE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
pub struct GeocodedPlace {
    pub latitude: f64,
    pub longitude: f64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IpLocation {
    pub ip: IpAddr,
    pub latitude: f64,
    pub longitude: f64,
    pub city: Option<String>,
    pub region: Option<String>,
    pub country: String,
    pub country_code: Option<String>,
    pub timezone: Option<String>,
    pub source: String,
}

#[derive(Debug, thiserror::Error)]
pub enum GeolocationError {
    #[error("enter an address of 1 to 256 characters without control characters")]
    InvalidQuery,
    #[error("the location service endpoint is invalid")]
    InvalidEndpoint,
    #[error("the account proxy configuration could not create a secure HTTP client")]
    ProxyConfiguration,
    #[error("the location request through the account proxy timed out")]
    Timeout,
    #[error("the location request through the account proxy failed")]
    Request(#[source] reqwest::Error),
    #[error("the location service rate limit was reached; try again later")]
    RateLimited { retry_after_seconds: Option<u64> },
    #[error("the location service answered HTTP {0}")]
    Status(u16),
    #[error("the location service response exceeds 64 KiB")]
    TooLarge,
    #[error("the location service returned invalid location data")]
    InvalidResponse,
    #[error("the location service could not locate the proxy exit IP")]
    ServiceRejected,
    #[error("the public exit address could not be confirmed through the account proxy")]
    ExitLookup,
}

/// Clones share bounded caches and at most one new request per second.
/// Exit checks expire after 60 seconds; geocodes and IP metadata after 24 hours, but metadata
/// without a time zone after 60 seconds.
#[derive(Clone)]
pub struct GeolocationService {
    search_url: Url,
    exit_url: Url,
    fallback_url: Option<Url>,
    census_url: Option<Url>,
    exit_ip_service: crate::ExitIpService,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for GeolocationService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GeolocationService")
            .finish_non_exhaustive()
    }
}

/// While someone is asked, only those wait who want the same answer through the same proxy.
#[derive(Default)]
struct Shared {
    pace: Pace,
    places: Answers<([u8; 32], String), Vec<GeocodedPlace>>,
    exits: Answers<[u8; 32], IpAddr>,
    locations: Answers<IpAddr, IpLocation>,
    rests: Answers<(IpAddr, Provider), Rest>,
}

impl Default for GeolocationService {
    fn default() -> Self {
        Self {
            search_url: Url::parse("https://photon.komoot.io/api/").expect("constant URL is valid"),
            exit_url: Url::parse("https://ipwho.is/").expect("constant URL is valid"),
            fallback_url: Some(
                Url::parse("https://get.geojs.io/v1/ip/geo/").expect("constant URL is valid"),
            ),
            census_url: Some(
                Url::parse("https://geocoding.geo.census.gov/geocoder/locations/onelineaddress")
                    .expect("constant URL is valid"),
            ),
            exit_ip_service: crate::ExitIpService::default(),
            shared: Arc::default(),
        }
    }
}

impl GeolocationService {
    /// Other endpoints support local fixtures or privately hosted providers.
    pub fn with_endpoints(search_url: Url, exit_url: Url) -> Result<Self, GeolocationError> {
        validate_endpoint(&search_url)?;
        validate_endpoint(&exit_url)?;
        Ok(Self {
            search_url,
            exit_url,
            fallback_url: None,
            census_url: None,
            exit_ip_service: crate::ExitIpService::default(),
            shared: Arc::default(),
        })
    }

    pub fn with_exit_ip_service(mut self, service: crate::ExitIpService) -> Self {
        self.exit_ip_service = service;
        self.shared = Arc::default();
        self
    }

    /// Who is asked, in the way of GeoJS, when the first provider has no full answer.
    pub fn with_fallback_endpoint(mut self, endpoint: Url) -> Result<Self, GeolocationError> {
        validate_endpoint(&endpoint)?;
        self.fallback_url = Some(endpoint);
        self.shared = Arc::default();
        Ok(self)
    }

    pub fn with_census_endpoint(mut self, endpoint: Url) -> Result<Self, GeolocationError> {
        validate_endpoint(&endpoint)?;
        self.census_url = Some(endpoint);
        self.shared = Arc::default();
        Ok(self)
    }

    pub async fn search(
        &self,
        proxy: &ProxyConfig,
        query: &str,
    ) -> Result<Vec<GeocodedPlace>, GeolocationError> {
        self.search_keyed(proxy, proxy_cache_key(proxy), query)
            .await
    }

    /// [`GeolocationService::search`] with answers cached under `cache_key`, for a proxy
    /// reached through a local relay whose address and credentials change with every launch.
    pub async fn search_keyed(
        &self,
        proxy: &ProxyConfig,
        cache_key: [u8; 32],
        query: &str,
    ) -> Result<Vec<GeocodedPlace>, GeolocationError> {
        if query.chars().any(char::is_control) {
            return Err(GeolocationError::InvalidQuery);
        }
        let query = query.trim();
        if query.is_empty() || query.chars().count() > MAX_QUERY {
            return Err(GeolocationError::InvalidQuery);
        }
        let mut url = self.search_url.clone();
        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("limit", &MAX_RESULTS.to_string());
        let key = (cache_key, query.to_owned());
        let turn = match self.shared.places.find(key, cache_key, false).await {
            Answer::Kept(places) => return Ok(places),
            Answer::Wanted(turn) => turn,
        };
        self.shared.pace.wait().await;
        let photon = fetch(proxy, url)
            .await
            .and_then(|body| parse::places(&body));
        let places = if let Some(url) = self.census_url.as_ref().filter(|_| is_us_address(query)) {
            let mut url = url.clone();
            url.query_pairs_mut()
                .append_pair("address", query)
                .append_pair("benchmark", "Public_AR_Current")
                .append_pair("format", "json");
            self.shared.pace.wait().await;
            match fetch(proxy, url)
                .await
                .and_then(|body| parse::census(&body))
            {
                Ok(places) if !places.is_empty() => places,
                _ => photon?,
            }
        } else {
            photon?
        };
        Ok(turn.keep(places, SEARCH_TTL))
    }

    /// Confirms the current proxy exit, then geolocates that explicit address.
    pub async fn locate_exit(&self, proxy: &ProxyConfig) -> Result<IpLocation, GeolocationError> {
        self.locate_exit_keyed(proxy, proxy_cache_key(proxy)).await
    }

    /// [`GeolocationService::locate_exit`] with the exit cached under `cache_key`; see
    /// [`GeolocationService::search_keyed`].
    pub async fn locate_exit_keyed(
        &self,
        proxy: &ProxyConfig,
        cache_key: [u8; 32],
    ) -> Result<IpLocation, GeolocationError> {
        let ip = match self.shared.exits.find(cache_key, cache_key, false).await {
            Answer::Kept(ip) => ip,
            Answer::Wanted(turn) => {
                self.shared.pace.wait().await;
                let found = crate::check_exit_ip_with(proxy, &self.exit_ip_service)
                    .await
                    .map_err(|_| GeolocationError::ExitLookup)?;
                turn.keep(found.ip, EXIT_TTL)
            }
        };
        self.location_for_ip(proxy, ip, false).await
    }

    /// Looks up an already confirmed exit through its proxy. Explicit refreshes bypass
    /// only the metadata cache; scheduled exit checks retain the daily provider cache.
    pub async fn location_for_ip(
        &self,
        proxy: &ProxyConfig,
        confirmed_ip: IpAddr,
        refresh: bool,
    ) -> Result<IpLocation, GeolocationError> {
        let through = proxy_cache_key(proxy);
        let locations = &self.shared.locations;
        let turn = match locations.find(confirmed_ip, through, refresh).await {
            Answer::Kept(location) => return Ok(location),
            Answer::Wanted(turn) => turn,
        };
        let location = self.ask_providers(proxy, confirmed_ip).await?;
        if location.timezone.is_some() {
            return Ok(turn.keep(location, GEOIP_TTL));
        }
        match turn.kept() {
            // A refresh that learns less of the same country takes nothing away.
            Some(known)
                if known.timezone.is_some() && known.country_code == location.country_code =>
            {
                Ok(known)
            }
            _ => Ok(turn.keep(location, VAGUE_TTL)),
        }
    }
}

fn validate_endpoint(url: &Url) -> Result<(), GeolocationError> {
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        Err(GeolocationError::InvalidEndpoint)
    } else {
        Ok(())
    }
}

fn is_us_address(query: &str) -> bool {
    let parts: Vec<_> = query
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|part| !part.is_empty())
        .collect();
    let Some(house) = parts.first() else {
        return false;
    };
    if !house.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return false;
    }
    parts.windows(2).any(|pair| {
        let state = pair[0].to_ascii_uppercase();
        let zip = pair[1];
        "AL AK AZ AR CA CO CT DE DC FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY AS GU MP PR VI"
            .split_whitespace().any(|code| code == state)
            && (zip.len() == 5 || zip.len() == 10 && zip.as_bytes()[5] == b'-')
            && zip.bytes().enumerate().all(|(index, byte)| byte.is_ascii_digit() || index == 5 && byte == b'-')
    })
}

/// What a SOCKS5 server's cached answers are filed under: its address and credentials.
pub fn proxy_cache_key(proxy: &ProxyConfig) -> [u8; 32] {
    let mut digest = Sha256::new();
    let auth = proxy.auth.as_ref();
    for part in [
        proxy.host.as_bytes(),
        &proxy.port.to_be_bytes(),
        auth.map_or(&[][..], |auth| auth.username.as_bytes()),
        auth.map_or(&[][..], |auth| auth.password.as_bytes()),
    ] {
        digest.update(part.len().to_be_bytes());
        digest.update(part);
    }
    digest.update([u8::from(auth.is_some())]);
    digest.finalize().into()
}

async fn fetch(proxy: &ProxyConfig, url: Url) -> Result<Vec<u8>, GeolocationError> {
    let client = crate::exit_ip::client(proxy).map_err(|_| GeolocationError::ProxyConfiguration)?;
    let mut response = client.get(url).send().await.map_err(request_error)?;
    if response.status().as_u16() == 429 {
        let retry_after_seconds = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok());
        return Err(GeolocationError::RateLimited {
            retry_after_seconds,
        });
    }
    if !response.status().is_success() {
        return Err(GeolocationError::Status(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY as u64)
    {
        return Err(GeolocationError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if chunk.len() > MAX_BODY - body.len() {
            return Err(GeolocationError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn request_error(error: reqwest::Error) -> GeolocationError {
    if error.is_timeout() {
        GeolocationError::Timeout
    } else {
        GeolocationError::Request(error.without_url())
    }
}

#[cfg(test)]
mod tests;
