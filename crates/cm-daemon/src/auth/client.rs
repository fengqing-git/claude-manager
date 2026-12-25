//! HTTPS to the account server: only its own origin, the bundled Mozilla roots, no redirects,
//! no proxies, bounded answers. Every request says which device and app version it comes
//! from; tokens travel only in a sensitive `Authorization` header.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{ACCEPT_LANGUAGE, AUTHORIZATION, CONTENT_TYPE, HeaderValue, RANGE};
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::config::ServerConfig;
use super::device;
use super::errors::ServerError;
use super::wire::{ErrorBody, ErrorDetail, PlainErrorBody};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// Larger than any JSON answer the server sends.
const ANSWER_LIMIT: usize = 1024 * 1024;
/// A streamed download's whole time limit; its reads have their own, much shorter one.
const STREAM_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);

/// The language the server should answer in (`zh-TW` or `en`).
pub(crate) type LanguageFn = Arc<dyn Fn() -> &'static str + Send + Sync>;

#[derive(Clone)]
pub(crate) struct Http {
    client: reqwest::Client,
    config: ServerConfig,
    device_id: String,
    language: LanguageFn,
}

#[derive(Clone)]
pub(crate) enum Body {
    Empty,
    Json(Vec<u8>),
    Raw {
        bytes: Vec<u8>,
        content_type: &'static str,
    },
}

/// One request, relative to the server's origin; it can be sent again with a new token.
#[derive(Clone)]
pub(crate) struct Call {
    method: Method,
    path: String,
    body: Body,
    limit: usize,
    /// Instead of the usual time limit for the whole request.
    timeout: Option<Duration>,
}

impl Call {
    pub(crate) fn get(path: impl Into<String>) -> Self {
        Self::new(Method::GET, path, Body::Empty)
    }

    pub(crate) fn delete(path: impl Into<String>) -> Self {
        Self::new(Method::DELETE, path, Body::Empty)
    }

    pub(crate) fn post(path: impl Into<String>, body: &impl Serialize) -> Self {
        Self::new(Method::POST, path, json(body))
    }

    pub(crate) fn patch(path: impl Into<String>, body: &impl Serialize) -> Self {
        Self::new(Method::PATCH, path, json(body))
    }

    pub(crate) fn put(path: impl Into<String>, body: &impl Serialize) -> Self {
        Self::new(Method::PUT, path, json(body))
    }

    /// A POST that carries nothing but its path.
    pub(crate) fn post_empty(path: impl Into<String>) -> Self {
        Self::new(Method::POST, path, Body::Empty)
    }

    pub(crate) fn put_raw(
        path: impl Into<String>,
        bytes: Vec<u8>,
        content_type: &'static str,
    ) -> Self {
        Self::new(
            Method::PUT,
            path,
            Body::Raw {
                bytes,
                content_type,
            },
        )
    }

    pub(crate) fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    pub(crate) fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    fn new(method: Method, path: impl Into<String>, body: Body) -> Self {
        Self {
            method,
            path: path.into(),
            body,
            limit: ANSWER_LIMIT,
            timeout: None,
        }
    }
}

fn json(body: &impl Serialize) -> Body {
    Body::Json(serde_json::to_vec(body).expect("requests serialize"))
}

/// A successful answer.
pub(crate) struct Answer {
    pub(crate) content_type: Option<String>,
    pub(crate) bytes: Vec<u8>,
}

impl Http {
    pub(crate) fn new(
        config: ServerConfig,
        device_id: String,
        language: LanguageFn,
    ) -> Result<Self, reqwest::Error> {
        let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| reqwest::Certificate::from_der(der))
            .collect::<Result<Vec<_>, _>>()?;
        let client = reqwest::Client::builder()
            .user_agent(format!("claude-manager/{}", cm_proto::VERSION))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(config.intervals().request_limit)
            .no_proxy()
            .tls_certs_only(roots)
            .https_only(config.url().scheme() == "https")
            .build()?;
        Ok(Self {
            client,
            config,
            device_id,
            language,
        })
    }

    pub(crate) fn config(&self) -> &ServerConfig {
        &self.config
    }

    pub(crate) async fn json<T: DeserializeOwned>(
        &self,
        call: &Call,
        token: Option<&str>,
    ) -> Result<T, ServerError> {
        let answer = self.send(call, token).await?;
        decode(&answer)
    }

    pub(crate) async fn send(
        &self,
        call: &Call,
        token: Option<&str>,
    ) -> Result<Answer, ServerError> {
        let mut response = self.request(call, token)?.send().await.map_err(network)?;
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or(value)
                    .trim()
                    .to_ascii_lowercase()
            });
        let bytes = read_bounded(&mut response, call.limit).await?;
        if status.is_success() {
            return Ok(Answer {
                content_type,
                bytes,
            });
        }
        Err(failure(status, &bytes))
    }

    /// Starts a GET of `path` whose body the caller reads as it arrives; `from` asks for the
    /// rest of a partial download (`Range: bytes=from-`).
    pub(crate) async fn stream(
        &self,
        path: &str,
        token: &str,
        from: u64,
    ) -> Result<reqwest::Response, ServerError> {
        // A CDN in between may drop `Range`; the server also takes the start from the address.
        let path = if from > 0 {
            let separator = if path.contains('?') { '&' } else { '?' };
            format!("{path}{separator}offset={from}")
        } else {
            path.to_owned()
        };
        let call = Call::get(&path).timeout(STREAM_TIMEOUT);
        let mut request = self.request(&call, Some(token))?;
        if from > 0 {
            request = request.header(RANGE, format!("bytes={from}-"));
        }
        let mut response = request.send().await.map_err(network)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let bytes = read_bounded(&mut response, ANSWER_LIMIT).await?;
        Err(failure(status, &bytes))
    }

    fn request(
        &self,
        call: &Call,
        token: Option<&str>,
    ) -> Result<reqwest::RequestBuilder, ServerError> {
        let mut url = self.config.url().clone();
        let (path, query) = call
            .path
            .split_once('?')
            .map_or((call.path.as_str(), None), |(path, query)| {
                (path, Some(query))
            });
        url.set_path(path);
        url.set_query(query);
        let mut request = self
            .client
            .request(call.method.clone(), url)
            .header("X-CM-Device", &self.device_id)
            .header("X-CM-App-Version", cm_proto::VERSION)
            .header("X-CM-Platform", device::platform())
            .header(ACCEPT_LANGUAGE, (self.language)());
        if let Some(token) = token {
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| ServerError::Malformed("the access token is not a header".into()))?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        request = match &call.body {
            Body::Empty => request,
            Body::Json(bytes) => request
                .header(CONTENT_TYPE, "application/json")
                .body(bytes.clone()),
            Body::Raw {
                bytes,
                content_type,
            } => request
                .header(CONTENT_TYPE, *content_type)
                .timeout(UPLOAD_TIMEOUT)
                .body(bytes.clone()),
        };
        if let Some(timeout) = call.timeout {
            request = request.timeout(timeout);
        }
        Ok(request)
    }
}

async fn read_bounded(
    response: &mut reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ServerError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() + chunk.len() > limit {
            return Err(ServerError::Malformed("the answer is too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(crate) fn decode<T: DeserializeOwned>(answer: &Answer) -> Result<T, ServerError> {
    serde_json::from_slice(&answer.bytes).map_err(|error| ServerError::Malformed(error.to_string()))
}

fn network(error: reqwest::Error) -> ServerError {
    let is_connecting = error.is_connect();
    let why = crate::errors::Chain(&error.without_url()).to_string();
    if is_connecting {
        ServerError::Unconnected(why)
    } else {
        ServerError::Unreachable(why)
    }
}

pub(super) fn failure(status: StatusCode, bytes: &[u8]) -> ServerError {
    let detail = serde_json::from_slice::<ErrorBody>(bytes)
        .map(|body| body.error)
        .or_else(|_| {
            serde_json::from_slice::<PlainErrorBody>(bytes).map(|body| ErrorDetail {
                code: body.error,
                message: None,
                params: std::collections::BTreeMap::new(),
            })
        });
    match detail {
        Ok(detail) => ServerError::answer(status.as_u16(), detail),
        Err(_) if matches!(status.as_u16(), 502..=504) => {
            ServerError::Unreachable(format!("the gateway answered {status}"))
        }
        Err(_) => ServerError::Malformed(format!("HTTP {status} without an error body")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::ServerConfig;
    use super::super::{Intervals, SigningKeys};
    use super::*;

    /// Only of what never went out is it sure that the server did nothing.
    #[tokio::test]
    async fn a_request_that_never_went_out_is_told_from_one_not_answered() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let config = ServerConfig::new(&url, SigningKeys::default()).unwrap();
        let config = config.with_intervals(Intervals {
            request_limit: Duration::from_millis(500),
            ..Intervals::default()
        });
        let http = Http::new(config, "device".to_owned(), Arc::new(|| "en")).unwrap();
        let ask = Call::get("/healthz");
        let silent = http.send(&ask, None).await.err().unwrap();
        assert!(matches!(silent, ServerError::Unreachable(_)), "{silent}");
        drop(listener);
        let away = http.send(&ask, None).await.err().unwrap();
        assert!(matches!(away, ServerError::Unconnected(_)), "{away}");
        assert!(silent.is_unreachable() && away.is_unreachable());
    }

    #[test]
    fn gateway_failures_count_as_unreachable() {
        assert!(failure(StatusCode::BAD_GATEWAY, b"<html>").is_unreachable());
        assert!(matches!(
            failure(StatusCode::INTERNAL_SERVER_ERROR, b"oops"),
            ServerError::Malformed(_)
        ));
        let error = failure(
            StatusCode::CONFLICT,
            br#"{"error":{"code":"email_taken","message":"taken","params":{}}}"#,
        );
        assert!(error.is("email_taken"));
        let plain = failure(StatusCode::BAD_REQUEST, br#"{"error":"invalid_code"}"#);
        assert!(plain.is("invalid_code"));
    }
}
