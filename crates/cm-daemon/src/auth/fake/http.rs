//! The HTTP/1.1 side: accepting connections, reading bounded requests, writing answers.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use super::failure::Failure;
use super::{RecordedRequest, Shared, routes};

const MAX_BODY: usize = 64 * 1024;
const MAX_AVATAR_BODY: usize = 6 * 1024 * 1024;
const AVATAR_PATH: &str = "/v1/me/avatar";
const REQUESTS_KEPT: usize = 10_000;

/// A request, read in full.
pub(super) struct Call {
    pub(super) method: Method,
    pub(super) path: String,
    query: Option<String>,
    headers: HeaderMap,
    pub(super) body: Bytes,
}

impl Call {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    pub(super) fn bearer(&self) -> Option<&str> {
        bearer(&self.headers)
    }

    pub(super) fn query(&self, name: &str) -> Option<String> {
        url::form_urlencoded::parse(self.query.as_deref()?.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }

    pub(super) fn json<T: DeserializeOwned>(&self) -> Result<T, Failure> {
        serde_json::from_slice(&self.body)
            .map_err(|_| Failure::invalid("the request body is not the expected JSON"))
    }
}

/// What a route answers.
pub(super) enum Reply {
    Json(Vec<u8>),
    Empty,
    Text(&'static str),
    Html {
        body: String,
        policy: String,
    },
    Image {
        mime: String,
        bytes: Vec<u8>,
    },
    /// A receiver plugin's zip.
    Package(Vec<u8>),
    /// `302 Found` to this address.
    Redirect(String),
    /// A release file; `range` is `(first byte, whole size)` for a partial answer.
    Download {
        bytes: Vec<u8>,
        range: Option<(usize, usize)>,
    },
}

impl Reply {
    pub(super) fn json<T: serde::Serialize>(value: &T) -> Result<Self, Failure> {
        serde_json::to_vec(value)
            .map(Self::Json)
            .map_err(|_| Failure::internal("the answer could not be encoded"))
    }
}

/// Answers connections until `stop`; open connections end with the task.
pub(super) async fn serve(listener: TcpListener, shared: Arc<Shared>, stop: CancellationToken) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            () = stop.cancelled() => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                };
                // While unreachable, connections close before any answer.
                let unreachable = shared.lock().unreachable;
                if unreachable {
                    continue;
                }
                let shared = Arc::clone(&shared);
                connections.spawn(async move {
                    let service = service_fn(move |request| answer(Arc::clone(&shared), request));
                    // No timer: idle keep-alive connections stay until the client closes them.
                    let _ = http1::Builder::new()
                        .header_read_timeout(None)
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        }
    }
}

async fn answer(
    shared: Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, io::Error> {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    let injected = {
        let mut state = shared.lock();
        if state.unreachable {
            // An error makes hyper drop the connection without writing anything.
            return Err(io::Error::other("the fake server is unreachable"));
        }
        if state.requests.len() >= REQUESTS_KEPT {
            state.requests.remove(0);
        }
        state.requests.push(record(
            &parts.method,
            &path,
            parts.uri.query(),
            &parts.headers,
        ));
        state
            .failures
            .get_mut(&path)
            .and_then(std::collections::VecDeque::pop_front)
    };
    if let Some(code) = injected {
        let failure = Failure::new(&code, "injected failure");
        let failure = match code.as_str() {
            "rate_limited" => failure.with_param("retryAfter", 60),
            _ => failure,
        };
        return Ok(failed(&failure));
    }
    let is_avatar = parts.method == Method::PUT && path == AVATAR_PATH;
    let is_chunk = parts.method == Method::PUT
        && (super::feedback::is_chunk_path(&path) || super::page_uploads::is_chunk_path(&path));
    let body = match read_body(&parts.headers, body, is_avatar, is_chunk).await {
        Ok(body) => body,
        Err(failure) => return Ok(failed(&failure)),
    };
    let call = Call {
        method: parts.method,
        query: parts.uri.query().map(str::to_owned),
        path,
        headers: parts.headers,
        body,
    };
    let response = match routes::handle(&shared, &call) {
        Ok(reply) => respond(reply),
        Err(failure) => failed(&failure),
    };
    // The request took effect; only its answer is late.
    let delay = shared.lock().answer_delays.get(&call.path).copied();
    if let Some(delay) = delay {
        tokio::time::sleep(delay).await;
    }
    Ok(response)
}

fn record(
    method: &Method,
    path: &str,
    query: Option<&str>,
    headers: &HeaderMap,
) -> RecordedRequest {
    let text = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    RecordedRequest {
        method: method.as_str().to_owned(),
        path: path.to_owned(),
        query: query.map(str::to_owned),
        authorized: bearer(headers).is_some(),
        range: text("range"),
        device: text("x-cm-device"),
        platform: text("x-cm-platform"),
        language: text("accept-language"),
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

async fn read_body(
    headers: &HeaderMap,
    body: Incoming,
    is_avatar: bool,
    is_chunk: bool,
) -> Result<Bytes, Failure> {
    let cap = if is_avatar || is_chunk {
        MAX_AVATAR_BODY
    } else {
        MAX_BODY
    };
    let too_large = || {
        let code = if is_avatar {
            "avatar_invalid"
        } else {
            "invalid_request"
        };
        Failure::new(code, "the request body is too large")
            .with_status(StatusCode::PAYLOAD_TOO_LARGE)
    };
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > cap as u64) {
        return Err(too_large());
    }
    match Limited::new(body, cap).collect().await {
        Ok(collected) => Ok(collected.to_bytes()),
        Err(error) if error.downcast_ref::<LengthLimitError>().is_some() => Err(too_large()),
        Err(_) => Err(Failure::invalid("the request body could not be read")),
    }
}

fn respond(reply: Reply) -> Response<Full<Bytes>> {
    match reply {
        Reply::Json(body) => response(StatusCode::OK, body, "application/json", "no-store"),
        Reply::Empty => response(StatusCode::NO_CONTENT, Vec::new(), "", "no-store"),
        Reply::Text(text) => response(
            StatusCode::OK,
            text.into(),
            "text/plain; charset=utf-8",
            "no-store",
        ),
        Reply::Html { body, policy } => {
            let mut response = response(
                StatusCode::OK,
                body.into_bytes(),
                "text/html; charset=utf-8",
                "no-store",
            );
            set(&mut response, header::CONTENT_SECURITY_POLICY, &policy);
            response
        }
        Reply::Image { mime, bytes } => {
            response(StatusCode::OK, bytes, &mime, "private, max-age=86400")
        }
        Reply::Package(bytes) => response(StatusCode::OK, bytes, "application/zip", "no-store"),
        Reply::Redirect(location) => {
            let mut response = response(StatusCode::FOUND, Vec::new(), "", "no-store");
            set(&mut response, header::LOCATION, &location);
            response
        }
        Reply::Download { bytes, range } => {
            let length = bytes.len();
            let status = if range.is_some() {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            };
            let mut response = response(
                status,
                bytes,
                "application/octet-stream",
                "public, max-age=31536000, immutable",
            );
            if let Some((start, total)) = range {
                let end = (start + length).saturating_sub(1);
                set(
                    &mut response,
                    header::CONTENT_RANGE,
                    &format!("bytes {start}-{end}/{total}"),
                );
            }
            response
        }
    }
}

fn failed(failure: &Failure) -> Response<Full<Bytes>> {
    response(
        failure.status,
        failure.body(),
        "application/json",
        "no-store",
    )
}

fn response(
    status: StatusCode,
    body: Vec<u8>,
    content_type: &str,
    cache: &str,
) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body)));
    *response.status_mut() = status;
    if !content_type.is_empty() {
        set(&mut response, header::CONTENT_TYPE, content_type);
    }
    set(&mut response, header::CACHE_CONTROL, cache);
    set(&mut response, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    response
}

fn set(response: &mut Response<Full<Bytes>>, name: HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}
