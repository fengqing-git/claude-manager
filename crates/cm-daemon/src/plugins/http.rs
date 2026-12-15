//! `http.fetch`: requests the daemon makes for a plugin, over `https` to the hosts it declared
//! only, verified against the bundled roots, through the system's proxy when one is set, and
//! straight to public addresses only when not.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_plugin_channel::ApiError;
use cm_plugin_channel::host::{HttpRequest, HttpResponse};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Url};
use tokio::time::Instant;

use super::address::{self, NotPublic};
use super::grant::normal_domain;

/// Most bytes of a request's body, and of a response's.
pub(crate) const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: usize = 5;
/// How long one client is used before the system's proxy settings are read again.
const CLIENT_LIFETIME: Duration = Duration::from_secs(60);

const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];
const FORBIDDEN_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
];

/// How names are turned into addresses.
#[derive(Clone)]
pub(crate) enum Lookup {
    System,
    #[cfg(test)]
    Fixed(Arc<std::collections::HashMap<String, Vec<IpAddr>>>),
}

impl Lookup {
    async fn addresses(&self, host: &str) -> std::io::Result<Vec<SocketAddr>> {
        match self {
            Self::System => Ok(tokio::net::lookup_host((host, 0)).await?.collect()),
            #[cfg(test)]
            Self::Fixed(table) => table
                .get(host)
                .map(|addresses| addresses.iter().map(|ip| SocketAddr::new(*ip, 0)).collect())
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such name")),
        }
    }
}

/// Whether requests go through a proxy.
#[derive(Clone)]
pub(crate) enum Route {
    /// The system's proxy when one is set, as for the app's own downloads.
    System,
    #[cfg(test)]
    Direct,
    #[cfg(test)]
    Proxy(String),
}

/// Resolves names for the plugin's client. A name the plugin declared is checked: it reaches
/// public addresses only. Other names are those of proxies, which are reached as they are.
struct Guard {
    domains: Arc<Vec<String>>,
    lookup: Lookup,
}

impl Resolve for Guard {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let declared = normal_domain(&host).is_some_and(|host| self.domains.contains(&host));
        let lookup = self.lookup.clone();
        Box::pin(async move {
            let addresses = lookup.addresses(&host).await?;
            if declared {
                let ips: Vec<IpAddr> = addresses.iter().map(SocketAddr::ip).collect();
                address::check(&ips)?;
            }
            let addresses: Addrs = Box::new(addresses.into_iter());
            Ok(addresses)
        })
    }
}

/// One plugin's network.
pub(crate) struct Network {
    domains: Arc<Vec<String>>,
    lookup: Lookup,
    route: Route,
    roots: Vec<Vec<u8>>,
    client: Mutex<Option<(Instant, reqwest::Client)>>,
}

fn declared(url: &Url, domains: &[String]) -> bool {
    url.scheme() == "https"
        && matches!(url.host(), Some(url::Host::Domain(host))
            if normal_domain(host).is_some_and(|host| domains.contains(&host)))
}

fn connect_failed() -> ApiError {
    ApiError::unavailable("the request could not be made").with_app_code("connect_failed")
}

fn timed_out() -> ApiError {
    ApiError::unavailable("the request took longer than 60 seconds").with_app_code("timeout")
}

fn too_large(what: &str) -> ApiError {
    ApiError::unavailable(format!("{what} is larger than 10 MiB")).with_app_code("too_large")
}

/// A failed request, saying no more than the plugin needs: which addresses are open on this
/// computer or its network is none of its business.
fn failure(error: &reqwest::Error) -> ApiError {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if current.is::<NotPublic>() {
            return ApiError::denied("the host resolves to an address that is not public")
                .with_app_code("address_not_public");
        }
        source = current.source();
    }
    if error.is_timeout() && !error.is_connect() {
        timed_out()
    } else {
        connect_failed()
    }
}

impl Network {
    pub(crate) fn new(domains: Vec<String>) -> Self {
        Self::with(domains, Lookup::System, Route::System, Vec::new())
    }

    pub(crate) fn with(
        domains: Vec<String>,
        lookup: Lookup,
        route: Route,
        roots: Vec<Vec<u8>>,
    ) -> Self {
        Self {
            domains: Arc::new(domains),
            lookup,
            route,
            roots,
            client: Mutex::new(None),
        }
    }

    fn client(&self) -> Result<reqwest::Client, ApiError> {
        let mut slot = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((built, client)) = slot.as_ref()
            && built.elapsed() < CLIENT_LIFETIME
        {
            return Ok(client.clone());
        }
        let client = self.build().map_err(|error| {
            tracing::warn!(%error, "a plugin's network client could not be made");
            ApiError::internal("the request could not be prepared")
        })?;
        *slot = Some((Instant::now(), client.clone()));
        Ok(client)
    }

    fn build(&self) -> Result<reqwest::Client, reqwest::Error> {
        let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| der.as_ref())
            .chain(self.roots.iter().map(Vec::as_slice))
            .map(reqwest::Certificate::from_der)
            .collect::<Result<Vec<_>, _>>()?;
        let domains = Arc::clone(&self.domains);
        let redirects = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() <= MAX_REDIRECTS && declared(attempt.url(), &domains) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let guard = Guard {
            domains: Arc::clone(&self.domains),
            lookup: self.lookup.clone(),
        };
        let builder = reqwest::Client::builder()
            .user_agent(format!("claude-manager/{}", cm_proto::VERSION))
            .redirect(redirects)
            .referer(false)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .tls_certs_only(roots)
            .https_only(true)
            .dns_resolver(Arc::new(guard));
        let builder = match &self.route {
            Route::System => builder,
            #[cfg(test)]
            Route::Direct => builder.no_proxy(),
            #[cfg(test)]
            Route::Proxy(proxy) => builder.proxy(reqwest::Proxy::all(proxy.as_str())?),
        };
        builder.build()
    }

    /// The request, if the plugin may make it as it is.
    fn prepare(&self, request: HttpRequest) -> Result<reqwest::Request, ApiError> {
        let url = Url::parse(&request.url)
            .map_err(|_| ApiError::invalid(format!("{:?} is not a URL", request.url)))?;
        if url.scheme() != "https" {
            return Err(
                ApiError::denied("plugins fetch https URLs only").with_app_code("not_https")
            );
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(ApiError::invalid("a URL may not carry a user or password"));
        }
        if !declared(&url, &self.domains) {
            return Err(
                ApiError::denied(format!("the plugin did not declare the host of {url}"))
                    .with_app_code("domain_not_declared"),
            );
        }
        if !METHODS.contains(&request.method.as_str()) {
            return Err(ApiError::invalid(format!(
                "the method is one of {}",
                METHODS.join(", ")
            )));
        }
        let method = Method::from_bytes(request.method.as_bytes())
            .map_err(|_| ApiError::invalid("the method is not valid"))?;
        let mut headers = HeaderMap::new();
        for (name, value) in request.headers {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ApiError::invalid(format!("{name:?} is not a header name")))?;
            if FORBIDDEN_HEADERS.contains(&name.as_str()) || name.as_str().starts_with("proxy-") {
                return Err(ApiError::invalid(format!(
                    "plugins may not set the header {name}"
                )));
            }
            let value = HeaderValue::from_str(&value)
                .map_err(|_| ApiError::invalid(format!("the value of {name} is not valid")))?;
            headers.append(name, value);
        }
        let body = request.body.unwrap_or_default();
        if body.len() > MAX_BODY_BYTES {
            return Err(
                ApiError::invalid("the body is larger than 10 MiB").with_app_code("too_large")
            );
        }
        let mut prepared = reqwest::Request::new(method, url);
        *prepared.headers_mut() = headers;
        if !body.is_empty() {
            *prepared.body_mut() = Some(body.into());
        }
        Ok(prepared)
    }

    pub(crate) async fn fetch(&self, request: HttpRequest) -> Result<HttpResponse, ApiError> {
        let request = self.prepare(request)?;
        let client = self.client()?;
        tokio::time::timeout(TIMEOUT, async move {
            let mut response = client
                .execute(request)
                .await
                .map_err(|error| failure(&error))?;
            if response
                .content_length()
                .is_some_and(|length| length > MAX_BODY_BYTES as u64)
            {
                return Err(too_large("the response"));
            }
            let status = response.status().as_u16();
            let headers = response
                .headers()
                .iter()
                .map(|(name, value)| {
                    let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                    (name.as_str().to_owned(), value)
                })
                .collect();
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|error| failure(&error))? {
                if body.len() + chunk.len() > MAX_BODY_BYTES {
                    return Err(too_large("the response"));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        })
        .await
        .map_err(|_| timed_out())?
    }
}

#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;
