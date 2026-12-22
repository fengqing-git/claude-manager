//! Who says where an exit address is: ipwho.is, and GeoJS when that has no full answer. Both are
//! asked through the account proxy and told nothing but the address.

use std::net::IpAddr;
use std::time::Duration;

use cm_netstack::ProxyConfig;
use url::Url;

use super::{GeolocationError, GeolocationService, IpLocation, fetch, parse};

/// How long a provider that failed is left alone, unless it says so itself.
const REST: Duration = Duration::from_secs(60);
const MAX_REST: Duration = Duration::from_secs(60 * 60);

/// A provider, by the form of its answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Provider {
    IpWho,
    GeoJs,
}

/// Why a provider is left alone about one address for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rest {
    /// Asked last, when the other names no time zone either.
    Failed,
    /// It wants no more requests: asked only when the other says nothing at all.
    RateLimited,
}

impl GeolocationService {
    /// Asks one provider after the other until one names the time zone. Otherwise the answer
    /// that says the most counts, and without any the error of the first provider.
    pub(super) async fn ask_providers(
        &self,
        proxy: &ProxyConfig,
        ip: IpAddr,
    ) -> Result<IpLocation, GeolocationError> {
        let rest_of = |provider| self.shared.rests.get(&(ip, provider));
        let mut providers = vec![(Provider::IpWho, &self.exit_url)];
        providers.extend(self.fallback_url.iter().map(|url| (Provider::GeoJs, url)));
        providers.sort_by_key(|(provider, _)| rest_of(*provider).is_some());
        let mut known: Option<IpLocation> = None;
        let mut failure = GeolocationError::ServiceRejected;
        for (provider, endpoint) in providers {
            if known.is_some() && rest_of(provider) == Some(Rest::RateLimited) {
                break;
            }
            self.shared.pace.wait().await;
            match provider.ask(proxy, endpoint, ip).await {
                Ok(location) if location.timezone.is_some() => return Ok(location),
                Ok(location) => {
                    if known
                        .as_ref()
                        .is_none_or(|known| details(&location) > details(known))
                    {
                        known = Some(location);
                    }
                }
                Err(error) => {
                    let (rest, length) = Rest::after(&error);
                    self.shared.rests.keep((ip, provider), rest, length);
                    if provider == Provider::IpWho {
                        failure = error;
                    }
                }
            }
        }
        known.ok_or(failure)
    }
}

impl Provider {
    async fn ask(
        self,
        proxy: &ProxyConfig,
        endpoint: &Url,
        ip: IpAddr,
    ) -> Result<IpLocation, GeolocationError> {
        let source = endpoint
            .host_str()
            .ok_or(GeolocationError::InvalidEndpoint)?;
        let body = fetch(proxy, self.request(endpoint, ip)?).await?;
        let location = match self {
            Self::IpWho => parse::exit(&body, source),
            Self::GeoJs => parse::geojs(&body, source),
        }?;
        if location.ip != ip {
            return Err(GeolocationError::InvalidResponse);
        }
        Ok(location)
    }

    fn request(self, endpoint: &Url, ip: IpAddr) -> Result<Url, GeolocationError> {
        let mut url = endpoint.clone();
        let name = match self {
            Self::IpWho => ip.to_string(),
            Self::GeoJs => format!("{ip}.json"),
        };
        url.path_segments_mut()
            .map_err(|_| GeolocationError::InvalidEndpoint)?
            .pop_if_empty()
            .push(&name);
        if self == Self::IpWho {
            url.query_pairs_mut().append_pair(
                "fields",
                "ip,success,latitude,longitude,city,region,country,country_code,timezone.id",
            );
        }
        Ok(url)
    }
}

impl Rest {
    pub(super) fn after(error: &GeolocationError) -> (Self, Duration) {
        match error {
            GeolocationError::RateLimited {
                retry_after_seconds,
            } => {
                let wanted = retry_after_seconds.map_or(REST, Duration::from_secs);
                (Self::RateLimited, wanted.min(MAX_REST))
            }
            _ => (Self::Failed, REST),
        }
    }
}

/// What an answer says beside the name of the country, the most useful first.
fn details(location: &IpLocation) -> [bool; 3] {
    [&location.country_code, &location.region, &location.city].map(Option::is_some)
}
