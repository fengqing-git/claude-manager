use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::config::{Result, Seed, action, ensure, save};
use super::session::Guest;

pub struct Page {
    pub id: u64,
    nonce: String,
}

fn text(response: &Value) -> Result<String> {
    let parts = response["result"]["content"]
        .as_array()
        .ok_or("MCP response omitted content")?;
    let mut text = String::new();
    for part in parts {
        if part["type"] == "text" {
            text.push_str(part["text"].as_str().ok_or("invalid MCP text")?);
            text.push('\n');
        }
    }
    ensure(text.len() <= 2 * 1024 * 1024, "oversized MCP text")?;
    Ok(text)
}

fn pages(response: &Value) -> Result<BTreeSet<u64>> {
    let text = text(response)?;
    let mut active = false;
    let mut result = BTreeSet::new();
    for line in text.lines() {
        if line == "## Pages" {
            ensure(!active, "duplicate MCP Pages section")?;
            active = true;
            continue;
        }
        if !active || line.is_empty() {
            continue;
        }
        if line.starts_with("## ") {
            break;
        }
        let (id, label) = line.split_once(": ").ok_or("malformed MCP Pages row")?;
        ensure(
            label == "about:blank" || label == "about:blank [selected]",
            "initial fixture page was not blank",
        )?;
        ensure(
            !id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit()),
            "invalid MCP page ID",
        )?;
        ensure(
            result.insert(id.parse().map_err(|_| "invalid MCP page ID")?),
            "duplicate MCP page ID",
        )?;
    }
    ensure(
        active && !result.is_empty() && result.len() <= 128,
        "missing bounded MCP Pages section",
    )?;
    Ok(result)
}

pub async fn request(guest: &mut Guest, seed: &Seed, step: &str, message: Value) -> Result<Value> {
    ensure(
        step.len() <= 80
            && step
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "invalid private receipt name",
    )?;
    let name = format!("mcp.{step}");
    action(&seed.root, &name, "begin")?;
    let response = guest
        .command(json!({"op":"request","message":message}), "mcp")
        .await
        .map_err(|error| format!("{name}: {error}"))?;
    let value = response["message"].clone();
    save(
        &seed.root.join(format!("{}-{step}.json", guest.nonce)),
        &value,
    )?;
    let valid = value["jsonrpc"] == "2.0"
        && value.get("error").is_none()
        && value.get("result").is_some()
        && value["result"]["isError"] != true;
    let code = if valid {
        "ok".to_owned()
    } else if let Some(code) = value["error"]["code"].as_i64() {
        code.to_string()
    } else if value["result"]["isError"] == true {
        "tool_error".into()
    } else {
        "malformed_reply".into()
    };
    action(&seed.root, &name, &code)?;
    ensure(valid, &format!("{name}: {code}"))?;
    Ok(value)
}

pub async fn tool(
    guest: &mut Guest,
    seed: &Seed,
    step: &str,
    name: &str,
    arguments: Value,
) -> Result<Value> {
    request(
        guest,
        seed,
        step,
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}}),
    )
    .await
}

impl Page {
    pub async fn start(guest: &mut Guest, seed: &Seed, label: &str) -> Result<Self> {
        let name = format!("mcp.{label}.connect");
        action(&seed.root, &name, "begin")?;
        let bridge = guest
            .command(json!({"op":"connect"}), "connected")
            .await
            .map_err(|error| format!("{name}: {error}"))?;
        action(&seed.root, &name, "ok")?;
        save(
            &seed
                .root
                .join(format!("{}-{label}-bridge.json", guest.nonce)),
            &bridge,
        )?;
        request(guest,seed,&format!("{label}-initialize"),json!({"jsonrpc":"2.0","method":"initialize","params":{
            "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"cm-private-real-guest-local","version":"1"}}})).await?;
        guest.command(json!({"op":"notify","message":{"jsonrpc":"2.0","method":"notifications/initialized"}}),"notified").await?;
        let listed = request(
            guest,
            seed,
            &format!("{label}-tools"),
            json!({"jsonrpc":"2.0","method":"tools/list"}),
        )
        .await?;
        let tools = listed["result"]["tools"]
            .as_array()
            .ok_or("real guest MCP omitted tools")?;
        ensure(tools.len() == 35, "real guest MCP tool count changed")?;
        for name in ["new_page", "evaluate_script", "navigate_page", "close_page"] {
            let schema = tools
                .iter()
                .find(|tool| tool["name"] == name)
                .ok_or("required MCP tool missing")?;
            if name != "new_page" {
                ensure(
                    schema["inputSchema"]["properties"]["pageId"]["type"] == "number",
                    "page-scoped MCP contract changed",
                )?;
            }
        }
        Self::blank(guest, seed, label).await
    }

    pub async fn blank(guest: &mut Guest, seed: &Seed, label: &str) -> Result<Self> {
        let before = tool(
            guest,
            seed,
            &format!("{label}-pages"),
            "list_pages",
            json!({}),
        )
        .await?;
        let created = tool(
            guest,
            seed,
            &format!("{label}-blank"),
            "new_page",
            json!({"url":"about:blank","background":true}),
        )
        .await?;
        let old = pages(&before)?;
        let new = pages(&created)?;
        let extra = new.difference(&old).copied().collect::<Vec<_>>();
        ensure(
            extra.len() == 1,
            "MCP did not create exactly one fresh owned page",
        )?;
        Ok(Self {
            id: extra[0],
            nonce: guest.nonce.clone(),
        })
    }

    pub async fn eval(
        &self,
        guest: &mut Guest,
        seed: &Seed,
        step: &str,
        source: &str,
    ) -> Result<Value> {
        let nonce = serde_json::to_string(&self.nonce).map_err(|error| error.to_string())?;
        let function = format!("async()=>({{nonce:{nonce},data:await(async()=>{{{source}}})()}})");
        let response = tool(
            guest,
            seed,
            step,
            "evaluate_script",
            json!({"pageId":self.id,"function":function,"waitForStableDom":false}),
        )
        .await?;
        output(&response, &self.nonce)
    }

    pub async fn navigate(
        &self,
        guest: &mut Guest,
        seed: &Seed,
        step: &str,
        url: &str,
    ) -> Result<()> {
        let response = tool(
            guest,
            seed,
            step,
            "navigate_page",
            json!({"pageId":self.id,"type":"url","url":url,"timeout":20000}),
        )
        .await?;
        let valid = completed_navigation(&response, url);
        if valid.is_err() {
            action(&seed.root, &format!("mcp.{step}"), "navigation_incomplete")?;
        }
        valid.map_err(|_| format!("mcp.{step}: navigation_incomplete"))
    }

    pub async fn close(&self, guest: &mut Guest, seed: &Seed, step: &str) -> Result<()> {
        let nonce = self
            .eval(
                guest,
                seed,
                &format!("{step}-identity"),
                "return document.body?.dataset.fixture ?? document.body?.dataset.hmrFixture ?? '';",
            )
            .await?;
        ensure(
            nonce == self.nonce,
            "refusing to close a page without its own nonce",
        )?;
        tool(guest, seed, step, "close_page", json!({"pageId":self.id})).await?;
        Ok(())
    }
}

fn completed_navigation(response: &Value, url: &str) -> Result<()> {
    let text = text(response)?;
    let expected = format!("Successfully navigated to {url}.");
    ensure(
        text.lines().filter(|line| *line == expected).count() == 1
            && !text
                .lines()
                .any(|line| line.starts_with("Unable to navigate in the selected page:")),
        "official MCP navigation did not complete",
    )
}

fn output(response: &Value, nonce: &str) -> Result<Value> {
    let text = text(response)?;
    let starts = text.match_indices("```json\n").collect::<Vec<_>>();
    ensure(
        starts.len() == 1,
        "MCP evaluation needs exactly one JSON output block",
    )?;
    let tail = &text[starts[0].0 + "```json\n".len()..];
    let (body, _) = tail
        .split_once("\n```")
        .ok_or("MCP JSON output block was not closed")?;
    let value: Value =
        serde_json::from_str(body).map_err(|error| format!("MCP script output: {error}"))?;
    ensure(
        value.as_object().is_some_and(|object| object.len() == 2)
            && value["nonce"] == nonce
            && value.get("data").is_some(),
        "MCP evaluation nonce did not match its own page",
    )?;
    Ok(value["data"].clone())
}

#[test]
fn evaluation_parsing_requires_the_exact_owned_nonce_and_a_real_json_block() {
    let response = json!({"result":{"content":[{"type":"text","text":"Script ran on page and returned:\n```json\n{\"nonce\":\"own\",\"data\":true}\n```"}]}});
    assert_eq!(output(&response, "own").unwrap(), true);
    assert!(output(&response, "other").is_err());
    assert!(
        output(
            &json!({"result":{"content":[{"type":"text","text":"nothing"}]}}),
            "own"
        )
        .is_err()
    );
}

#[test]
fn a_navigation_timeout_is_a_failure_even_when_the_official_tool_omits_is_error() {
    let url = "http://localhost:3000/owned/";
    let failed = json!({"result":{"content":[{"type":"text","text":"Unable to navigate in the selected page: Navigation timeout of 20000 ms exceeded.\n## Pages\n1: about:blank"}]}});
    assert!(completed_navigation(&failed, url).is_err());
    let success = json!({"result":{"content":[{"type":"text","text":format!("Successfully navigated to {url}.\n## Pages\n1: owned ({url})")}]}});
    assert!(completed_navigation(&success, url).is_ok());
    assert!(completed_navigation(&success, "http://localhost:3001/other/").is_err());
}
