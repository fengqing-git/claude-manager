//! What this app asks `agy acp`: the method and its `params`.

use serde_json::{Value, json};

use super::wire::step_name;

pub(crate) type Asked = (&'static str, Value);

pub(crate) fn initialize(version: &str) -> Asked {
    let params = json!({
        "protocolVersion": 1,
        "clientInfo": {
            "name": "claude-manager",
            "title": "Claude Manager",
            "version": version,
        },
        "clientCapabilities": {
            "fs": { "readTextFile": false, "writeTextFile": false },
            "terminal": false,
            "elicitation": { "form": {} },
        },
    });
    ("initialize", params)
}

/// What every way of opening a conversation is told.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) cwd: &'a str,
    pub(crate) servers: &'a [Value],
    pub(crate) eager_servers: &'a [String],
}

impl Place<'_> {
    fn params(&self) -> Value {
        let mut params = json!({ "cwd": self.cwd, "mcpServers": self.servers });
        if !self.eager_servers.is_empty() {
            params["_meta"] = json!({ "antigravity": { "eagerMcpServers": self.eager_servers } });
        }
        params
    }
}

pub(crate) fn begin(place: Place<'_>, instructions: Option<&str>) -> Asked {
    let mut params = place.params();
    if let Some(instructions) = instructions {
        params["_meta"]["antigravity"]["systemPrompt"] = json!({ "append": instructions });
    }
    ("session/new", params)
}

/// Opens a conversation and has all that was ever said in it told once more.
pub(crate) fn load(place: Place<'_>, session: &str) -> Asked {
    let mut params = place.params();
    params["sessionId"] = json!(session);
    ("session/load", params)
}

/// A conversation of its own with all of `session` in it, or only as far as the turn that `step`
/// is of. Anywhere else than in these nested objects the step is ignored without a word, and all
/// of it copied.
pub(crate) fn fork(place: Place<'_>, session: &str, step: Option<u64>) -> Asked {
    let mut params = place.params();
    params["sessionId"] = json!(session);
    if let Some(step) = step {
        params["_meta"]["jetbrains"] =
            json!({ "air": { "fork": { "messageId": step_name(step) } } });
    }
    ("session/fork", params)
}

/// For the relay (`apps/desktop/guest/agy/modes.py`), which answers it itself.
pub(crate) fn look() -> Asked {
    ("_claude-manager/look", json!({}))
}

pub(crate) fn set_mode(session: &str, mode: &str) -> Asked {
    (
        "session/set_mode",
        json!({ "sessionId": session, "modeId": mode }),
    )
}

pub(crate) fn set_option(session: &str, option: &str, value: &str) -> Asked {
    let params = json!({ "sessionId": session, "configId": option, "value": value });
    ("session/set_config_option", params)
}

/// `images` are the types of the pictures: whoever writes the line puts the bytes in.
pub(crate) fn prompt(session: &str, words: &str, images: &[&str]) -> Asked {
    let said = (!words.is_empty()).then(|| json!({ "type": "text", "text": words }));
    let images = images
        .iter()
        .map(|kind| json!({ "type": "image", "mimeType": kind, "data": "" }));
    let blocks: Vec<Value> = said.into_iter().chain(images).collect();
    (
        "session/prompt",
        json!({ "sessionId": session, "prompt": blocks }),
    )
}

pub(crate) fn request(id: u64, (method, params): Asked) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// Ends the turn that runs; every prompt that waits is answered `cancelled`.
pub(crate) fn cancel(session: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } })
}

pub(crate) fn answer(request: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": request, "result": result })
}

/// For a method this app never offered.
pub(crate) fn unknown_method(request: &Value) -> Value {
    let error = json!({ "code": -32601, "message": "Method not found" });
    json!({ "jsonrpc": "2.0", "id": request, "error": error })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const PLACE: Place<'_> = Place {
        cwd: "/home/lab/work",
        servers: &[],
        eager_servers: &[],
    };

    /// Written as one dotted key, or beside the others, it is ignored without a word, and the
    /// whole conversation is copied.
    #[test]
    fn a_fork_names_its_step_level_by_level() {
        let eager = ["cm".to_owned()];
        let place = Place {
            eager_servers: &eager,
            ..PLACE
        };
        let (method, params) = fork(place, "a1", Some(4));
        assert_eq!(method, "session/fork");
        assert_eq!(
            params["_meta"],
            json!({
                "antigravity": { "eagerMcpServers": ["cm"] },
                "jetbrains": { "air": { "fork": { "messageId": "step-4" } } },
            })
        );
        assert_eq!(fork(PLACE, "a1", None).1.get("_meta"), None);
    }

    #[test]
    fn a_picture_alone_goes_without_words() {
        let (_, params) = prompt("a1", "", &["image/png"]);
        let picture = json!({ "type": "image", "mimeType": "image/png", "data": "" });
        assert_eq!(params["prompt"], json!([picture]));
    }

    #[test]
    fn a_new_one_takes_the_instructions_beside_the_servers() {
        let eager = ["cm".to_owned()];
        let place = Place {
            eager_servers: &eager,
            ..PLACE
        };
        assert_eq!(
            begin(place, Some("Be kind.")).1["_meta"]["antigravity"],
            json!({ "eagerMcpServers": ["cm"], "systemPrompt": { "append": "Be kind." } })
        );
        assert_eq!(begin(PLACE, None).1.get("_meta"), None);
    }
}
