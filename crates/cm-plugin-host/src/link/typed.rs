//! The host services that move bytes (`http.fetch`, `storage.read-file`, `storage.write-file`)
//! with Rust types instead of values one by one: a byte list converted value by value takes
//! tens of times its size in the host. Used when the plugin's types are these; otherwise the
//! services go through `services.rs`.

use cm_plugin_channel::host::{
    self, FetchParams, HttpRequest, HttpResponse, PathParams, WriteFileParams, decode_bytes,
};
use cm_plugin_channel::{ApiError, ErrorCode};
use serde_json::Value;
use wasmtime::component::{ComponentType, Lift, LinkerInstance, Lower};

use super::Host;
use crate::state::State;

pub(super) fn has(interface: &str, function: &str) -> bool {
    matches!(
        (interface, function),
        ("http", "fetch") | ("storage", "read-file") | ("storage", "write-file")
    )
}

pub(super) fn define(
    instance: &mut LinkerInstance<'_, State>,
    host: &Host,
    interface: &str,
    function: &str,
) -> wasmtime::Result<()> {
    let host = host.clone();
    match (interface, function) {
        ("http", "fetch") => {
            instance.func_wrap_concurrent("fetch", move |_, (request,): (Request,)| {
                let host = host.clone();
                Box::pin(async move {
                    let params = FetchParams {
                        request: HttpRequest {
                            method: request.method,
                            url: request.url,
                            headers: request.headers,
                            body: request.body,
                        },
                    };
                    let answer = call(&host, host::HTTP_FETCH, &params)
                        .await
                        .and_then(|json| {
                            let response: HttpResponse = parse(json)?;
                            Ok(Response {
                                status: response.status,
                                headers: response.headers,
                                body: response.body,
                            })
                        });
                    Ok((answer.map_err(WitError::from),))
                })
            })
        }
        ("storage", "read-file") => {
            instance.func_wrap_concurrent("read-file", move |_, (path,): (String,)| {
                let host = host.clone();
                Box::pin(async move {
                    let answer = call(&host, host::STORAGE_READ_FILE, &PathParams { path })
                        .await
                        .and_then(|json| {
                            let text: String = parse(json)?;
                            decode_bytes(&text).map_err(|_| unreadable())
                        });
                    Ok((answer.map_err(WitError::from),))
                })
            })
        }
        ("storage", "write-file") => instance.func_wrap_concurrent(
            "write-file",
            move |_, (path, bytes): (String, Vec<u8>)| {
                let host = host.clone();
                Box::pin(async move {
                    let params = WriteFileParams { path, bytes };
                    let answer = call(&host, host::STORAGE_WRITE_FILE, &params)
                        .await
                        .map(drop);
                    Ok((answer.map_err(WitError::from),))
                })
            },
        ),
        _ => wasmtime::bail!("{interface}.{function} has no typed form"),
    }
}

async fn call(host: &Host, api: &str, params: &impl serde::Serialize) -> Result<Value, ApiError> {
    let params =
        serde_json::to_value(params).map_err(|error| ApiError::invalid(error.to_string()))?;
    host.call(api, params).await
}

fn parse<T: serde::de::DeserializeOwned>(json: Value) -> Result<T, ApiError> {
    serde_json::from_value(json).map_err(|_| unreadable())
}

fn unreadable() -> ApiError {
    ApiError::internal("the app's answer cannot be read")
}

/// `http.request`.
#[derive(Debug, ComponentType, Lift, Lower)]
#[component(record)]
struct Request {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
}

/// `http.response`.
#[derive(Debug, ComponentType, Lift, Lower)]
#[component(record)]
struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// `errors.error-code`.
#[derive(Debug, Clone, Copy, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
enum Code {
    #[component(name = "denied")]
    Denied,
    #[component(name = "not-found")]
    NotFound,
    #[component(name = "invalid")]
    Invalid,
    #[component(name = "rate-limited")]
    RateLimited,
    #[component(name = "unavailable")]
    Unavailable,
    #[component(name = "internal")]
    Internal,
}

/// `errors.api-error`.
#[derive(Debug, ComponentType, Lift, Lower)]
#[component(record)]
struct WitError {
    code: Code,
    message: String,
    #[component(name = "app-code")]
    app_code: Option<String>,
    params: Vec<(String, String)>,
    #[component(name = "retry-after-ms")]
    retry_after_ms: Option<u64>,
}

impl From<ApiError> for WitError {
    fn from(error: ApiError) -> Self {
        Self {
            code: match error.code {
                ErrorCode::Denied => Code::Denied,
                ErrorCode::NotFound => Code::NotFound,
                ErrorCode::Invalid => Code::Invalid,
                ErrorCode::RateLimited => Code::RateLimited,
                ErrorCode::Unavailable => Code::Unavailable,
                ErrorCode::Internal => Code::Internal,
            },
            message: error.message,
            app_code: error.app_code,
            params: error.params.into_iter().collect(),
            retry_after_ms: error.retry_after_ms,
        }
    }
}
