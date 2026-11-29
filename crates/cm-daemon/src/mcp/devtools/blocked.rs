//! What the managed browser does not offer. Chromium's built-in screen recorder queues every
//! captured frame for a software encoder without back-pressure, and its encoder process is not
//! one of the helpers the account browser may start, so recording is refused here: Claude Code
//! gets a clear answer and the browser is never asked to record.

use serde_json::{Value, json};

const TOOLS: [&str; 2] = ["screencast_start", "screencast_stop"];
const RECORDING: &str = "Page.startScreenRecording";
const TOOL_MESSAGE: &str = "Screen recording is not available in this account's managed \
    browser. Use take_screenshot to capture the page instead.";
const CDP_MESSAGE: &str = "Screen recording is disabled in the managed browser";

/// Whether Claude Code's `request` calls a tool the managed browser does not offer.
pub(super) fn is_blocked_call(request: &Value) -> bool {
    request.get("method").and_then(Value::as_str) == Some("tools/call")
        && request
            .pointer("/params/name")
            .and_then(Value::as_str)
            .is_some_and(|name| TOOLS.contains(&name))
}

/// The answer to a blocked call; `None` for a notification, which gets no answer.
pub(super) fn tool_refusal(request: &Value) -> Option<Value> {
    let id = request.get("id")?;
    Some(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {"content": [{"type": "text", "text": TOOL_MESSAGE}], "isError": true},
    }))
}

/// Leaves the blocked tools out of a `tools/list` answer.
pub(super) fn hide_tools(message: &mut Value) {
    if let Some(tools) = message
        .pointer_mut("/result/tools")
        .and_then(Value::as_array_mut)
    {
        tools.retain(|tool| {
            !tool
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| TOOLS.contains(&name))
        });
    }
}

/// A CDP error for a recording request from the MCP server, in the session it came from.
pub(super) fn cdp_refusal(message: &Value) -> Option<Value> {
    if message.get("method").and_then(Value::as_str) != Some(RECORDING) {
        return None;
    }
    let mut refusal = json!({
        "id": message.get("id").cloned().unwrap_or(Value::Null),
        "error": {"code": -32000, "message": CDP_MESSAGE},
    });
    if let Some(session) = message.get("sessionId") {
        refusal["sessionId"] = session.clone();
    }
    Some(refusal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_recording_tools_and_method_are_refused() {
        let call = |name: &str| json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":name}});
        assert!(is_blocked_call(&call("screencast_start")));
        assert!(is_blocked_call(&call("screencast_stop")));
        assert!(!is_blocked_call(&call("take_screenshot")));
        assert!(!is_blocked_call(
            &json!({"jsonrpc":"2.0","id":4,"method":"tools/list","params":{"name":"screencast_start"}})
        ));

        let refusal = tool_refusal(&call("screencast_start")).unwrap();
        assert_eq!(refusal["id"], 4);
        assert_eq!(refusal["result"]["isError"], true);
        assert!(
            refusal["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("take_screenshot")
        );
        assert!(
            tool_refusal(
                &json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"screencast_start"}})
            )
            .is_none()
        );

        let mut listed = json!({"jsonrpc":"2.0","id":2,"result":{"tools":[
            {"name":"take_screenshot"},{"name":"screencast_start"},{"name":"screencast_stop"},{"name":"new_page"}
        ]}});
        hide_tools(&mut listed);
        assert_eq!(
            listed["result"]["tools"],
            json!([{"name":"take_screenshot"},{"name":"new_page"}])
        );
        let mut other = json!({"jsonrpc":"2.0","id":3,"result":{"content":[]}});
        hide_tools(&mut other);
        assert_eq!(
            other,
            json!({"jsonrpc":"2.0","id":3,"result":{"content":[]}})
        );

        let refused = cdp_refusal(
            &json!({"id":9,"sessionId":"S","method":"Page.startScreenRecording","params":{}}),
        )
        .unwrap();
        assert_eq!(refused["id"], 9);
        assert_eq!(refused["sessionId"], "S");
        assert_eq!(refused["error"]["code"], -32000);
        assert!(cdp_refusal(&json!({"id":9,"method":"Page.startScreencast"})).is_none());
    }
}
