use std::time::Duration;

use cm_proto::{BrowserLocalServicesQuery, InstanceTarget, method};
use serde_json::{Value, json};

use super::super::config::{Result, Seed, ensure, save};
use super::super::daemon::Owned;
use super::super::mcp::{self, Page};
use super::super::session::Guest;

pub(super) async fn connect(guest: &mut Guest, seed: &Seed, label: &str) -> Result<()> {
    guest.command(json!({"op":"connect"}), "connected").await?;
    mcp::request(
        guest,
        seed,
        &format!("{label}-initialize"),
        json!({
            "jsonrpc":"2.0","method":"initialize","params":{
                "protocolVersion":"2025-06-18","capabilities":{},
                "clientInfo":{"name":"cm-private-management","version":"1"}
            }
        }),
    )
    .await?;
    guest
        .command(
            json!({"op":"notify","message":{"jsonrpc":"2.0","method":"notifications/initialized"}}),
            "notified",
        )
        .await?;
    let response = mcp::request(
        guest,
        seed,
        &format!("{label}-tools"),
        json!({"jsonrpc":"2.0","method":"tools/list"}),
    )
    .await?;
    let tools = response["result"]["tools"]
        .as_array()
        .ok_or("missing MCP tools")?;
    ensure(tools.len() == 35, "managed MCP tool count differs")?;
    for name in [
        "list_local_services",
        "set_local_service",
        "remove_local_service",
    ] {
        let tool = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .ok_or("missing local-service tool")?;
        ensure(
            tool["inputSchema"]["properties"].get("instance").is_none(),
            "tool exposes another account selector",
        )?;
    }
    Ok(())
}

pub(super) fn data(response: &Value) -> Result<Value> {
    if let Some(value) = response["result"].get("structuredContent") {
        return Ok(value.clone());
    }
    let parts = response["result"]["content"]
        .as_array()
        .ok_or("missing tool content")?;
    let texts = parts
        .iter()
        .filter(|part| part["type"] == "text")
        .map(|part| {
            part["text"]
                .as_str()
                .ok_or_else(|| "invalid text content".to_owned())
        })
        .collect::<Result<Vec<_>>>()?;
    ensure(
        texts.len() == 1 && texts[0].len() <= 32 * 1024,
        "unexpected tool content",
    )?;
    serde_json::from_str(texts[0]).map_err(|_| "tool omitted structured JSON".into())
}

pub(super) async fn call(
    guest: &mut Guest,
    seed: &Seed,
    step: &str,
    name: &str,
    args: Value,
) -> Result<Value> {
    data(&mcp::tool(guest, seed, step, name, args).await?)
}

pub(super) async fn raw(
    guest: &mut Guest,
    seed: &Seed,
    step: &str,
    name: &str,
    args: Value,
) -> Result<Value> {
    let response = guest
        .command(
            json!({"op":"request","message":{
                "jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":args}
            }}),
            "mcp",
        )
        .await?;
    let value = response["message"].clone();
    ensure(value["jsonrpc"] == "2.0", "invalid MCP reply")?;
    save(
        &seed.root.join(format!("{}-{step}.json", guest.nonce)),
        &value,
    )?;
    Ok(value)
}

pub(super) fn failed(response: &Value) -> Result<()> {
    ensure(
        response.get("error").is_some() || response["result"]["isError"] == true,
        "forbidden management call unexpectedly succeeded",
    )
}

pub(super) async fn denied(
    guest: &mut Guest,
    seed: &Seed,
    page: &Page,
    step: &str,
    url: &str,
) -> Result<()> {
    let response = raw(
        guest,
        seed,
        step,
        "navigate_page",
        json!({
            "pageId":page.id,"type":"url","url":url,"timeout":10000
        }),
    )
    .await?;
    let text = serde_json::to_string(&response).map_err(|error| error.to_string())?;
    ensure(
        text.contains("ERR_NETWORK_ACCESS_DENIED"),
        "expected local permission denial",
    )
}

pub(super) async fn rules(owned: &Owned, index: usize) -> Result<Value> {
    let result = owned
        .client()?
        .call::<method::BrowserLocalServicesList>(BrowserLocalServicesQuery {
            instance: owned.accounts[index].id.to_string(),
        })
        .await
        .map_err(|error| error.code.to_string())?;
    serde_json::to_value(result).map_err(|error| error.to_string())
}

pub(super) async fn stopped(owned: &Owned, index: usize) -> Result<()> {
    let status = owned
        .client()?
        .call::<method::BrowserStatusGet>(InstanceTarget {
            instance: owned.accounts[index].id.to_string(),
        })
        .await
        .map_err(|error| error.code.to_string())?;
    ensure(
        status.state == cm_proto::BrowserState::Stopped,
        "management-only calls unexpectedly started a browser",
    )
}

pub(super) async fn hits(guest: &mut Guest, route: &str) -> Result<u64> {
    let value = tokio::time::timeout(
        Duration::from_secs(10),
        guest.command(json!({"op":"stats"}), "stats"),
    )
    .await
    .map_err(|_| "guest hit counter timed out")??;
    Ok(value["server"]["hits"][route].as_u64().unwrap_or(0))
}
