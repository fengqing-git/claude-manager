//! Proxy settings as the network code needs them, checks through a proxy (or through the
//! proxy engine's local inbound in front of it), and what their failures mean to the user.

mod errors;
mod segments;

use std::num::NonZeroU16;

use cm_instance::{
    ConnectError, ExitIpService, GeolocationService, ProxyAuth, ProxyConfig, ProxyKind,
};
use cm_model::{Host, Proxy, ProxyCredentials};
use cm_netstack::Socks5;
use cm_proto::{ApiError, ProxyCheck, ProxyLocation};
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

pub(crate) use self::errors::{connect_error, relay_connect_error, relay_timeout};
pub(crate) use self::segments::locate_failure;
#[cfg(all(test, unix))]
pub(crate) use self::segments::locate_within;
use crate::proxy_core::Endpoint;

/// Where Claude Code's requests go.
const CLAUDE_HOST: &str = "api.anthropic.com";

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

/// How a check asks, and what is said of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Question<'a> {
    /// Names the proxy in errors.
    pub(crate) label: &'a str,
    /// Nothing is logged of where a hidden proxy exits or why it failed.
    pub(crate) is_hidden: bool,
    /// Asks where the exit address is even when that is known from earlier.
    pub(crate) is_anew: bool,
}

impl<'a> Question<'a> {
    /// The person's own test of a proxy that is not hidden.
    pub(crate) fn test(label: &'a str) -> Self {
        Self {
            label,
            is_hidden: false,
            is_anew: true,
        }
    }
}

/// Asks for the exit address through `endpoint`: a SOCKS5 proxy server, or the proxy
/// engine's inbound, through which every failure is the node's.
pub(crate) async fn check_through(
    endpoint: &Endpoint,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    question: Question<'_>,
) -> Result<ProxyCheck, ApiError> {
    let kind = endpoint.kind();
    checked(&endpoint.config, kind, service, geolocation, question).await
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
    let question = Question::test(label);
    checked(config, ProxyKind::Server, service, geolocation, question).await
}

/// [`check`] for a hidden proxy: a failure is logged without its causes, the error never
/// shows the proxy's address or user name, whatever produced its text, and the exit address
/// is answered as an opaque token (it is most often the proxy's own address).
pub(crate) async fn check_hidden(
    config: &ProxyConfig,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    question: Question<'_>,
) -> Result<ProxyCheck, ApiError> {
    let question = Question {
        is_hidden: true,
        ..question
    };
    let mut check = checked(config, ProxyKind::Server, service, geolocation, question)
        .await
        .map_err(|error| crate::hidden_proxy::scrub(error, config))?;
    check.exit_ip = match check.exit_ip.parse() {
        Ok(ip) => crate::hidden_proxy::exit_token(config, ip),
        Err(_) => String::new(),
    };
    Ok(check)
}

/// Whether the proxy server at `config` connects, when nobody says through it where it exits:
/// some let only a few sites through. Asks for the one that Claude Code needs; a refusal is an
/// answer too.
pub(crate) async fn is_server_up(config: &ProxyConfig) -> bool {
    let server = Socks5::new(config.clone());
    match server.connect_domain(CLAUDE_HOST, 443).await {
        Ok(_) => true,
        Err(error) => matches!(error, ConnectError::Reply(_)) && !error.is_proxy_fault(),
    }
}

async fn checked(
    config: &ProxyConfig,
    kind: ProxyKind,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    question: Question<'_>,
) -> Result<ProxyCheck, ApiError> {
    let Question {
        label,
        is_hidden,
        is_anew,
    } = question;
    match cm_instance::check_exit_ip_with(config, service).await {
        Ok(found) => {
            let latency_ms = u32::try_from(found.latency.as_millis()).unwrap_or(u32::MAX);
            let location = geolocation
                .location_for_ip(config, found.ip, is_anew)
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
            if is_hidden {
                tracing::info!(latency_ms, "checked a proxy");
            } else {
                tracing::info!(latency_ms, country = ?found.country, "checked a proxy");
            }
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
mod segment_tests;
#[cfg(test)]
mod tests;
