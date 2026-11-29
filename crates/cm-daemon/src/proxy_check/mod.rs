//! Proxy settings as the network code needs them, checks through a proxy (or through the
//! proxy engine's local inbound in front of it), and what their failures mean to the user.

mod errors;

use std::num::NonZeroU16;

use cm_instance::{ExitIpService, GeolocationService, ProxyAuth, ProxyConfig, ProxyKind};
use cm_model::{Host, Proxy, ProxyCredentials};
use cm_proto::{ApiError, ProxyCheck, ProxyLocation};
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

pub(crate) use self::errors::{connect_error, relay_connect_error, relay_timeout};
use crate::proxy_core::Endpoint;

/// The settings the SOCKS5 client uses. The password is copied into memory that is wiped.
pub(crate) fn config(proxy: &Proxy, credentials: Option<&ProxyCredentials>) -> ProxyConfig {
    draft_config(&proxy.host, proxy.port, credentials)
}

pub(crate) fn draft_config(
    host: &Host,
    port: NonZeroU16,
    credentials: Option<&ProxyCredentials>,
) -> ProxyConfig {
    ProxyConfig {
        host: host.to_string(),
        port: port.get(),
        auth: credentials.map(|credentials| ProxyAuth {
            username: credentials.username.clone(),
            password: Zeroizing::new(credentials.password.expose_secret().to_owned()),
        }),
    }
}

/// Asks for the exit address through `endpoint`: a SOCKS5 proxy server, or the proxy
/// engine's inbound, through which every failure is the node's. `label` names the proxy in
/// errors.
pub(crate) async fn check_through(
    endpoint: &Endpoint,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    label: &str,
) -> Result<ProxyCheck, ApiError> {
    checked(
        &endpoint.config,
        endpoint.kind(),
        service,
        geolocation,
        label,
        false,
    )
    .await
}

/// Asks for the exit address through `config`, a SOCKS5 proxy server. `label` names the
/// proxy in errors.
#[cfg(test)]
pub(crate) async fn check(
    config: &ProxyConfig,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    label: &str,
) -> Result<ProxyCheck, ApiError> {
    checked(
        config,
        ProxyKind::Server,
        service,
        geolocation,
        label,
        false,
    )
    .await
}

/// [`check`] for a hidden proxy: a failure is logged without its causes, the error never
/// shows the proxy's address or user name, whatever produced its text, and the exit address
/// is answered as an opaque token (it is most often the proxy's own address).
pub(crate) async fn check_hidden(
    config: &ProxyConfig,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    label: &str,
) -> Result<ProxyCheck, ApiError> {
    let mut check = checked(config, ProxyKind::Server, service, geolocation, label, true)
        .await
        .map_err(|error| crate::hidden_proxy::scrub(error, config))?;
    check.exit_ip = match check.exit_ip.parse() {
        Ok(ip) => crate::hidden_proxy::exit_token(config, ip),
        Err(_) => String::new(),
    };
    Ok(check)
}

async fn checked(
    config: &ProxyConfig,
    kind: ProxyKind,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    label: &str,
    is_hidden: bool,
) -> Result<ProxyCheck, ApiError> {
    match cm_instance::check_exit_ip_with(config, service).await {
        Ok(found) => {
            let latency_ms = u32::try_from(found.latency.as_millis()).unwrap_or(u32::MAX);
            let location = geolocation
                .location_for_ip(config, found.ip, true)
                .await
                .ok()
                .map(|location| ProxyLocation {
                    country: location.country,
                    country_code: location.country_code,
                    region: location.region,
                    city: location.city,
                    timezone: location.timezone,
                    source: location.source,
                });
            tracing::info!(latency_ms, country = ?found.country, "checked a proxy");
            Ok(ProxyCheck {
                exit_ip: found.ip.to_string(),
                country: found.country,
                latency_ms,
                location,
            })
        }
        Err(error) => Err(errors::exit_ip_error(error, kind, label, is_hidden)),
    }
}

#[cfg(test)]
mod tests;
