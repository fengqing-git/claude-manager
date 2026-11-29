//! The public address a proxy exits from, asked from the Mac through that
//! proxy with `socks5h` (names resolved by the proxy).
//!
//! Three independent services are asked in turn: Cloudflare's trace (address and
//! country), then ipify and Amazon's checkip (address only). A proxy failure is
//! told apart from all of them failing ([`ExitIpError::ServiceUnavailable`]).
//!
//! TLS trusts only Mozilla's roots compiled into the program: the macOS
//! verifier may fetch certificate status on its own, outside the proxy.

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

use cm_netstack::{ConnectError, ProxyConfig, Socks5};
use url::Url;

/// Outbound requests identify the project only, never the user.
const USER_AGENT: &str = "claude-manager-dev";
const TRACE_URL: &str = "https://www.cloudflare.com/cdn-cgi/trace";
const FALLBACK_URL: &str = "https://api.ipify.org";
const SECOND_FALLBACK_URL: &str = "https://checkip.amazonaws.com";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitIp {
    pub ip: IpAddr,
    /// ISO 3166 country code, when the service reports one.
    pub country: Option<String>,
    /// Time for the whole request through the proxy.
    pub latency: Duration,
    pub source: ExitIpSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitIpSource {
    CloudflareTrace,
    Ipify,
    AmazonCheckIp,
}

impl fmt::Display for ExitIpSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CloudflareTrace => "Cloudflare trace",
            Self::Ipify => "ipify",
            Self::AmazonCheckIp => "Amazon checkip",
        })
    }
}

/// Where the address is looked up, asked in this order. Tests point these at local services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitIpService {
    /// Answers `key=value` lines with `ip=` and `loc=`.
    pub trace_url: Url,
    /// Answers the bare address.
    pub fallback_url: Url,
    /// Answers the bare address too, from an unrelated provider.
    pub second_fallback_url: Url,
}

impl Default for ExitIpService {
    fn default() -> Self {
        Self {
            trace_url: Url::parse(TRACE_URL).expect("constant URL is valid"),
            fallback_url: Url::parse(FALLBACK_URL).expect("constant URL is valid"),
            second_fallback_url: Url::parse(SECOND_FALLBACK_URL).expect("constant URL is valid"),
        }
    }
}

impl ExitIpService {
    fn services(&self) -> [(ExitIpSource, &Url); 3] {
        [
            (ExitIpSource::CloudflareTrace, &self.trace_url),
            (ExitIpSource::Ipify, &self.fallback_url),
            (ExitIpSource::AmazonCheckIp, &self.second_fallback_url),
        ]
    }
}

/// Why each address service failed, in the order they were asked.
#[derive(Debug)]
pub struct ServiceFailures(pub Vec<(ExitIpSource, ExitIpError)>);

impl fmt::Display for ServiceFailures {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (source, error)) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            write!(formatter, "{source}: {}", crate::error::chain(error))?;
        }
        Ok(())
    }
}

impl std::error::Error for ServiceFailures {}

#[derive(Debug, thiserror::Error)]
pub enum ExitIpError {
    /// The proxy itself refused or failed: unreachable, credentials, rules, timeouts.
    #[error("the proxy could not connect to the address service")]
    Proxy(#[source] ConnectError),
    /// The proxy works (it connected to the first service), but no service gave an
    /// address through it: the services are down, blocked or answered nonsense.
    #[error("no address service answered through the proxy")]
    ServiceUnavailable(#[source] ServiceFailures),
    #[error("invalid proxy host")]
    ProxyHost(#[source] url::ParseError),
    #[error("the proxy port or credentials cannot be put in a proxy URL")]
    ProxyUrl,
    #[error("the address service URL has no host or port")]
    ServiceUrl,
    #[error("cannot build the HTTP client")]
    Client(#[source] reqwest::Error),
    #[error("request through the proxy failed")]
    Request(#[source] reqwest::Error),
    #[error("the service answered HTTP {0}")]
    Status(u16),
    #[error("the answer is larger than {MAX_BODY} bytes")]
    TooLarge,
    #[error("the answer is not text")]
    NotText(#[source] std::string::FromUtf8Error),
    #[error("the answer holds no address")]
    NoAddress,
    #[error("the answer is not an address")]
    InvalidAddress(#[source] std::net::AddrParseError),
}

/// Looks up the exit address with Cloudflare's trace, falling back to ipify, then
/// Amazon's checkip.
pub async fn check_exit_ip(proxy: &ProxyConfig) -> Result<ExitIp, ExitIpError> {
    check_exit_ip_with(proxy, &ExitIpService::default()).await
}

/// [`check_exit_ip`] against other services.
///
/// One plain CONNECT first tells proxy failures (unreachable, credentials,
/// refusals) apart from problems of the services, which reqwest reports only
/// as opaque errors. After that, any failure of a service (no answer, an
/// error status, an answer without an address) moves on to the next one.
pub async fn check_exit_ip_with(
    proxy: &ProxyConfig,
    service: &ExitIpService,
) -> Result<ExitIp, ExitIpError> {
    preflight(proxy, &service.trace_url).await?;
    let client = client(proxy)?;
    let mut failures = Vec::new();
    for (source, url) in service.services() {
        match ask(&client, source, url).await {
            Ok(found) => return Ok(found),
            Err(error) => {
                tracing::debug!(%source, error = %crate::error::chain(&error), "an address service failed");
                failures.push((source, error));
            }
        }
    }
    Err(ExitIpError::ServiceUnavailable(ServiceFailures(failures)))
}

async fn ask(
    client: &reqwest::Client,
    source: ExitIpSource,
    url: &Url,
) -> Result<ExitIp, ExitIpError> {
    let (body, latency) = fetch(client, url.clone()).await?;
    let (ip, country) = match source {
        ExitIpSource::CloudflareTrace => parse_trace(&body).ok_or(ExitIpError::NoAddress)?,
        ExitIpSource::Ipify | ExitIpSource::AmazonCheckIp => (
            body.trim().parse().map_err(ExitIpError::InvalidAddress)?,
            None,
        ),
    };
    Ok(ExitIp {
        ip,
        country,
        latency,
        source,
    })
}

async fn preflight(proxy: &ProxyConfig, url: &Url) -> Result<(), ExitIpError> {
    let host = url.host_str().ok_or(ExitIpError::ServiceUrl)?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().ok_or(ExitIpError::ServiceUrl)?;
    Socks5::new(proxy.clone())
        .connect_domain(host, port)
        .await
        .map(drop)
        .map_err(ExitIpError::Proxy)
}

/// A client that can only reach the network through `proxy`, trusting only
/// the bundled roots.
pub(crate) fn client(proxy: &ProxyConfig) -> Result<reqwest::Client, ExitIpError> {
    let proxy = reqwest::Proxy::all(proxy_url(proxy)?).map_err(ExitIpError::Client)?;
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .tls_certs_only(bundled_roots()?)
        .build()
        .map_err(ExitIpError::Client)
}

fn bundled_roots() -> Result<Vec<reqwest::Certificate>, ExitIpError> {
    webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .map(|der| reqwest::Certificate::from_der(der).map_err(ExitIpError::Client))
        .collect()
}

/// reqwest takes SOCKS credentials only inside the proxy URL, so the password
/// is copied into it (and into reqwest) for the duration of one check.
fn proxy_url(proxy: &ProxyConfig) -> Result<Url, ExitIpError> {
    let mut url = Url::parse("socks5h://proxy.invalid").expect("constant URL is valid");
    let host = match proxy.host.parse::<Ipv6Addr>() {
        Ok(ip) => format!("[{ip}]"),
        Err(_) => proxy.host.clone(),
    };
    url.set_host(Some(&host)).map_err(ExitIpError::ProxyHost)?;
    // These setters report failure without any detail.
    url.set_port(Some(proxy.port))
        .map_err(|()| ExitIpError::ProxyUrl)?;
    if let Some(auth) = &proxy.auth {
        url.set_username(&auth.username)
            .and_then(|()| url.set_password(Some(&auth.password)))
            .map_err(|()| ExitIpError::ProxyUrl)?;
    }
    Ok(url)
}

async fn fetch(client: &reqwest::Client, url: Url) -> Result<(String, Duration), ExitIpError> {
    let started = Instant::now();
    let mut response = client.get(url).send().await.map_err(ExitIpError::Request)?;
    if !response.status().is_success() {
        return Err(ExitIpError::Status(response.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(ExitIpError::Request)? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(ExitIpError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(body).map_err(ExitIpError::NotText)?;
    Ok((text, started.elapsed()))
}

/// `key=value` lines; `ip` is required, `loc` must look like a country code.
pub(crate) fn parse_trace(body: &str) -> Option<(IpAddr, Option<String>)> {
    let mut ip = None;
    let mut country = None;
    for line in body.lines() {
        match line.split_once('=') {
            Some(("ip", value)) => ip = value.trim().parse().ok(),
            Some(("loc", value)) => {
                let value = value.trim();
                if value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_uppercase()) {
                    country = Some(value.to_owned());
                }
            }
            _ => {}
        }
    }
    ip.map(|ip| (ip, country))
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroizing;

    use super::*;

    #[test]
    fn parses_the_cloudflare_trace() {
        let body = "fl=12f\nh=www.cloudflare.com\nip=203.0.113.7\nts=1.2\nloc=JP\nwarp=off\n";
        assert_eq!(
            parse_trace(body),
            Some(("203.0.113.7".parse().unwrap(), Some("JP".into())))
        );
        assert_eq!(
            parse_trace("ip=2001:db8::1\nloc=xx\n"),
            Some(("2001:db8::1".parse().unwrap(), None))
        );
        assert_eq!(parse_trace("loc=JP\nip=not-an-ip\n"), None);
    }

    #[tokio::test]
    async fn errors_never_show_the_proxy_password() {
        // Nothing listens on the discard port, so this fails without leaving the Mac.
        let proxy = ProxyConfig {
            host: "127.0.0.1".into(),
            port: 9,
            auth: Some(cm_netstack::ProxyAuth {
                username: "someone".into(),
                password: Zeroizing::new("hunter2-secret".into()),
            }),
        };
        let error = check_exit_ip(&proxy).await.unwrap_err();
        assert!(matches!(error, ExitIpError::Proxy(_)), "{error:?}");
        let text = format!("{error:?} {}", crate::error::chain(&error));
        assert!(!text.contains("hunter2-secret"), "{text}");
    }

    #[test]
    fn the_client_trusts_only_the_bundled_roots() {
        let roots = bundled_roots().unwrap();
        assert!(roots.len() > 100, "{} roots", roots.len());
        let proxy = ProxyConfig {
            host: "127.0.0.1".into(),
            port: 1080,
            auth: None,
        };
        client(&proxy).unwrap();
    }

    #[test]
    fn proxy_url_resolves_names_at_the_proxy_and_escapes_credentials() {
        let proxy = ProxyConfig {
            host: "proxy.example".into(),
            port: 1080,
            auth: Some(cm_netstack::ProxyAuth {
                username: "user@x".into(),
                password: Zeroizing::new("p:ss/w".into()),
            }),
        };
        let url = proxy_url(&proxy).unwrap();
        assert_eq!(url.scheme(), "socks5h");
        assert_eq!(url.host_str(), Some("proxy.example"));
        assert_eq!(url.port(), Some(1080));
        assert_eq!(url.username(), "user%40x");
        let ipv6 = ProxyConfig {
            host: "::1".into(),
            port: 9050,
            auth: None,
        };
        assert_eq!(proxy_url(&ipv6).unwrap().host_str(), Some("[::1]"));
    }
}
