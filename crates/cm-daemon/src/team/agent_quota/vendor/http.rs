//! The one way a vendor is asked (QUOTAS 9.1, NETWORK 9): HTTPS to the vendor's own hosts only,
//! checked before any connection; no redirect followed; 10 s; a 256 KiB body cap held while
//! reading; a JSON object back. The request goes the way the agent's own would: through the
//! proxy its environment names, else direct (never an account's proxy). Logs carry the vendor,
//! host and status only.

use std::time::Duration;

use jiff::Timestamp;
use reqwest::header::{DATE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Response, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use url::Url;
use zeroize::Zeroizing;

use super::super::window::Failure;
use super::{Place, Vendor};

const TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const MAX_BODY_BYTES: usize = 256 * 1024;
pub(super) const JSON: HeaderValue = HeaderValue::from_static("application/json");
/// The agent's own route, in the order curl and Node agents look.
const PROXY_VARIABLES: [&str; 4] = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"];
const NO_PROXY_VARIABLES: [&str; 2] = ["NO_PROXY", "no_proxy"];

/// One request: its headers are only the ones the vendor's section lists.
pub(super) struct Request {
    method: Method,
    url: Url,
    headers: HeaderMap,
    body: Option<Vec<u8>>,
}

impl Request {
    pub(super) fn get(url: Url, headers: HeaderMap) -> Self {
        Self {
            method: Method::GET,
            url,
            headers,
            body: None,
        }
    }

    pub(super) fn post(url: Url, headers: HeaderMap, body: Vec<u8>) -> Self {
        Self {
            method: Method::POST,
            url,
            headers,
            body: Some(body),
        }
    }
}

/// A 2xx answer.
#[derive(Debug)]
pub(super) struct Answer {
    /// The response's `Date`, else its arrival.
    pub(super) observed_at: Timestamp,
    pub(super) body: Value,
}

/// `Authorization: Bearer <token>`, kept out of `Debug`.
pub(super) fn bearer(token: &SecretString) -> Result<HeaderValue, Failure> {
    let text = Zeroizing::new(format!("Bearer {}", token.expose_secret()));
    secret(text.as_bytes())
}

/// A header value that carries a credential: never shown by `Debug`.
pub(super) fn secret(bytes: &[u8]) -> Result<HeaderValue, Failure> {
    let mut value = HeaderValue::from_bytes(bytes).map_err(|_| Failure::Failed)?;
    value.set_sensitive(true);
    Ok(value)
}

pub(super) fn headers<const N: usize>(pairs: [(HeaderName, HeaderValue); N]) -> HeaderMap {
    pairs.into_iter().collect()
}

impl Place {
    /// The URL of one of a vendor's fixed endpoints; tests send it to their stand-in server.
    pub(super) fn url(&self, endpoint: &str) -> Result<Url, Failure> {
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut url = Url::parse(endpoint).map_err(|_| Failure::Failed)?;
        #[cfg(test)]
        if let Some(base) = &self.base {
            url.set_scheme(base.scheme())
                .map_err(|()| Failure::Failed)?;
            url.set_host(base.host_str()).map_err(|_| Failure::Failed)?;
            url.set_port(base.port()).map_err(|()| Failure::Failed)?;
        }
        Ok(url)
    }

    #[cfg(test)]
    fn is_stand_in(&self, url: &Url) -> bool {
        self.base.as_ref().is_some_and(|base| {
            base.host_str() == Some("127.0.0.1") && base.origin() == url.origin()
        })
    }

    #[cfg(not(test))]
    #[allow(clippy::unused_self)]
    fn is_stand_in(&self, _url: &Url) -> bool {
        false
    }
}

/// HTTPS on the default port to one of `hosts`, with nothing else in the authority.
pub(super) fn is_pinned(url: &Url, hosts: &[&str]) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| hosts.contains(&host))
}

/// Sends `request`: `Denied` for 401 and 403, `Failed` for anything but a 2xx JSON object.
pub(super) async fn send(
    vendor: Vendor,
    place: &Place,
    request: Request,
) -> Result<Answer, Failure> {
    if !(is_pinned(&request.url, vendor.hosts()) || place.is_stand_in(&request.url)) {
        tracing::debug!(
            vendor = vendor.name(),
            "agent quota request refused: not the vendor's host"
        );
        return Err(Failure::Failed);
    }
    let host = request.url.host_str().unwrap_or_default().to_owned();
    let client = client(place)?;
    let mut builder = client
        .request(request.method, request.url)
        .headers(request.headers);
    if let Some(body) = request.body {
        builder = builder.body(body);
    }
    let response = builder.send().await.map_err(|error| {
        tracing::debug!(
            vendor = vendor.name(),
            host,
            error = category(&error),
            "agent quota request failed"
        );
        Failure::Failed
    })?;
    let arrived = Timestamp::now();
    let status = response.status();
    tracing::debug!(
        vendor = vendor.name(),
        host,
        status = status.as_u16(),
        "agent quota answer"
    );
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(Failure::Denied);
    }
    if !status.is_success() {
        return Err(Failure::Failed);
    }
    // A server clock ahead of this one would make the reading look newer than it is.
    let observed_at = date(response.headers())
        .filter(|date| *date <= arrived)
        .unwrap_or(arrived);
    let bytes = capped(response).await.inspect_err(|_| {
        tracing::debug!(
            vendor = vendor.name(),
            host,
            "agent quota answer unreadable or too large"
        );
    })?;
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(body) if body.is_object() => Ok(Answer { observed_at, body }),
        _ => {
            tracing::debug!(
                vendor = vendor.name(),
                host,
                "agent quota answer is no JSON object"
            );
            Err(Failure::Failed)
        }
    }
}

fn client(place: &Place) -> Result<reqwest::Client, Failure> {
    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .map(|der| reqwest::Certificate::from_der(der))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Failure::Failed)?;
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("ClaudeManager/{}", cm_proto::VERSION))
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .timeout(TIMEOUT)
        .pool_max_idle_per_host(0)
        .tls_certs_only(roots)
        .https_only(cfg!(not(test)))
        .no_proxy();
    if let Some(proxy) = proxy(place)? {
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|error| {
        tracing::debug!(error = category(&error), "agent quota client unavailable");
        Failure::Failed
    })
}

/// The proxy the agent's environment names; its value (which may hold a password) is never
/// logged.
fn proxy(place: &Place) -> Result<Option<reqwest::Proxy>, Failure> {
    let Some(value) = PROXY_VARIABLES.iter().find_map(|name| place.var(name)) else {
        return Ok(None);
    };
    let proxy = reqwest::Proxy::all(value).map_err(|_| {
        tracing::debug!("agent quota proxy unusable");
        Failure::Failed
    })?;
    let bypass = NO_PROXY_VARIABLES.iter().find_map(|name| place.var(name));
    Ok(Some(
        proxy.no_proxy(bypass.and_then(reqwest::NoProxy::from_string)),
    ))
}

/// The body up to the cap; reading stops as soon as it is passed.
async fn capped(mut response: Response) -> Result<Vec<u8>, Failure> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY_BYTES as u64)
    {
        return Err(Failure::Failed);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Failed)? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(Failure::Failed);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn date(headers: &HeaderMap) -> Option<Timestamp> {
    static PARSER: jiff::fmt::rfc2822::DateTimeParser = jiff::fmt::rfc2822::DateTimeParser::new();
    PARSER
        .parse_timestamp(headers.get(DATE)?.to_str().ok()?)
        .ok()
}

/// What went wrong, without the URL a `reqwest::Error` shows.
fn category(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connect"
    } else if error.is_redirect() {
        "redirect"
    } else if error.is_body() || error.is_decode() {
        "body"
    } else if error.is_builder() {
        "builder"
    } else {
        "request"
    }
}
