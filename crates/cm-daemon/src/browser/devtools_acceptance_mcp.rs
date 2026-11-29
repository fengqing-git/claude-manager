use super::protocol::{digest, ensure};
use super::{Config, Result};
use crate::mcp::FixtureMcp;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io;
use std::time::Duration;

async fn request(
    client: &mut FixtureMcp,
    config: &Config,
    step: &str,
    message: Value,
) -> Result<Value> {
    let response = tokio::time::timeout(Duration::from_secs(45), client.request(message)).await??;
    config.write_json(&format!("{step}.json"), &response)?;
    ensure(
        response.get("error").is_none()
            && response.get("result").is_some()
            && response["result"]["isError"] != true,
        "the official MCP request failed",
    )?;
    Ok(response)
}

pub(super) async fn tool(
    client: &mut FixtureMcp,
    config: &Config,
    step: &str,
    name: &str,
    arguments: Value,
) -> Result<Value> {
    request(
        client,
        config,
        step,
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}}),
    )
    .await
}

pub(super) async fn initialize(
    client: &mut FixtureMcp,
    config: &Config,
    label: &str,
) -> Result<()> {
    request(client, config, &format!("{label}-initialize"), json!({"jsonrpc":"2.0","method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"cm-private-cdp-fixture","version":"1"}
    }})).await?;
    client
        .notify(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .await?;
    let response = request(
        client,
        config,
        &format!("{label}-tools"),
        json!({"jsonrpc":"2.0","method":"tools/list"}),
    )
    .await?;
    let tools = response["result"]["tools"]
        .as_array()
        .ok_or_else(|| io::Error::other("tools/list omitted tools"))?;
    ensure(
        tools.len() == 33
            && ["screencast_start", "screencast_stop"]
                .iter()
                .all(|name| tools.iter().all(|tool| tool["name"] != *name))
            && [
                "list_pages",
                "new_page",
                "evaluate_script",
                "take_snapshot",
                "take_screenshot",
                "close_page",
                "list_local_services",
                "set_local_service",
                "remove_local_service",
            ]
            .iter()
            .all(|name| tools.iter().any(|tool| tool["name"] == *name)),
        "the fixed official tool set differs",
    )?;
    verify_tool_arguments(tools)
}

fn verify_tool_arguments(tools: &[Value]) -> Result<()> {
    for (name, required, fields) in [
        ("list_pages", &[][..], &[][..]),
        (
            "new_page",
            &["url"][..],
            &[("url", "string"), ("background", "boolean")][..],
        ),
        (
            "evaluate_script",
            &["pageId"][..],
            &[
                ("pageId", "number"),
                ("function", "string"),
                ("waitForStableDom", "boolean"),
            ][..],
        ),
        (
            "take_snapshot",
            &["pageId"][..],
            &[("pageId", "number")][..],
        ),
        (
            "take_screenshot",
            &["pageId"][..],
            &[
                ("pageId", "number"),
                ("format", "string"),
                ("fullPage", "boolean"),
            ][..],
        ),
        ("close_page", &["pageId"][..], &[("pageId", "number")][..]),
    ] {
        let schema = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .and_then(|tool| tool.get("inputSchema"))
            .ok_or_else(|| {
                io::Error::other(format!("the official {name} input schema is missing"))
            })?;
        if !schema.is_object()
            || schema.get("required").cloned().unwrap_or_else(|| json!([])) != json!(required)
        {
            return Err(io::Error::other(format!(
                "the official {name} required arguments changed"
            ))
            .into());
        }
        for (field, kind) in fields {
            if schema["properties"][*field]["type"] != *kind {
                return Err(io::Error::other(format!(
                    "the official {name}.{field} argument type changed"
                ))
                .into());
            }
        }
    }
    Ok(())
}

pub(super) fn pages(response: &Value) -> Result<Vec<Value>> {
    if let Some(pages) = response["result"]["structuredContent"].get("pages") {
        let pages = pages
            .as_array()
            .ok_or_else(|| io::Error::other("invalid structured page list"))?;
        ensure(pages.len() <= 128, "too many fixture pages")?;
        return Ok(pages.clone());
    }
    text_pages(&text(response))
}

fn text_pages(content: &str) -> Result<Vec<Value>> {
    ensure(
        content.len() <= 256 * 1024
            && content.lines().filter(|line| *line == "## Pages").count() == 1,
        "the official text response needs one bounded Pages section",
    )?;
    let mut active = false;
    let mut pages = Vec::new();
    let mut ids = BTreeSet::new();
    for line in content.lines() {
        if line == "## Pages" {
            active = true;
            continue;
        }
        if !active || line.is_empty() {
            continue;
        }
        if line.starts_with("## ") {
            break;
        }
        let (id, label) = line
            .split_once(": ")
            .ok_or_else(|| io::Error::other("invalid official fixture page row"))?;
        ensure(
            !id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit()),
            "invalid fixture page ID",
        )?;
        let id: u64 = id.parse()?;
        ensure(ids.insert(id), "duplicate fixture page ID")?;
        let (label, selected) = label
            .strip_suffix(" [selected]")
            .map_or((label, false), |label| (label, true));
        let title = if label == "about:blank" {
            ""
        } else {
            let title = label
                .strip_suffix(" (about:blank)")
                .ok_or_else(|| io::Error::other("only fresh blank fixture pages are supported"))?;
            ensure(
                !title.is_empty() && title.chars().count() <= 50,
                "invalid official fixture page title",
            )?;
            title
        };
        pages.push(json!({"id":id,"url":"about:blank","title":title,"selected":selected}));
        ensure(pages.len() <= 128, "too many fixture pages")?;
    }
    ensure(
        !pages.is_empty(),
        "the text Pages section contains no pages",
    )?;
    Ok(pages)
}

pub(super) async fn wait_for_pages(
    client: &mut FixtureMcp,
    config: &Config,
    label: &str,
) -> Result<Value> {
    for attempt in 0..50 {
        let response = tool(
            client,
            config,
            &format!("{label}-pages-before-{attempt}"),
            "list_pages",
            json!({}),
        )
        .await?;
        if !pages(&response)?.is_empty() {
            return Ok(response);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(io::Error::other("the fresh browser never exposed its initial page").into())
}

pub(super) fn page_ids(response: &Value) -> Result<BTreeSet<u64>> {
    pages(response)?
        .iter()
        .map(|page| {
            page["id"]
                .as_u64()
                .ok_or_else(|| io::Error::other("an MCP page has no ID").into())
        })
        .collect()
}

/// The IDs in a page list whatever each page shows. `page_ids` accepts only fresh blank pages;
/// the renderer stress fixture lists the fixture-site documents it opened.
pub(super) fn listed_page_ids(response: &Value) -> Result<BTreeSet<u64>> {
    if response["result"]["structuredContent"]
        .get("pages")
        .is_some()
    {
        return page_ids(response);
    }
    let content = text(response);
    ensure(
        content.len() <= 256 * 1024
            && content.lines().filter(|line| *line == "## Pages").count() == 1,
        "the official text response needs one bounded Pages section",
    )?;
    let mut ids = BTreeSet::new();
    for line in content
        .lines()
        .skip_while(|line| *line != "## Pages")
        .skip(1)
    {
        if line.starts_with("## ") {
            break;
        }
        if line.is_empty() {
            continue;
        }
        let (id, _) = line
            .split_once(": ")
            .ok_or_else(|| io::Error::other("invalid official fixture page row"))?;
        ensure(
            !id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit()),
            "invalid fixture page ID",
        )?;
        ensure(ids.insert(id.parse()?), "duplicate fixture page ID")?;
        ensure(ids.len() <= 128, "too many fixture pages")?;
    }
    ensure(!ids.is_empty(), "the text Pages section contains no pages")?;
    Ok(ids)
}

pub(super) fn new_selected_page(response: &Value, before: &BTreeSet<u64>) -> Result<u64> {
    let all = pages(response)?;
    let selected: Vec<_> = all.iter().filter(|page| page["selected"] == true).collect();
    ensure(
        selected.len() == 1 && selected[0]["url"] == "about:blank",
        "only the new blank fixture page may be selected",
    )?;
    let id = selected[0]["id"]
        .as_u64()
        .ok_or_else(|| io::Error::other("the fixture page has no ID"))?;
    ensure(
        !before.contains(&id),
        "an existing page must never be closed by this fixture",
    )?;
    Ok(id)
}

pub(super) fn text(response: &Value) -> String {
    response["result"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) async fn read_nonce(
    client: &mut FixtureMcp,
    config: &Config,
    step: &str,
    page: u64,
) -> Result<Value> {
    tool(client, config, step, "evaluate_script", json!({"pageId":page,"function":"() => ({nonce:document.body.dataset.cmFixture,href:location.href,title:document.title})","waitForStableDom":false})).await
}

pub(super) async fn capture(
    client: &mut FixtureMcp,
    config: &Config,
    label: &str,
    nonce: &str,
    page: u64,
) -> Result<Value> {
    let snapshot = tool(
        client,
        config,
        &format!("{label}-snapshot"),
        "take_snapshot",
        json!({"pageId":page}),
    )
    .await?;
    ensure(
        text(&snapshot).contains(nonce),
        "the actual page snapshot lost its DOM nonce",
    )?;
    let response = tool(
        client,
        config,
        &format!("{label}-screenshot"),
        "take_screenshot",
        json!({"pageId":page,"format":"png","fullPage":false}),
    )
    .await?;
    let image = response["result"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["type"] == "image" && entry["mimeType"] == "image/png")
        .and_then(|entry| entry["data"].as_str())
        .ok_or_else(|| io::Error::other("no actual page image was returned"))?;
    ensure(
        image.len() <= 16 * 1024 * 1024,
        "page screenshot exceeds the fixture limit",
    )?;
    let bytes = STANDARD.decode(image)?;
    ensure(
        bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR",
        "the actual page screenshot is not PNG",
    )?;
    let width = u32::from_be_bytes(bytes[16..20].try_into()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into()?);
    ensure(width > 0 && height > 0, "the page screenshot is empty")?;
    let filename = format!("{label}-page.png");
    config.write(&filename, &bytes)?;
    Ok(
        json!({"path":filename,"width":width,"height":height,"bytes":bytes.len(),
        "sha256":digest(&config.output.join(filename),16*1024*1024)?,"page_only":true}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_text_pages_identify_only_the_new_selected_blank_page() {
        let response = json!({"result":{"content":[{"type":"text","text":"Opened a page.\n## Pages\n1: about:blank\n2: cm-owned-nonce (about:blank) [selected]"}]}});
        assert_eq!(pages(&response).unwrap().len(), 2);
        assert_eq!(
            new_selected_page(&response, &BTreeSet::from([1])).unwrap(),
            2
        );
        assert!(new_selected_page(&response, &BTreeSet::from([1, 2])).is_err());
    }

    #[test]
    fn missing_or_ambiguous_text_page_data_never_becomes_an_empty_list() {
        for content in [
            "",
            "1: about:blank [selected]",
            "## Pages",
            "## Pages\n1: about:blank\n1: about:blank [selected]",
            "## Pages\n+1: about:blank [selected]",
            "## Pages\n1: https://example.invalid/ [selected]",
            "## Pages\n1: about:blank [selected] [selected]",
            "## Pages\n1: about:blank\n## Pages\n2: about:blank",
        ] {
            assert!(text_pages(content).is_err(), "{content}");
        }
    }

    #[test]
    fn listed_page_ids_read_fixture_documents_and_refuse_ambiguous_rows() {
        let listed = |content: &str| {
            listed_page_ids(&json!({"result":{"content":[{"type":"text","text":content}]}}))
        };
        assert_eq!(
            listed("Opened.\n## Pages\n1: about:blank\n3: Storm: top (http://192.0.2.1:9/doc/top/t.1/-) [selected]\n## Other\n9: x")
                .unwrap(),
            BTreeSet::from([1, 3])
        );
        for content in [
            "",
            "## Pages",
            "## Pages\n1: about:blank\n1: http://192.0.2.1/",
            "## Pages\n+1: http://192.0.2.1/",
            "## Pages\nhttp://192.0.2.1/",
            "## Pages\n1: about:blank\n## Pages\n2: about:blank",
        ] {
            assert!(listed(content).is_err(), "{content}");
        }
    }
}
