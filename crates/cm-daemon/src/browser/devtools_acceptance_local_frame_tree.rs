use std::io;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Config, Result, ensure};
use crate::browser::devtools::Connection;

fn safe_url(value: &Value, nonce: &str, origin: bool) -> Value {
    let Some(text) = value.as_str() else {
        return Value::Null;
    };
    if matches!(
        text,
        "about:blank" | "chrome-error://chromewebdata/" | "null" | "://"
    ) {
        return text.into();
    }
    let allowed = url::Url::parse(text).is_ok_and(|url| {
        url.scheme() == "http"
            && matches!(url.host_str(), Some("host.cm.localhost" | "93.184.216.34"))
            && url.port().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && (if origin {
                url.path() == "/"
            } else {
                url.path().starts_with(&format!("/{nonce}/"))
            })
    });
    if allowed {
        text.into()
    } else {
        json!({"redacted_nonfixture_url":true,"bytes":text.len()})
    }
}

fn safe_tree(tree: &Value, nonce: &str, remaining: &mut usize, depth: usize) -> Result<Value> {
    ensure(*remaining > 0 && depth <= 8, "frame tree exceeds its bound")?;
    *remaining -= 1;
    let frame = tree["frame"]
        .as_object()
        .ok_or("frame tree lacks a frame")?;
    let mut output = serde_json::Map::new();
    for key in ["id", "parentId", "loaderId"] {
        if let Some(value) = frame.get(key).and_then(Value::as_str) {
            ensure(
                !value.is_empty() && value.len() <= 512,
                "invalid frame identity",
            )?;
            output.insert(key.into(), value.into());
        }
    }
    for key in ["url", "unreachableUrl", "securityOrigin"] {
        if let Some(value) = frame.get(key) {
            output.insert(key.into(), safe_url(value, nonce, key == "securityOrigin"));
        }
    }
    if let Some(value) = frame.get("name").and_then(Value::as_str)
        && matches!(value, "" | "cm-owned-denial-form")
    {
        output.insert("name".into(), value.into());
    }
    let mut children = Vec::new();
    if let Some(value) = tree.get("childFrames") {
        for child in value.as_array().ok_or("invalid child frame list")? {
            children.push(safe_tree(child, nonce, remaining, depth + 1)?);
        }
    }
    Ok(json!({"frame":output,"childFrames":children}))
}

pub(super) async fn capture(
    connection: &mut Connection,
    config: &Config,
    label: &str,
    session: &str,
    nonce: &str,
    id: u32,
) -> Result<Value> {
    let response = tokio::time::timeout(Duration::from_secs(15), async {
        connection
            .send(&json!({"id":id,"sessionId":session,"method":"Page.getFrameTree","params":{}}))
            .await?;
        for _ in 0..256 {
            let packet = connection
                .output
                .recv()
                .await
                .ok_or_else(|| io::Error::other("frame tree connection ended"))?;
            if packet.message["id"] == id && packet.message["sessionId"] == session {
                ensure(
                    packet.message.get("error").is_none(),
                    "frame tree protocol error",
                )?;
                let mut remaining = 32;
                return safe_tree(
                    &packet.message["result"]["frameTree"],
                    nonce,
                    &mut remaining,
                    0,
                );
            }
        }
        Err(io::Error::other("frame tree packet bound exceeded").into())
    })
    .await;
    let (tree, failure) = match response {
        Ok(Ok(tree)) => (Some(tree), None),
        Ok(Err(_)) => (None, Some("protocol_or_shape_error")),
        Err(_) => (None, Some("timeout")),
    };
    let report = json!({
        "v":1,"diagnostic_only":true,"method":"Page.getFrameTree","captured":tree.is_some(),
        "frame_tree":tree,"failure":failure,"scope":"explicitly owned attached child and locally exposed frames only"
    });
    config.write_json(
        &format!("{label}-frame-tree-on-denial-failure.json"),
        &report,
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_error_fields_are_retained_without_other_document_data() {
        let input = json!({"frame":{"id":"own-frame","loaderId":"own-loader",
            "url":"chrome-error://chromewebdata/","securityOrigin":"://",
            "unreachableUrl":"http://host.cm.localhost:32145/cm-local-own/denied",
            "headers":{"secret":"not-retained"}}});
        let output = safe_tree(&input, "cm-local-own", &mut 32, 0).unwrap();
        assert_eq!(output["frame"]["url"], "chrome-error://chromewebdata/");
        assert_eq!(
            output["frame"]["unreachableUrl"],
            input["frame"]["unreachableUrl"]
        );
        assert!(!output.to_string().contains("not-retained"));
    }

    #[test]
    fn foreign_urls_and_unbounded_trees_do_not_leak() {
        let input = json!({"frame":{"id":"own-frame","url":"https://foreign.invalid/secret"}});
        let output = safe_tree(&input, "cm-local-own", &mut 32, 0).unwrap();
        assert_eq!(output["frame"]["url"]["redacted_nonfixture_url"], true);
        assert!(!output.to_string().contains("foreign.invalid"));
        assert!(safe_tree(&input, "cm-local-own", &mut 0, 0).is_err());
        assert!(safe_tree(&input, "cm-local-own", &mut 32, 9).is_err());
    }
}
