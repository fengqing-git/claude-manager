use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::{Result, failed};
use super::bridge::Guest;
use super::config::{Seed, ensure};

pub(super) struct Page {
    pub id: u64,
}

fn text(value: &Value) -> Result<String> {
    let content = value["result"]["content"]
        .as_array()
        .ok_or_else(|| failed("mcp_content_missing"))?;
    let mut result = String::new();
    for part in content {
        if part["type"] == "text" {
            result.push_str(
                part["text"]
                    .as_str()
                    .ok_or_else(|| failed("mcp_text_invalid"))?,
            );
            result.push('\n');
        }
    }
    ensure(result.len() <= 2 * 1024 * 1024, "mcp_content_limit")?;
    Ok(result)
}

fn pages(value: &Value) -> Result<BTreeSet<u64>> {
    let content = text(value)?;
    let mut active = false;
    let mut ids = BTreeSet::new();
    for line in content.lines() {
        if line == "## Pages" {
            ensure(!active, "duplicate_pages_heading")?;
            active = true;
            continue;
        }
        if !active || line.is_empty() {
            continue;
        }
        if line.starts_with("## ") {
            break;
        }
        let (id, _) = line
            .split_once(": ")
            .ok_or_else(|| failed("invalid_page_row"))?;
        ensure(
            id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit()),
            "invalid_page_id",
        )?;
        ensure(
            ids.insert(id.parse().map_err(|_| failed("invalid_page_id"))?),
            "duplicate_page_id",
        )?;
    }
    ensure(active && ids.len() <= 128, "missing_pages_heading")?;
    Ok(ids)
}

pub(super) async fn request(
    guest: &mut Guest,
    seed: &Seed,
    label: &str,
    value: Value,
) -> Result<Value> {
    let result = guest
        .command(json!({"op":"request","message":value}), "mcp")
        .await?["message"]
        .clone();
    seed.save(&format!("{label}.json"), &result)?;
    ensure(
        result["jsonrpc"] == "2.0"
            && result.get("error").is_none()
            && result.get("result").is_some()
            && result["result"]["isError"] != true,
        "mcp_request_failed",
    )?;
    Ok(result)
}

pub(super) async fn tool(
    guest: &mut Guest,
    seed: &Seed,
    label: &str,
    name: &str,
    arguments: Value,
) -> Result<Value> {
    request(
        guest,
        seed,
        label,
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}}),
    )
    .await
}

impl Page {
    pub async fn open(guest: &mut Guest, seed: &Seed, label: &str, url: &str) -> Result<Self> {
        guest.command(json!({"op":"connect"}), "connected").await?;
        request(guest, seed, &format!("{label}-initialize"), json!({"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"cm-account-copy-private","version":"1"}}})).await?;
        guest.command(json!({"op":"notify","message":{"jsonrpc":"2.0","method":"notifications/initialized"}}), "notified").await?;
        let tools = request(
            guest,
            seed,
            &format!("{label}-tools"),
            json!({"jsonrpc":"2.0","method":"tools/list"}),
        )
        .await?;
        let tools = tools["result"]["tools"]
            .as_array()
            .ok_or_else(|| failed("mcp_tools_missing"))?;
        ensure(
            tools.len() == 35
                && ["new_page", "evaluate_script", "navigate_page"]
                    .iter()
                    .all(|name| tools.iter().any(|tool| tool["name"] == *name)),
            "mcp_tool_contract_changed",
        )?;
        let before = pages(
            &tool(
                guest,
                seed,
                &format!("{label}-pages"),
                "list_pages",
                json!({}),
            )
            .await?,
        )?;
        let created = tool(
            guest,
            seed,
            &format!("{label}-new-page"),
            "new_page",
            json!({"url":url,"background":true,"timeout":60000}),
        )
        .await?;
        let after = pages(&created)?;
        let new = after.difference(&before).copied().collect::<Vec<_>>();
        ensure(new.len() == 1, "new_owned_page_missing")?;
        Ok(Self { id: new[0] })
    }

    pub async fn evaluate(
        &self,
        guest: &mut Guest,
        seed: &Seed,
        label: &str,
        source: &str,
    ) -> Result<Value> {
        let nonce = serde_json::to_string(&seed.nonce).map_err(|_| failed("nonce_json"))?;
        let script = format!("async()=>({{nonce:{nonce},data:await(async()=>{{{source}}})()}})");
        let value = tool(
            guest,
            seed,
            label,
            "evaluate_script",
            json!({"pageId":self.id,"function":script,"waitForStableDom":false}),
        )
        .await?;
        output(&value, &seed.nonce)
    }

    pub async fn navigate(
        &self,
        guest: &mut Guest,
        seed: &Seed,
        label: &str,
        url: &str,
    ) -> Result<()> {
        let result = tool(
            guest,
            seed,
            label,
            "navigate_page",
            json!({"pageId":self.id,"type":"url","url":url,"timeout":60000}),
        )
        .await?;
        navigation(&result, url)
    }
}

fn output(value: &Value, nonce: &str) -> Result<Value> {
    let content = text(value)?;
    let starts = content.match_indices("```json\n").collect::<Vec<_>>();
    ensure(starts.len() == 1, "script_result_json_missing")?;
    let body = content[starts[0].0 + 8..]
        .split_once("\n```")
        .ok_or_else(|| failed("script_result_json_unclosed"))?
        .0;
    let parsed: Value =
        serde_json::from_str(body).map_err(|_| failed("script_result_json_invalid"))?;
    ensure(
        parsed["nonce"] == nonce && parsed.get("data").is_some(),
        "script_result_nonce_mismatch",
    )?;
    Ok(parsed["data"].clone())
}

fn navigation(result: &Value, url: &str) -> Result<()> {
    let content = text(result)?;
    ensure(
        content
            .lines()
            .filter(|line| *line == format!("Successfully navigated to {url}."))
            .count()
            == 1
            && !content
                .lines()
                .any(|line| line.starts_with("Unable to navigate in the selected page:")),
        "mcp_navigation_incomplete",
    )
}

#[test]
fn evaluation_and_navigation_evidence_reject_wrong_nonce_or_hidden_timeout() {
    let response = json!({"result":{"content":[{"type":"text","text":"```json\n{\"nonce\":\"own\",\"data\":true}\n```"}]}});
    assert_eq!(output(&response, "own").unwrap(), true);
    assert!(output(&response, "other").is_err());
    let url = "http://host.cm.localhost:12345/own/app";
    let response = json!({"result":{"content":[{"type":"text","text":format!("Successfully navigated to {url}.\nUnable to navigate in the selected page: timeout")} ]}});
    assert!(navigation(&response, url).is_err());
}
