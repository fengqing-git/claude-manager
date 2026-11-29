use std::collections::BTreeSet;
use std::io;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Config, Result, ensure};
use crate::browser::devtools::Connection;

pub(super) fn target_ids(response: &Value) -> Result<BTreeSet<String>> {
    let targets = response["result"]["targetInfos"]
        .as_array()
        .ok_or_else(|| io::Error::other("missing actual targets"))?;
    ensure(targets.len() <= 128, "too many targets in a fresh fixture")?;
    targets
        .iter()
        .filter(|target| target["type"] == "page")
        .map(|target| {
            target["targetId"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 256)
                .map(str::to_owned)
                .ok_or_else(|| io::Error::other("invalid fixture target ID").into())
        })
        .collect()
}

pub(super) async fn command(
    connection: &mut Connection,
    config: &Config,
    step: &str,
    id: u32,
    method: &str,
    params: Value,
    session: Option<&str>,
) -> Result<Value> {
    command_bounded(
        connection,
        config,
        step,
        command_message(id, method, params, session),
        Duration::from_secs(15),
    )
    .await
}

pub(super) fn command_message(
    id: u32,
    method: &str,
    params: Value,
    session: Option<&str>,
) -> Value {
    let mut request = json!({"id":id,"method":method,"params":params});
    if let Some(session) = session {
        request["sessionId"] = json!(session);
    }
    request
}

pub(super) async fn command_bounded(
    connection: &mut Connection,
    config: &Config,
    step: &str,
    request: Value,
    limit: Duration,
) -> Result<Value> {
    let id = request["id"]
        .as_u64()
        .ok_or_else(|| io::Error::other("the fixture command has no request ID"))?;
    let method = request["method"]
        .as_str()
        .ok_or_else(|| io::Error::other("the fixture command has no method"))?;
    let has_session = request.get("sessionId").is_some();
    config.write_json(
        &format!("{step}-request.json"),
        &json!({"v":1,"step":step,"method":method,"id":id,"has_session":has_session,
            "deadline_seconds":limit.as_secs()}),
    )?;
    let mut observed = Vec::new();
    let mut packets = 0_u64;
    let mut sent = false;
    let response = tokio::time::timeout(limit, async {
        connection.send(&request).await?;
        sent = true;
        while let Some(packet) = connection.output.recv().await {
            if packet.message["id"] == id {
                return Ok::<_, io::Error>(packet.message);
            }
            packets = packets.saturating_add(1);
            if observed.len() < 128 {
                observed.push(summarize_packet(&packet.message));
            }
        }
        Err(io::ErrorKind::UnexpectedEof.into())
    })
    .await;
    let response = match response {
        Ok(Ok(response)) => response,
        result => {
            let reason = match result {
                Err(_) => "deadline has elapsed",
                Ok(Err(_)) if !sent => "private command send failed",
                Ok(Err(_)) => "private connection ended",
                Ok(Ok(_)) => unreachable!(),
            };
            config.write_json(
                &format!("{step}-failure.json"),
                &json!({"v":1,"step":step,"method":method,"id":id,"has_session":has_session,
                    "reason":reason,"deadline_seconds":limit.as_secs(),"other_packets":packets,
                    "observed":observed,"observations_truncated":packets>128}),
            )?;
            return Err(io::Error::other(format!(
                "private CDP {step} ({method}, id={id}): {reason}"
            ))
            .into());
        }
    };
    config.write_json(
        &format!("{step}-observations.json"),
        &json!({"v":1,"step":step,"method":method,"id":id,"has_session":has_session,
            "response_received":true,"response_has_protocol_error":response.get("error").is_some(),
            "response_has_error_text":response["result"]["errorText"].is_string(),
            "deadline_seconds":limit.as_secs(),"other_packets":packets,
            "observed":observed,"observations_truncated":packets>128}),
    )?;
    config.write_json(&format!("{step}.json"), &response)?;
    Ok(response)
}

pub(super) fn summarize_packet(packet: &Value) -> Value {
    let mut summary = json!({});
    for field in ["method", "sessionId"] {
        if let Some(value) = packet[field].as_str() {
            summary[field] = value.chars().take(256).collect::<String>().into();
        }
    }
    if let Some(id) = packet["id"].as_u64() {
        summary["id"] = id.into();
    }
    for field in ["requestId", "frameId", "loaderId", "errorText"] {
        if let Some(value) = packet["params"][field].as_str() {
            summary[field] = value.chars().take(256).collect::<String>().into();
        }
    }
    if let Some(canceled) = packet["params"]["canceled"].as_bool() {
        summary["canceled"] = canceled.into();
    }
    let params = &packet["params"];
    if let Some(url) = [
        &params["url"],
        &params["request"]["url"],
        &params["frame"]["url"],
    ]
    .into_iter()
    .find_map(|value| value.as_str().and_then(observation_url))
    {
        summary["url"] = url.into();
    }
    summary
}

pub(super) fn observation_url(value: &str) -> Option<String> {
    if value == "about:blank" {
        return Some(value.into());
    }
    if value.len() > 512 {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let allowed = match url.host_str()? {
        "host.cm.localhost" | "localhost" | "127.0.0.1" | "93.184.216.34" => {
            url.path().starts_with("/cm-local-")
        }
        "trace.cm-local.invalid" => true,
        _ => false,
    };
    allowed.then(|| url.into())
}
